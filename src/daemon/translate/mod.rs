mod audio;
mod gemini;

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{mpsc, watch},
    time::{Duration, Instant},
};

use crate::{
    config::{self, Config},
    state::DaemonState,
    translation,
};

/// Connections shorter than this count as failures, so a broken setup does not reconnect forever.
const SHORT_CONNECTION: Duration = Duration::from_secs(5);
const MAX_SHORT_CONNECTIONS: u32 = 3;
/// Above this lag, silence in the translation is skipped to catch up.
const CATCH_UP: Duration = Duration::from_millis(800);
/// Above this lag, speech is skipped too.
const MAX_LAG: Duration = Duration::from_secs(3);

pub async fn run(
    active: watch::Sender<bool>,
    mut config: watch::Receiver<Config>,
    state: watch::Sender<DaemonState>,
) {
    let mut on = active.subscribe();
    loop {
        while !*on.borrow_and_update() {
            if on.changed().await.is_err() {
                return;
            }
        }
        let settings = config.borrow_and_update().translation.clone();
        report(&state, true, "Starting…");
        let result = tokio::select! {
            result = session(&settings, &state) => result,
            () = until_off(&mut on) => Ok(()),
            () = until_changed(&mut config, &settings) => continue,
        };
        active.send_replace(false);
        on.borrow_and_update();
        let status = match result {
            Ok(()) => String::new(),
            Err(error) => {
                tracing::warn!("translation stopped: {error:#}");
                format!("{error:#}")
            }
        };
        report(&state, false, &status);
    }
}

async fn until_off(on: &mut watch::Receiver<bool>) {
    while *on.borrow_and_update() {
        if on.changed().await.is_err() {
            return;
        }
    }
}

async fn until_changed(config: &mut watch::Receiver<Config>, current: &config::Translation) {
    loop {
        if config.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        if config.borrow_and_update().translation != *current {
            return;
        }
    }
}

fn report(state: &watch::Sender<DaemonState>, active: bool, status: &str) {
    state.send_if_modified(|state| {
        let changed = state.translation.active != active || state.translation.status != status;
        state.translation.active = active;
        status.clone_into(&mut state.translation.status);
        changed
    });
}

async fn session(settings: &config::Translation, state: &watch::Sender<DaemonState>) -> Result<()> {
    let key =
        translation::load_key().context("add a Gemini API key in Settings → Live translation")?;
    // Connect first, so a bad key or no network leaves the audio untouched.
    let mut connection = Some(gemini::connect(&key, &settings.language).await?);
    let volume = settings.original_volume;
    let route = tokio::task::spawn_blocking(move || audio::Route::start(volume))
        .await
        .context("could not set up the audio")??;
    let mut capture = audio::capture()?;
    let mut voice = audio::voice(route.output())?;

    let (chunks_tx, mut chunks) = mpsc::channel(20);
    let mut recording = capture.stdout.take().context("no audio from pw-cat")?;
    let reader = tokio::spawn(async move {
        let mut chunk = vec![0; audio::CHUNK_BYTES];
        while recording.read_exact(&mut chunk).await.is_ok() {
            if chunks_tx.try_send(chunk.clone()).is_err() && chunks_tx.is_closed() {
                return;
            }
        }
    });
    let (speech_tx, mut speech) = mpsc::unbounded_channel::<Vec<u8>>();
    let mut playing = voice.stdin.take().context("no input for pw-cat")?;
    let writer = tokio::spawn(async move {
        let mut pacer = Pacer::default();
        while let Some(pcm) = speech.recv().await {
            if pacer.keep(&pcm, Instant::now()) && playing.write_all(&pcm).await.is_err() {
                return;
            }
        }
    });

    let language = translation::language_name(&settings.language).to_owned();
    let result = async {
        let mut short = 0;
        loop {
            let started = Instant::now();
            let connection = match connection.take() {
                Some(connection) => connection,
                None => {
                    let connection = gemini::connect(&key, &settings.language).await?;
                    while chunks.try_recv().is_ok() {}
                    connection
                }
            };
            report(state, true, &format!("Translating into {language}"));
            match connection.run(&mut chunks, &speech_tx).await? {
                gemini::End::InputClosed => bail!("the audio capture stopped"),
                gemini::End::Reconnect if started.elapsed() < SHORT_CONNECTION => {
                    short += 1;
                    if short >= MAX_SHORT_CONNECTIONS {
                        bail!("Gemini keeps closing the connection");
                    }
                }
                gemini::End::Reconnect => short = 0,
            }
            report(state, true, "Reconnecting…");
        }
    }
    .await;
    reader.abort();
    writer.abort();
    drop(route);
    result
}

/// Gemini sends speech, pauses included, at playback speed, so any delay would last for the whole session.
#[derive(Default)]
struct Pacer {
    playing_until: Option<Instant>,
}

impl Pacer {
    fn keep(&mut self, pcm: &[u8], now: Instant) -> bool {
        let until = self.playing_until.map_or(now, |until| until.max(now));
        let lag = until - now;
        if lag > MAX_LAG || (lag > CATCH_UP && quiet(pcm)) {
            return false;
        }
        // 24 kHz mono s16le.
        self.playing_until =
            Some(until + Duration::from_micros(pcm.len() as u64 * 1_000_000 / 48_000));
        true
    }
}

fn quiet(pcm: &[u8]) -> bool {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .all(|sample| i16::from_le_bytes(*sample).unsigned_abs() < 500)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_silence_then_speech_when_behind() {
        let start = Instant::now();
        let silence = vec![0; 48_000];
        let speech: Vec<u8> = [0x00, 0x20].repeat(24_000);
        let mut pacer = Pacer::default();
        assert!(pacer.keep(&silence, start));
        assert!(!pacer.keep(&silence, start), "1 s behind: silence goes");
        assert!(pacer.keep(&speech, start), "speech still plays");
        assert!(pacer.keep(&speech, start));
        assert!(pacer.keep(&speech, start));
        assert!(!pacer.keep(&speech, start), "4 s behind: speech goes too");
        assert!(
            pacer.keep(&silence, start + Duration::from_secs(5)),
            "caught up"
        );
    }
}
