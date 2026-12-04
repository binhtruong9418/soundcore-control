use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use macaddr::MacAddr6;
use openscq30_lib::{
    DeviceModel, OpenSCQ30Session, connection::ConnectionStatus, device::OpenSCQ30Device,
    storage::PairedDevice,
};
use tokio::sync::{mpsc, oneshot, watch};

use super::bluez::Bluez;
use crate::{
    catalog,
    ipc::SettingChanges,
    state::{Candidate, Category, Connection, DaemonState, DeviceInfo},
};

const SEARCH_INTERVAL: Duration = Duration::from_secs(5);
const RETRY_AFTER_DISCONNECT: Duration = Duration::from_secs(1);
const MIN_BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

type Device = Arc<dyn OpenSCQ30Device + Send + Sync>;

pub enum Command {
    SetSettings(SettingChanges, oneshot::Sender<Result<(), String>>),
    Reconnect,
    Disconnect,
    SelectDevice(MacAddr6),
    SetModel(MacAddr6, DeviceModel),
}

#[derive(Clone, Copy, Debug)]
pub enum Backend {
    Bluetooth,
    Demo(DeviceModel),
}

#[derive(Clone)]
struct Target {
    mac_address: MacAddr6,
    name: String,
    model: DeviceModel,
}

struct Scan {
    candidates: Vec<Candidate>,
    target: Option<Target>,
}

enum Wake {
    Timeout,
    Reconnect,
    Closed,
}

enum Served {
    Ended,
    UserDisconnect,
    Closed,
}

pub struct Manager {
    session: OpenSCQ30Session,
    backend: Backend,
    bluez: Option<Bluez>,
    preferred: Option<MacAddr6>,
    state: watch::Sender<DaemonState>,
    commands: mpsc::UnboundedReceiver<Command>,
}

impl Manager {
    #[must_use]
    pub fn new(
        session: OpenSCQ30Session,
        backend: Backend,
        preferred: Option<MacAddr6>,
        state: watch::Sender<DaemonState>,
        commands: mpsc::UnboundedReceiver<Command>,
    ) -> Self {
        Self {
            session,
            backend,
            bluez: None,
            preferred,
            state,
            commands,
        }
    }

