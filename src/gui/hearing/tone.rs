use std::{
    f32::consts::TAU,
    io::{self, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::audiogram::{Ear, Tone};

const RATE: u32 = 48_000;
const ON_MS: u32 = 300;
const OFF_MS: u32 = 200;
const FADE_MS: u32 = 15;
/// Without fresh instructions from the window for this long, play silence.
const STALE: Duration = Duration::from_millis(300);

/// Plays pulsed sine tones in one ear through PipeWire (`pw-cat`), following whatever tone is set.
pub struct Player {
    tone: Arc<Mutex<(Option<Tone>, Instant)>>,
    stop: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    child: Child,
}

impl Player {
    pub fn start() -> io::Result<Self> {
        let mut child = Command::new("pw-cat")
            .args(["--playback", "--format", "f32", "--channels", "2"])
            .args([
                "--rate",
                &RATE.to_string(),
                "--latency",
                "50ms",
                "--volume",
                "1",
            ])
            .args(["--media-role", "Test", "--properties"])
            .arg(r#"{ application.name = "Soundcore Control" node.description = "Hearing test" }"#)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut output = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no pw-cat input"))?;
        let tone = Arc::new(Mutex::new((None::<Tone>, Instant::now())));
        let stop = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let (current, stopped, broken) =
            (Arc::clone(&tone), Arc::clone(&stop), Arc::clone(&failed));
        thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let (tone, updated) = *current.lock().unwrap_or_else(PoisonError::into_inner);
                let tone = tone.filter(|_| updated.elapsed() < STALE);
                if output.write_all(&pulse(tone)).is_err() {
                    broken.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
        Ok(Self {
            tone,
            stop,
            failed,
            child,
        })
    }

    /// Call every frame with the tone to play.
    pub fn set(&self, tone: Option<Tone>) {
        *self.tone.lock().unwrap_or_else(PoisonError::into_inner) = (tone, Instant::now());
    }

    /// Whether playback stopped, for example because PipeWire is not running.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One pulse period as interleaved stereo `f32` samples: the tone in one ear, then silence.
fn pulse(tone: Option<Tone>) -> Vec<u8> {
    let on = RATE * ON_MS / 1000;
    let total = RATE * (ON_MS + OFF_MS) / 1000;
    let fade = RATE * FADE_MS / 1000;
    let mut bytes = Vec::with_capacity(total as usize * 8);
    for index in 0..total {
        let sample = match tone {
            Some(tone) if index < on => {
                #[expect(clippy::cast_precision_loss, reason = "sample indices within a second")]
                let (time, edge) = (
                    index as f32 / RATE as f32,
                    index.min(on - 1 - index).min(fade) as f32 / fade as f32,
                );
                let envelope = 0.5 - 0.5 * (edge * std::f32::consts::PI).cos();
                10f32.powf(tone.db / 20.0) * envelope * (TAU * f32::from(tone.hz) * time).sin()
            }
            _ => 0.0,
        };
        let (left, right) = match tone.map(|tone| tone.ear) {
            Some(Ear::Left) => (sample, 0.0),
            Some(Ear::Right) => (0.0, sample),
            None => (0.0, 0.0),
        };
        bytes.extend_from_slice(&left.to_le_bytes());
        bytes.extend_from_slice(&right.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(bytes: &[u8]) -> Vec<(f32, f32)> {
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|[a, b, c, d, e, f, g, h]| {
                (
                    f32::from_le_bytes([*a, *b, *c, *d]),
                    f32::from_le_bytes([*e, *f, *g, *h]),
                )
            })
            .collect()
    }

    #[test]
    fn plays_in_one_ear_at_the_requested_level() {
        let tone = Tone {
            ear: Ear::Right,
            hz: 1000,
            db: -20.0,
        };
        let played = frames(&pulse(Some(tone)));
        assert_eq!(played.len(), 24_000);
        assert!(played.iter().all(|(left, _)| *left == 0.0));
        let peak = played
            .iter()
            .map(|(_, right)| right.abs())
            .fold(0.0, f32::max);
        assert!((peak - 0.1).abs() < 0.001, "peak {peak}");
        assert!(played[..10].iter().all(|(_, right)| right.abs() < 0.001));
        assert!(played[14_400..].iter().all(|(_, right)| *right == 0.0));
        assert!(
            frames(&pulse(None))
                .iter()
                .all(|frame| *frame == (0.0, 0.0))
        );
    }
}
