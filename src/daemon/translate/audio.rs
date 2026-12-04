//! Apps play into a virtual sink: its monitor is translated and it is looped quieter to the real output.

use std::{
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde_json::Value as Json;

const SINK: &str = "soundcore_translate";
const ORIGINAL: &str = "soundcore_translate_original";
/// 100 ms of 16 kHz mono s16le.
pub const CHUNK_BYTES: usize = 3200;

pub struct Route {
    loopback: Child,
    output: String,
}

impl Route {
    pub fn start(original_volume: u8) -> Result<Self> {
        let output = default_sink()?;
        if output == SINK {
            bail!("the translation sink is already the default output");
        }
        let loopback = Command::new("pw-loopback")
            .args(["--name", "soundcore-translate", "--capture-props"])
            .arg(format!(
                "media.class=Audio/Sink node.name={SINK} node.description=\"Soundcore translation\""
            ))
            .arg("--playback-props")
            .arg(format!(
                "node.name={ORIGINAL} node.description=\"Original audio\" target.object={output} \
                 node.dont-reconnect=true"
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("could not start pw-loopback")?;
        let route = Self { loopback, output };
        let (sink, original) = route.wait_for_nodes()?;
        wpctl(&[
            "set-volume",
            &original.to_string(),
            &format!("{:.2}", f32::from(original_volume.min(100)) / 100.0),
        ])?;
        wpctl(&["set-default", &sink.to_string()])?;
        Ok(route)
    }

    pub fn output(&self) -> &str {
        &self.output
    }

    fn wait_for_nodes(&self) -> Result<(u32, u32)> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let nodes = nodes()?;
            if let (Some(sink), Some(original)) = (id_of(&nodes, SINK), id_of(&nodes, ORIGINAL)) {
                return Ok((sink, original));
            }
            if Instant::now() > deadline {
                bail!("the translation sink did not appear in PipeWire");
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        if let Some(id) = nodes().ok().and_then(|nodes| id_of(&nodes, &self.output)) {
            let _ = wpctl(&["set-default", &id.to_string()]);
        }
        let _ = self.loopback.kill();
        let _ = self.loopback.wait();
    }
}

/// Marked as a monitor so meeting mode does not take it for a call.
pub fn capture() -> Result<tokio::process::Child> {
    tokio::process::Command::new("pw-cat")
        .args(["--record", "--target", SINK, "--properties"])
        .arg(
            "{ stream.capture.sink = true stream.monitor = true node.dont-reconnect = true \
             node.name = soundcore_translate_capture application.name = \"Soundcore Control\" }",
        )
        .args(["--rate", "16000", "--channels", "1", "--format", "s16", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("could not start pw-cat")
}

/// Plays on the real output, so the translation is not captured again.
pub fn voice(output: &str) -> Result<tokio::process::Child> {
    tokio::process::Command::new("pw-cat")
        .args(["--playback", "--target", output, "--properties"])
        .arg(
            "{ node.dont-reconnect = true node.name = soundcore_translate_voice \
             node.description = \"Translation\" application.name = \"Soundcore Control\" }",
        )
        .args(["--rate", "24000", "--channels", "1", "--format", "s16", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("could not start pw-cat")
}

fn wpctl(args: &[&str]) -> Result<()> {
    let status = Command::new("wpctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("could not run wpctl")?;
    if !status.success() {
        bail!("wpctl {} failed", args[0]);
    }
    Ok(())
}

fn dump() -> Result<Vec<Json>> {
    let output = Command::new("pw-dump")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .context("could not run pw-dump")?;
    serde_json::from_slice(&output.stdout).context("unexpected pw-dump output")
}

fn nodes() -> Result<Vec<Json>> {
    Ok(dump()?
        .into_iter()
        .filter(|object| object["type"] == "PipeWire:Interface:Node")
        .collect())
}

fn id_of(nodes: &[Json], name: &str) -> Option<u32> {
    nodes
        .iter()
        .find(|node| node["info"]["props"]["node.name"] == name)
        .and_then(|node| u32::try_from(node["id"].as_u64()?).ok())
}

fn default_sink() -> Result<String> {
    default_sink_in(&dump()?).context("there is no default audio output")
}

fn default_sink_in(objects: &[Json]) -> Option<String> {
    objects
        .iter()
        .filter(|object| object["props"]["metadata.name"] == "default")
        .flat_map(|object| object["metadata"].as_array().into_iter().flatten())
        .find(|entry| entry["key"] == "default.audio.sink")
        .and_then(|entry| entry["value"]["name"].as_str().map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_default_sink_and_node_ids() {
        let objects: Vec<Json> = serde_json::from_str(
            r#"[
              {"id": 40, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": "speakers"}}},
              {"id": 31, "type": "PipeWire:Interface:Metadata", "props": {"metadata.name": "default"},
               "metadata": [
                 {"subject": 0, "key": "default.configured.audio.sink", "value": {"name": "old"}},
                 {"subject": 0, "key": "default.audio.sink", "value": {"name": "speakers"}}
               ]}
            ]"#,
        )
        .unwrap();
        assert_eq!(default_sink_in(&objects).as_deref(), Some("speakers"));
        assert_eq!(id_of(&objects, "speakers"), Some(40));
        assert_eq!(id_of(&objects, "missing"), None);
    }
}