    pub async fn run(mut self) {
        let mut backoff = MIN_BACKOFF;
        loop {
            let delay = match self.scan().await {
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "device scan failed");
                    self.publish(failed(None, Vec::new(), &error));
                    next_backoff(&mut backoff)
                }
                Ok(Scan {
                    candidates,
                    target: None,
                }) => {
                    let connection = if candidates.is_empty() {
                        Connection::Searching
                    } else {
                        Connection::Unrecognized
                    };
                    self.publish(DaemonState {
                        connection,
                        candidates,
                        ..DaemonState::default()
                    });
                    SEARCH_INTERVAL
                }
                Ok(Scan {
                    candidates,
                    target: Some(target),
                }) => {
                    let info = device_info(&target);
                    self.publish(DaemonState {
                        connection: Connection::Connecting,
                        device: Some(info.clone()),
                        candidates: candidates.clone(),
                        ..DaemonState::default()
                    });
                    match self.connect(&target).await {
                        Ok(device) => {
                            backoff = MIN_BACKOFF;
                            match self.serve(&device, info, candidates).await {
                                Served::Ended => RETRY_AFTER_DISCONNECT,
                                Served::UserDisconnect => {
                                    self.disconnect(target.mac_address).await;
                                    SEARCH_INTERVAL
                                }
                                Served::Closed => return,
                            }
                        }
                        Err(error) => {
                            tracing::warn!(error = format!("{error:#}"), "connect failed");
                            self.publish(failed(Some(info), candidates, &error));
                            next_backoff(&mut backoff)
                        }
                    }
                }
            };
            match self.wait(delay).await {
                Wake::Timeout => {}
                Wake::Reconnect => backoff = MIN_BACKOFF,
                Wake::Closed => return,
            }
        }
    }

    async fn scan(&mut self) -> Result<Scan> {
        let found: Vec<(Candidate, Option<Target>)> = match self.backend {
            Backend::Demo(model) => self
                .session
                .list_demo_devices(model)
                .await
                .context("could not create demo device")?
                .into_iter()
                .map(|descriptor| {
                    let target = Target {
                        mac_address: descriptor.mac_address,
                        name: format!("Demo {}", catalog::display_name("", model)),
                        model,
                    };
                    (
                        candidate(&target.name, target.mac_address, Some(model)),
                        Some(target),
                    )
                })
                .collect(),
            Backend::Bluetooth => {
                if self.bluez.is_none() {
                    self.bluez = Some(Bluez::new().await?);
                }
                let bluez = self.bluez.as_ref().expect("initialized above");
                let remembered: HashMap<MacAddr6, DeviceModel> = self
                    .session
                    .paired_devices()
                    .await
                    .context("could not read saved devices")?
                    .into_iter()
                    .filter(|device| !device.is_demo)
                    .map(|device| (device.mac_address, device.model))
                    .collect();
                bluez
                    .connected_devices()
                    .await?
                    .into_iter()
                    .filter_map(|device| {
                        let model = remembered
                            .get(&device.mac_address)
                            .copied()
                            .or_else(|| catalog::detect(&device.name).map(|(model, _)| model));
                        if model.is_none() && !device.has_soundcore_service {
                            return None;
                        }
                        let target = model.map(|model| Target {
                            mac_address: device.mac_address,
                            name: device.name.clone(),
                            model,
                        });
                        Some((candidate(&device.name, device.mac_address, model), target))
                    })
                    .collect()
            }
        };
        let target = found
            .iter()
            .filter_map(|(_, target)| target.as_ref())
            .find(|target| Some(target.mac_address) == self.preferred)
            .or_else(|| found.iter().find_map(|(_, target)| target.as_ref()))
            .cloned();
        Ok(Scan {
            candidates: found.into_iter().map(|(candidate, _)| candidate).collect(),
            target,
        })
    }

    async fn connect(&self, target: &Target) -> Result<Device> {
        self.session
            .pair(PairedDevice {
                mac_address: target.mac_address,
                model: target.model,
                is_demo: matches!(self.backend, Backend::Demo(_)),
            })
            .await
            .context("could not save device")?;
        self.session
            .connect(target.mac_address)
            .await
            .context("could not connect to device")
    }

    async fn serve(
        &mut self,
        device: &Device,
        info: DeviceInfo,
        mut candidates: Vec<Candidate>,
    ) -> Served {
        let mut changes = device.watch_for_changes();
        let mut status = device.connection_status();
        let mut rescan = tokio::time::interval(SEARCH_INTERVAL);
        rescan.reset();
        let mut last_error = None;
        let current: MacAddr6 = info.mac_address.parse().unwrap_or_default();
        let snapshot = |candidates: &Vec<Candidate>, last_error: &Option<String>| DaemonState {
            connection: Connection::Connected,
            device: Some(info.clone()),
            candidates: candidates.clone(),
            categories: categories(device.as_ref()),
            last_error: last_error.clone(),
            ..DaemonState::default()
        };
        self.publish(snapshot(&candidates, &last_error));

        loop {
            tokio::select! {
                changed = changes.changed() => {
                    if changed.is_err() {
                        return Served::Ended;
                    }
                    self.publish(snapshot(&candidates, &last_error));
                }
                changed = status.changed() => {
                    if changed.is_err() || *status.borrow() == ConnectionStatus::Disconnected {
                        return Served::Ended;
                    }
                }
                _ = rescan.tick() => {
                    if let Ok(scan) = self.scan().await
                        && scan.candidates != candidates
                    {
                        if !scan.candidates.iter().any(|found| found.mac_address == info.mac_address) {
                            return Served::Ended;
                        }
                        candidates = scan.candidates;
                        self.publish(snapshot(&candidates, &last_error));
                    }
                }
                command = self.commands.recv() => match command {
                    None => return Served::Closed,
                    Some(Command::Reconnect) => return Served::Ended,
                    Some(Command::Disconnect) => return Served::UserDisconnect,
                    Some(Command::SelectDevice(mac)) => {
                        self.preferred = Some(mac);
                        if mac != current {
                            return Served::Ended;
                        }
                    }
                    Some(Command::SetModel(mac, model)) => {
                        if self.remember_model(mac, model).await && mac == current {
                            return Served::Ended;
                        }
                    }
                    Some(Command::SetSettings(values, reply)) => {
                        let result = apply(device.as_ref(), values).await;
                        last_error = result.as_ref().err().cloned();
                        self.publish(snapshot(&candidates, &last_error));
                        let _ = reply.send(result);
                    }
                },
            }
        }
    }

    async fn wait(&mut self, delay: Duration) -> Wake {
        let sleep = tokio::time::sleep(delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                () = &mut sleep => return Wake::Timeout,
                command = self.commands.recv() => match command {
                    None => return Wake::Closed,
                    Some(Command::Reconnect) => return Wake::Reconnect,
                    Some(Command::Disconnect) => {}
                    Some(Command::SelectDevice(mac)) => {
                        self.preferred = Some(mac);
                        return Wake::Reconnect;
                    }
                    Some(Command::SetModel(mac, model)) => {
                        if self.remember_model(mac, model).await {
                            self.preferred = Some(mac);
                            return Wake::Reconnect;
                        }
                    }
                    Some(Command::SetSettings(_, reply)) => {
                        let _ = reply.send(Err("No device is connected".into()));
                    }
                },
            }
        }
    }

    async fn remember_model(&mut self, mac_address: MacAddr6, model: DeviceModel) -> bool {
        if let Backend::Demo(_) = self.backend {
            self.backend = Backend::Demo(model);
            return true;
        }
        let saved = self
            .session
            .pair(PairedDevice {
                mac_address,
                model,
                is_demo: false,
            })
            .await;
        if let Err(error) = &saved {
            tracing::warn!(%error, "could not save device model");
        }
        saved.is_ok()
    }

    async fn disconnect(&self, mac_address: MacAddr6) {
        if let Some(bluez) = &self.bluez
            && let Err(error) = bluez.disconnect(mac_address).await
        {
            tracing::warn!(error = format!("{error:#}"), "Bluetooth disconnect failed");
        }
    }

    /// Replaces the device part of the state; `automation` belongs to the meeting watcher.
    fn publish(&self, mut state: DaemonState) {
        self.state.send_if_modified(|current| {
            state.automation = current.automation.clone();
            let changed = *current != state;
            *current = state;
            changed
        });
    }
}

