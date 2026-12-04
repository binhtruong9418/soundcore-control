use std::str::FromStr;

use macaddr::MacAddr6;
use openscq30_lib::DeviceModel;
use tokio::sync::{mpsc, oneshot, watch};
use zbus::{fdo, object_server::SignalEmitter};

use super::{Event, manager::Command};
use crate::{config::Config, ipc::SettingChanges, state::DaemonState};

pub struct DaemonInterface {
    pub state: watch::Receiver<DaemonState>,
    pub commands: mpsc::UnboundedSender<Command>,
    pub events: mpsc::UnboundedSender<Event>,
    pub config: watch::Sender<Config>,
    pub translating: watch::Sender<bool>,
}

#[zbus::interface(name = "io.github.binhtruong9418.SoundcoreControl1")]
impl DaemonInterface {
    fn state(&self) -> String {
        serde_json::to_string(&*self.state.borrow()).unwrap_or_default()
    }

    async fn set_settings(&self, changes: &str) -> fdo::Result<()> {
        let changes: SettingChanges = serde_json::from_str(changes)
            .map_err(|error| fdo::Error::InvalidArgs(error.to_string()))?;
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::SetSettings(changes, reply))
            .map_err(|_| fdo::Error::Failed("The daemon is shutting down".into()))?;
        result
            .await
            .map_err(|_| fdo::Error::Failed("The daemon is shutting down".into()))?
            .map_err(fdo::Error::Failed)
    }

    fn set_config(&self, config: &str) -> fdo::Result<()> {
        let config: Config = serde_json::from_str(config)
            .map_err(|error| fdo::Error::InvalidArgs(error.to_string()))?;
        self.config.send_if_modified(|current| {
            let changed = *current != config;
            *current = config;
            changed
        });
        Ok(())
    }

    fn set_translating(&self, on: bool) {
        self.translating.send_replace(on);
    }

    fn reconnect(&self) {
        let _ = self.commands.send(Command::Reconnect);
    }

    fn disconnect(&self) {
        let _ = self.commands.send(Command::Disconnect);
    }

    fn select_device(&self, mac_address: &str) -> fdo::Result<()> {
        let _ = self
            .commands
            .send(Command::SelectDevice(parse_mac(mac_address)?));
        Ok(())
    }

    fn set_model(&self, mac_address: &str, model: &str) -> fdo::Result<()> {
        let model = DeviceModel::from_str(model)
            .map_err(|_| fdo::Error::InvalidArgs(format!("unknown model {model}")))?;
        let _ = self
            .commands
            .send(Command::SetModel(parse_mac(mac_address)?, model));
        Ok(())
    }

    fn open_window(&self) {
        let _ = self.events.send(Event::OpenWindow);
    }

    fn quit(&self) {
        let _ = self.events.send(Event::Quit);
    }

    #[zbus(signal)]
    pub async fn state_changed(emitter: &SignalEmitter<'_>, state: &str) -> zbus::Result<()>;
}

fn parse_mac(value: &str) -> fdo::Result<MacAddr6> {
    value
        .parse()
        .map_err(|_| fdo::Error::InvalidArgs(format!("invalid Bluetooth address {value}")))
}
