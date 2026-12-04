use std::{collections::HashMap, io, process::Stdio, time::Duration};

use openscq30_lib::settings::{Setting, SettingId, Value};
use serde_json::Value as Json;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::Instant,
};

use super::manager::Command;
use crate::{
    config::{self, Config},
    state::DaemonState,
};

const START_AFTER: Duration = Duration::from_secs(3);
const END_AFTER: Duration = Duration::from_secs(10);
const RESTART_AFTER: Duration = Duration::from_secs(5);

/// The parts of the PipeWire graph that tell whether an app records from a microphone.
#[derive(Default)]
pub struct Graph {
    nodes: HashMap<u64, Node>,
    links: HashMap<u64, Link>,
}

#[derive(Default)]
struct Node {
    class: String,
    running: bool,
    monitor: bool,
}

struct Link {
    output: u64,
    input: u64,
    active: bool,
}

impl Graph {
    /// Applies one `pw-dump` batch: full objects for additions and changes, `info: null` for removals.
    pub fn apply(&mut self, batch: &[Json]) {
        for object in batch {
            let Some(id) = object["id"].as_u64() else {
                continue;
            };
            let info = &object["info"];
            if info.is_null() {
                self.nodes.remove(&id);
                self.links.remove(&id);
                continue;
            }
            match object["type"].as_str() {
                Some("PipeWire:Interface:Node") => {
                    let node = self.nodes.entry(id).or_default();
                    if let Some(state) = info["state"].as_str() {
                        node.running = state == "running";
                    }
                    let props = &info["props"];
                    if let Some(class) = props["media.class"].as_str() {
                        class.clone_into(&mut node.class);
                    }
                    if let Some(monitor) = flag(&props["stream.monitor"]) {
                        node.monitor = monitor;
                    }
                }
                Some("PipeWire:Interface:Link") => {
                    if let (Some(output), Some(input)) = (
                        info["output-node-id"].as_u64(),
                        info["input-node-id"].as_u64(),
                    ) {
                        self.links.insert(
                            id,
                            Link {
                                output,
                                input,
                                active: info["state"].as_str() == Some("active"),
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// A running recording stream fed by a microphone, not by the sound being played.
    #[must_use]
    pub fn microphone_in_use(&self) -> bool {
        self.links.values().filter(|link| link.active).any(|link| {
            match (self.nodes.get(&link.output), self.nodes.get(&link.input)) {
                (Some(source), Some(stream)) => {
                    source.class.starts_with("Audio/Source")
                        && stream.class == "Stream/Input/Audio"
                        && stream.running
                        && !stream.monitor
                }
                _ => false,
            }
        })
    }
}

fn flag(value: &Json) -> Option<bool> {
    value
        .as_bool()
        .or_else(|| value.as_str().map(|text| text == "true"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Started,
    Ended,
}

/// A call starts once the microphone has been in use for a few seconds and ends once it has been
/// free for longer, so short recordings and brief mutes do not flip the mode.
#[derive(Default)]
pub struct Detector {
    in_call: bool,
    mic: bool,
    since: Option<Instant>,
}

impl Detector {
    pub fn observe(&mut self, mic: bool, now: Instant) {
        if mic != self.mic || self.since.is_none() {
            self.mic = mic;
            self.since = Some(now);
        }
    }

    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let since = self.since?;
        (self.mic != self.in_call).then(|| since + if self.mic { START_AFTER } else { END_AFTER })
    }

    pub fn poll(&mut self, now: Instant) -> Option<Transition> {
        if self.deadline()? > now {
            return None;
        }
        self.in_call = self.mic;
        Some(if self.in_call {
            Transition::Started
        } else {
            Transition::Ended
        })
    }

    #[must_use]
    pub fn in_call(&self) -> bool {
        self.in_call
    }
}

/// Remembers the mode to go back to; the user's own change during the call wins.
#[derive(Default)]
pub struct Call {
    pending: bool,
    restore: Option<(String, String)>,
}

impl Call {
    pub fn started(&mut self) {
        self.pending = true;
        self.restore = None;
    }

    /// The mode to switch to now, if the call has not been handled yet.
    pub fn switch(&mut self, current: &str, target: &str) -> Option<String> {
        if !self.pending {
            return None;
        }
        self.pending = false;
        (current != target).then(|| {
            self.restore = Some((target.to_owned(), current.to_owned()));
            target.to_owned()
        })
    }

    /// The mode to go back to when the call ends.
    pub fn ended(&mut self, current: Option<&str>) -> Option<String> {
        self.pending = false;
        let (applied, previous) = self.restore.take()?;
        (current == Some(applied.as_str())).then_some(previous)
    }
}

pub async fn run(
    state: watch::Sender<DaemonState>,
    mut config: watch::Receiver<Config>,
    commands: mpsc::UnboundedSender<Command>,
) {
    let (mic_tx, mut mic) = watch::channel(Some(false));
    state.send_modify(|state| state.automation.available = true);
    let mut device = state.subscribe();
    let mut watcher: Option<Watcher> = None;
    let mut detector = Detector::default();
    let mut call = Call::default();
    let config_path = config::path();
    loop {
        let enabled = config.borrow().meeting.enabled;
        if enabled != watcher.is_some() {
            watcher = enabled.then(|| Watcher(tokio::spawn(watch_pipewire(mic_tx.clone()))));
            if !enabled {
                mic_tx.send_replace(Some(false));
            }
        }
        let deadline = detector.deadline();
        tokio::select! {
            changed = mic.changed() => {
                if changed.is_err() {
                    break;
                }
                let value = *mic.borrow_and_update();
                // While pw-dump restarts the last reading stands, so a restart does not end a call.
                if let Some(in_use) = value {
                    detector.observe(in_use, Instant::now());
                }
                state.send_if_modified(|state| {
                    let changed = state.automation.available != value.is_some();
                    state.automation.available = value.is_some();
                    changed
                });
            }
            changed = config.changed() => {
                if changed.is_err() {
                    break;
                }
                let next = config.borrow_and_update().clone();
                if let Some(path) = config_path.clone() {
                    let saved = next.clone();
                    match tokio::task::spawn_blocking(move || config::save(&path, &saved)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::warn!(%error, "could not save configuration"),
                        Err(error) => tracing::warn!(%error, "could not save configuration"),
                    }
                }
                if !next.meeting.enabled {
                    let current = ambient(&state.borrow()).map(|(mode, _)| mode);
                    if let Some(previous) = call.ended(current.as_deref()) {
                        set_ambient(&commands, previous);
                    }
                }
                state.send_modify(|state| state.automation.config = next);
            }
            changed = device.changed() => {
                if changed.is_err() {
                    break;
                }
                device.borrow_and_update();
            }
            () = sleep_until(deadline) => {}
        }
        let settings = config.borrow().meeting.clone();
        let current = ambient(&state.borrow());
        if let Some(transition) = detector.poll(Instant::now()) {
            tracing::info!(?transition, "microphone use changed");
            state.send_modify(|state| state.automation.in_call = detector.in_call());
            match transition {
                Transition::Started if settings.enabled => call.started(),
                Transition::Started => {}
                Transition::Ended => {
                    let mode = current.as_ref().map(|(mode, _)| mode.as_str());
                    if let Some(previous) = call.ended(mode) {
                        set_ambient(&commands, previous);
                    }
                }
            }
        }
        if settings.enabled
            && let Some((mode, options)) = &current
            && options.contains(&settings.mode)
            && let Some(target) = call.switch(mode, &settings.mode)
        {
            set_ambient(&commands, target);
        }
    }
    tracing::warn!("meeting mode stopped");
}

/// Stops the PipeWire watcher, and with it `pw-dump`, when meeting mode is turned off.
struct Watcher(JoinHandle<()>);

impl Drop for Watcher {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// The ambient sound mode of a connected device and the modes it offers.
fn ambient(state: &DaemonState) -> Option<(String, Vec<String>)> {
    if !state.is_connected() {
        return None;
    }
    match state.setting(SettingId::AmbientSoundMode)? {
        Setting::Select { setting, value } => Some((
            value.to_string(),
            setting.options.iter().map(ToString::to_string).collect(),
        )),
        _ => None,
    }
}

fn set_ambient(commands: &mpsc::UnboundedSender<Command>, mode: String) {
    let (reply, result) = oneshot::channel();
    let changes = vec![(SettingId::AmbientSoundMode, Value::String(mode.into()))];
    if commands.send(Command::SetSettings(changes, reply)).is_ok() {
        tokio::spawn(async move {
            if let Ok(Err(error)) = result.await {
                tracing::warn!(%error, "could not switch sound mode for a call");
            }
        });
    }
}

/// Runs `pw-dump --monitor` and reports microphone use; `None` while PipeWire cannot be watched.
async fn watch_pipewire(mic: watch::Sender<Option<bool>>) {
    let mut reported = false;
    loop {
        let spawned = tokio::process::Command::new("pw-dump")
            .args(["--monitor", "--no-colors"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        match spawned {
            Ok(mut child) => {
                if let Some(stdout) = child.stdout.take()
                    && let Err(error) = follow(stdout, &mic).await
                {
                    tracing::debug!(%error, "stopped reading pw-dump");
                }
                let _ = child.kill().await;
            }
            Err(error) if !reported => {
                reported = true;
                tracing::info!(%error, "PipeWire is not available");
            }
            Err(_) => {}
        }
        mic.send_if_modified(|current| current.take().is_some());
        tokio::time::sleep(RESTART_AFTER).await;
    }
}

/// Reads `pw-dump` output: one JSON array per change, closed by a `]` line.
async fn follow(
    output: impl AsyncRead + Unpin,
    mic: &watch::Sender<Option<bool>>,
) -> io::Result<()> {
    let mut lines = BufReader::new(output).lines();
    let mut graph = Graph::default();
    let mut batch = String::new();
    while let Some(line) = lines.next_line().await? {
        batch.push_str(&line);
        batch.push('\n');
        if line == "]" {
            let objects: Vec<Json> = serde_json::from_str(&batch).map_err(io::Error::other)?;
            batch.clear();
            graph.apply(&objects);
            let in_use = Some(graph.microphone_in_use());
            mic.send_if_modified(|current| std::mem::replace(current, in_use) != in_use);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path: std::path::PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests/fixtures", name]
            .iter()
            .collect();
        std::fs::read_to_string(path).unwrap()
    }

    fn graph(name: &str) -> Graph {
        let batch: Vec<Json> = serde_json::from_str(&fixture(name)).unwrap();
        let mut graph = Graph::default();
        graph.apply(&batch);
        graph
    }

    #[test]
    fn detects_microphone_recordings_only() {
        assert!(!graph("pw-dump-idle.json").microphone_in_use());
        assert!(graph("pw-dump-microphone.json").microphone_in_use());
        assert!(!graph("pw-dump-sink-capture.json").microphone_in_use());
    }

    #[tokio::test]
    async fn follows_monitor_output() {
        let output = format!(
            "{}\n{}\n",
            fixture("pw-dump-idle.json"),
            fixture("pw-dump-microphone.json")
        );
        let (mic, readings) = watch::channel(None);
        follow(output.as_bytes(), &mic).await.unwrap();
        assert_eq!(*readings.borrow(), Some(true));
    }

    #[test]
    fn forgets_removed_objects() {
        let mut graph = graph("pw-dump-microphone.json");
        let removals: Vec<Json> = graph
            .links
            .keys()
            .map(|id| serde_json::json!({ "id": id, "info": null }))
            .collect();
        graph.apply(&removals);
        assert!(!graph.microphone_in_use());
    }

    #[test]
    fn debounces_calls() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut detector = Detector::default();
        detector.observe(false, at(0));
        assert_eq!(detector.deadline(), None);
        detector.observe(true, at(1));
        assert_eq!(detector.poll(at(2)), None);
        detector.observe(false, at(2));
        detector.observe(true, at(3));
        assert_eq!(detector.deadline(), Some(at(6)));
        assert_eq!(detector.poll(at(6)), Some(Transition::Started));
        detector.observe(false, at(7));
        detector.observe(true, at(12));
        assert_eq!(detector.poll(at(18)), None);
        detector.observe(false, at(20));
        assert_eq!(detector.poll(at(29)), None);
        assert_eq!(detector.poll(at(30)), Some(Transition::Ended));
        assert!(!detector.in_call());
    }

    #[test]
    fn restores_the_previous_mode_unless_the_user_changed_it() {
        let mut call = Call::default();
        assert_eq!(call.switch("Normal", "NoiseCanceling"), None);
        call.started();
        assert_eq!(
            call.switch("Normal", "NoiseCanceling").as_deref(),
            Some("NoiseCanceling")
        );
        assert_eq!(call.switch("NoiseCanceling", "NoiseCanceling"), None);
        assert_eq!(
            call.ended(Some("NoiseCanceling")).as_deref(),
            Some("Normal")
        );

        call.started();
        call.switch("Normal", "NoiseCanceling");
        assert_eq!(call.ended(Some("Transparency")), None);

        call.started();
        assert_eq!(call.switch("NoiseCanceling", "NoiseCanceling"), None);
        assert_eq!(call.ended(Some("NoiseCanceling")), None);
    }
}