async fn apply(
    device: &(dyn OpenSCQ30Device + Send + Sync),
    values: SettingChanges,
) -> Result<(), String> {
    // openscq30-lib panics instead of erroring on some unsupported writes.
    match futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(
        device.set_setting_values(values),
    ))
    .await
    {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("The device does not support this change".into()),
    }
}

fn categories(device: &(dyn OpenSCQ30Device + Send + Sync)) -> Vec<Category> {
    device
        .settings_by_category()
        .into_iter()
        .filter(|(_, settings)| !settings.is_empty())
        .map(|(id, settings)| Category {
            id,
            settings: settings.into_iter().collect(),
        })
        .collect()
}

fn candidate(name: &str, mac_address: MacAddr6, model: Option<DeviceModel>) -> Candidate {
    Candidate {
        name: name.to_owned(),
        mac_address: mac_address.to_string(),
        model,
    }
}

fn device_info(target: &Target) -> DeviceInfo {
    DeviceInfo {
        name: target.name.clone(),
        display_name: catalog::display_name(&target.name, target.model),
        mac_address: target.mac_address.to_string(),
        model: target.model,
    }
}

fn failed(
    device: Option<DeviceInfo>,
    candidates: Vec<Candidate>,
    error: &anyhow::Error,
) -> DaemonState {
    DaemonState {
        connection: Connection::Failed {
            message: error.root_cause().to_string(),
        },
        device,
        candidates,
        ..DaemonState::default()
    }
}

fn next_backoff(backoff: &mut Duration) -> Duration {
    let current = *backoff;
    *backoff = (*backoff * 2).min(MAX_BACKOFF);
    current
}

#[cfg(test)]
mod tests {
    use openscq30_lib::settings::{Setting, SettingId, Value};

    use super::*;
    use crate::battery::Battery;

    struct Harness {
        state: watch::Receiver<DaemonState>,
        commands: mpsc::UnboundedSender<Command>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl Harness {
        async fn start(model: DeviceModel) -> Self {
            let session = OpenSCQ30Session::new_with_in_memory_db().await.unwrap();
            let mut initial = DaemonState::default();
            initial.automation.in_call = true;
            let (state_tx, state) = watch::channel(initial);
            let (commands, command_rx) = mpsc::unbounded_channel();
            let manager = Manager::new(session, Backend::Demo(model), None, state_tx, command_rx);
            Self {
                state,
                commands,
                task: tokio::spawn(manager.run()),
            }
        }

        async fn wait_until(&mut self, condition: impl Fn(&DaemonState) -> bool) -> DaemonState {
            let wait = self.state.wait_for(|state| condition(state));
            tokio::time::timeout(Duration::from_secs(10), wait)
                .await
                .expect("timed out waiting for state")
                .expect("manager stopped")
                .clone()
        }

        async fn set(&self, id: SettingId, value: Value) -> Result<(), String> {
            let (reply, result) = oneshot::channel();
            self.commands
                .send(Command::SetSettings(vec![(id, value)], reply))
                .unwrap();
            result.await.unwrap()
        }
    }

