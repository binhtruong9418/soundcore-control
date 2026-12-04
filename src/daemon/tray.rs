use ksni::{
    MenuItem, TrayMethods,
    menu::{RadioGroup, RadioItem, StandardItem, SubMenu},
};
use openscq30_lib::settings::{Setting, SettingId, Value};
use tokio::sync::{mpsc, oneshot, watch};

use super::{Event, manager::Command};
use crate::{battery::Battery, state::DaemonState};

const ICON: &str = "audio-headphones-symbolic";

struct Tray {
    state: DaemonState,
    commands: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedSender<Event>,
}

pub async fn run(
    mut state: watch::Receiver<DaemonState>,
    commands: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedSender<Event>,
) {
    let tray = Tray {
        state: state.borrow().clone(),
        commands,
        events,
    };
    let handle = match tray.assume_sni_available(true).spawn().await {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!(%error, "could not create tray icon");
            return;
        }
    };
    while state.changed().await.is_ok() {
        let next = state.borrow_and_update().clone();
        if handle.update(move |tray| tray.state = next).await.is_none() {
            return;
        }
    }
}

impl Tray {
    fn device_label(&self) -> &str {
        self.state
            .device
            .as_ref()
            .map_or("Soundcore Control", |device| device.display_name.as_str())
    }

    fn set(&self, id: SettingId, value: Value) {
        let (reply, _) = oneshot::channel();
        let _ = self
            .commands
            .send(Command::SetSettings(vec![(id, value)], reply));
    }

    fn ambient_menu(&self) -> Option<MenuItem<Self>> {
        let Some(Setting::Select { setting, value }) =
            self.state.setting(SettingId::AmbientSoundMode)
        else {
            return None;
        };
        let selected = setting.options.iter().position(|option| option == value)?;
        let options = setting.options.clone();
        Some(
            SubMenu {
                label: format!("Ambient sound: {}", setting.localized_options[selected]),
                enabled: self.state.is_connected(),
                submenu: vec![
                    RadioGroup {
                        selected,
                        select: Box::new(move |tray: &mut Self, index| {
                            if let Some(option) = options.get(index) {
                                tray.set(
                                    SettingId::AmbientSoundMode,
                                    Value::String(option.clone()),
                                );
                            }
                        }),
                        options: setting
                            .localized_options
                            .iter()
                            .map(|label| RadioItem {
                                label: label.clone(),
                                ..Default::default()
                            })
                            .collect(),
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
        )
    }
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "soundcore-control".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn title(&self) -> String {
        format!("{} · {}", self.device_label(), self.state.status_text())
    }

    fn status(&self) -> ksni::Status {
        if self.state.device.is_some() || !self.state.candidates.is_empty() {
            ksni::Status::Active
        } else {
            ksni::Status::Passive
        }
    }

    fn icon_name(&self) -> String {
        ICON.into()
    }

    fn label(&self) -> String {
        if self.state.is_connected() {
            Battery::from_state(&self.state).panel_label()
        } else {
            String::new()
        }
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            icon_name: ICON.into(),
            title: self.device_label().into(),
            description: self.menu_status(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let connected = self.state.is_connected();
        let mut items = vec![
            action("Open Soundcore Control", true, |tray| {
                let _ = tray.events.send(Event::OpenWindow);
            }),
            MenuItem::Separator,
            info(format!(
                "{} — {}",
                self.device_label(),
                self.state.status_text()
            )),
        ];
        if connected {
            items.push(info(Battery::from_state(&self.state).summary()));
        }
        if let Some(ambient) = self.ambient_menu() {
            items.push(MenuItem::Separator);
            items.push(ambient);
        }
        items.extend([
            MenuItem::Separator,
            action("Reconnect", self.state.device.is_some(), |tray| {
                let _ = tray.commands.send(Command::Reconnect);
            }),
            action("Disconnect", connected, |tray| {
                let _ = tray.commands.send(Command::Disconnect);
            }),
            MenuItem::Separator,
            action("Quit Soundcore Control", true, |tray| {
                let _ = tray.events.send(Event::Quit);
            }),
        ]);
        items
    }
}

impl Tray {
    fn menu_status(&self) -> String {
        if self.state.is_connected() {
            Battery::from_state(&self.state).summary()
        } else {
            self.state.status_text()
        }
    }
}

fn action(label: &str, enabled: bool, activate: fn(&mut Tray)) -> MenuItem<Tray> {
    StandardItem {
        label: label.into(),
        enabled,
        activate: Box::new(activate),
        ..Default::default()
    }
    .into()
}

fn info(label: String) -> MenuItem<Tray> {
    StandardItem {
        label,
        enabled: false,
        ..Default::default()
    }
    .into()
}