    #[tokio::test]
    async fn connects_to_demo_r50i_nc_and_exposes_its_settings() {
        let mut harness = Harness::start(DeviceModel::SoundcoreA3959).await;
        let connected = harness.wait_until(DaemonState::is_connected).await;

        assert_eq!(
            connected.device.as_ref().unwrap().display_name,
            "Demo R50i NC"
        );
        assert!(connected.setting(SettingId::AmbientSoundMode).is_some());
        assert!(connected.setting(SettingId::VolumeAdjustments).is_some());
        assert!(connected.setting(SettingId::LeftSinglePress).is_some());
        assert!(!Battery::from_state(&connected).panel_label().is_empty());
        assert!(
            connected.automation.in_call,
            "publish must keep the automation state"
        );
    }

    #[tokio::test]
    async fn connects_to_every_catalog_model() {
        for entry in catalog::MODELS {
            let mut harness = Harness::start(entry.model).await;
            let connected = harness.wait_until(DaemonState::is_connected).await;
            assert!(
                !connected.categories.is_empty(),
                "{:?} exposes no settings",
                entry.model
            );
        }
    }

    #[tokio::test]
    async fn applies_changes_and_survives_unsupported_writes() {
        let mut harness = Harness::start(DeviceModel::SoundcoreA3959).await;
        harness.wait_until(DaemonState::is_connected).await;

        harness
            .set(SettingId::TouchTone, Value::Bool(true))
            .await
            .unwrap();
        let updated = harness
            .wait_until(|state| {
                state.setting(SettingId::TouchTone) == Some(&Setting::Toggle { value: true })
            })
            .await;
        assert!(updated.last_error.is_none());

        let unsupported = Value::String("FullyTransparent".into());
        assert!(
            harness
                .set(SettingId::TransparencyMode, unsupported)
                .await
                .is_err()
        );
        let after = harness.wait_until(|state| state.last_error.is_some()).await;
        assert!(after.is_connected());
    }

    #[tokio::test]
    async fn saves_a_hearing_test_profile() {
        let mut harness = Harness::start(DeviceModel::SoundcoreA3959).await;
        harness.wait_until(DaemonState::is_connected).await;
        let values = vec![-60, -13, 0, 13, 25, 40, 50, 60];
        let changes = crate::gui::hearing::audiogram::save(
            SettingId::VolumeAdjustments,
            values.clone(),
            "Hearing",
        );
        let (reply, result) = oneshot::channel();
        harness
            .commands
            .send(Command::SetSettings(changes, reply))
            .unwrap();
        result.await.unwrap().unwrap();
        let saved = harness
            .wait_until(|state| {
                matches!(
                    state.setting(SettingId::CustomEqualizerProfile),
                    Some(Setting::ModifiableSelect { value: Some(_), .. })
                )
            })
            .await;
        assert!(matches!(
            saved.setting(SettingId::CustomEqualizerProfile),
            Some(Setting::ModifiableSelect { value: Some(name), .. }) if name == "Hearing"
        ));
        assert!(matches!(
            saved.setting(SettingId::PresetEqualizerProfile),
            Some(Setting::PresetEqualizerProfileSelect { value: None, .. })
        ));
        assert!(matches!(
            saved.setting(SettingId::VolumeAdjustments),
            Some(Setting::Equalizer { value, .. }) if *value == values
        ));
    }

    #[tokio::test]
    async fn changing_the_model_reconnects_with_its_settings() {
        let mut harness = Harness::start(DeviceModel::SoundcoreA3959).await;
        let first = harness.wait_until(DaemonState::is_connected).await;
        let mac = first.device.unwrap().mac_address.parse().unwrap();

        harness
            .commands
            .send(Command::SetModel(mac, DeviceModel::SoundcoreA3954))
            .unwrap();
        let switched = harness
            .wait_until(|state| {
                state.is_connected()
                    && state.device.as_ref().unwrap().model == DeviceModel::SoundcoreA3954
            })
            .await;
        assert!(switched.setting(SettingId::CaseBatteryLevel).is_some());
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let mut backoff = MIN_BACKOFF;
        let delays: Vec<u64> = (0..6)
            .map(|_| next_backoff(&mut backoff).as_secs())
            .collect();
        assert_eq!(delays, [2, 4, 8, 16, 30, 30]);
    }
}
