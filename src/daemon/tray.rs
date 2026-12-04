use ksni::{
    MenuItem, TrayMethods,
    menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu},
};
use std::borrow::Cow;

use openscq30_i18n::Translate;
use openscq30_lib::settings::{CategoryId, Select, Setting, SettingId, Value};
use tokio::sync::{mpsc, oneshot, watch};

use super::{Event, manager::Command};
use crate::{battery::Battery, state::DaemonState, translation, visibility};

const ICON: &str = "audio-headphones-symbolic";

struct Tray {
    state: DaemonState,
    commands: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedSender<Event>,
    translating: watch::Sender<bool>,
}

pub async fn run(
    mut state: watch::Receiver<DaemonState>,
    commands: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedSender<Event>,
    translating: watch::Sender<bool>,
) {
    let tray = Tray {
        state: state.borrow().clone(),
        commands,
        events,
        translating,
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

    /// Sound mode, noise canceling and equalizer choices the device offers right now.
    fn quick_menus(&self) -> Vec<MenuItem<Self>> {
        if !self.state.is_connected() {
            return Vec::new();
        }
        let sound_modes = self
            .state
            .categories
            .iter()
            .filter(|category| category.id == CategoryId::SoundModes)
            .flat_map(|category| {
                category
                    .settings
                    .iter()
                    .filter(|(id, _)| !visibility::inactive(&category.settings, *id))
            });
        let equalizer = [
            SettingId::PresetEqualizerProfile,
            SettingId::CustomEqualizerProfile,
        ]
        .into_iter()
        .filter_map(|id| Some((id, self.state.setting(id)?)));
        sound_modes
            .map(|(id, setting)| (*id, setting))
            .chain(equalizer)
            .filter_map(|(id, setting)| {
                let (choices, selected) = choices(setting)?;
                Some(choice_menu(id, choices, selected))
            })
            .collect()
    }
}

type Entry = (String, Option<Cow<'static, str>>);

/// Radio entries `(label, value)` and the index of the current one (out of range when none is).
fn choices(setting: &Setting) -> Option<(Vec<(String, Value)>, usize)> {
    let options = |select: &Select| {
        select
            .options
            .iter()
            .zip(&select.localized_options)
            .map(|(option, label)| (label.clone(), Some(option.clone())))
            .collect::<Vec<_>>()
    };
    let (entries, current): (Vec<Entry>, Option<&Cow<'static, str>>) = match setting {
        Setting::Select { setting, value } => (options(setting), Some(value)),
        Setting::OptionalSelect { setting, value } => (
            std::iter::once(("Disabled".to_owned(), None))
                .chain(options(setting))
                .collect(),
            value.as_ref(),
        ),
        Setting::PresetEqualizerProfileSelect { select, value, .. } => (
            std::iter::once(("Custom".to_owned(), None))
                .chain(options(select))
                .collect(),
            value.as_ref(),
        ),
        Setting::ModifiableSelect { setting, value } if !setting.options.is_empty() => {
            (options(setting), value.as_ref())
        }
        Setting::I32Range { setting, value } => {
            let step = setting.step.max(1);
            let span = i64::from(*setting.range.end()) - i64::from(*setting.range.start());
            let count = i32::try_from(span / i64::from(step) + 1).ok()?;
            if !(2..=12).contains(&count) {
                return None;
            }
            let values: Vec<i32> = (0..count)
                .map(|n| setting.range.start() + n * step)
                .collect();
            let selected = values
                .iter()
                .position(|candidate| candidate == value)
                .unwrap_or(usize::MAX);
            return Some((
                values
                    .into_iter()
                    .map(|level| (level.to_string(), Value::I32(level)))
                    .collect(),
                selected,
            ));
        }
        _ => return None,
    };
    if entries.len() < 2 && !matches!(setting, Setting::ModifiableSelect { .. }) {
        return None;
    }
    let selected = entries
        .iter()
        .position(|(_, option)| option.as_ref() == current)
        .unwrap_or(usize::MAX);
    let value = |option: Option<Cow<'static, str>>| match setting {
        Setting::Select { .. } | Setting::ModifiableSelect { .. } => {
            Value::String(option.unwrap_or_default())
        }
        _ => Value::OptionalString(option),
    };
    Some((
        entries
            .into_iter()
            .map(|(label, option)| (label, value(option)))
            .collect(),
        selected,
    ))
}

fn menu_title(id: SettingId) -> String {
    match id {
        SettingId::AmbientSoundMode => "Sound mode".into(),
        SettingId::PresetEqualizerProfile => "Equalizer".into(),
        SettingId::CustomEqualizerProfile => "Custom equalizer".into(),
        SettingId::NoiseCancelingMode => "Noise canceling mode".into(),
        SettingId::ManualNoiseCanceling => "Noise canceling level".into(),
        _ => id.translate(),
    }
}

fn choice_menu(id: SettingId, choices: Vec<(String, Value)>, selected: usize) -> MenuItem<Tray> {
    let current = choices
        .get(selected)
        .map_or_else(String::new, |(label, _)| format!(": {label}"));
    let (labels, values): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    SubMenu {
        label: format!("{}{current}", menu_title(id)),
        submenu: vec![
            RadioGroup {
                selected,
                select: Box::new(move |tray: &mut Tray, index| {
                    if index != selected
                        && let Some(value) = values.get(index)
                    {
                        tray.set(id, value.clone());
                    }
                }),
                options: labels
                    .into_iter()
                    .map(|label| RadioItem {
                        label,
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
        ],
        ..Default::default()
    }
    .into()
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
        let quick = self.quick_menus();
        if !quick.is_empty() {
            items.push(MenuItem::Separator);
            items.extend(quick);
        }
        items.extend([
            MenuItem::Separator,
            self.translation_item(),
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
    fn translation_item(&self) -> MenuItem<Self> {
        let language =
            translation::language_name(&self.state.automation.config.translation.language);
        CheckmarkItem {
            label: format!("Translate into {language}"),
            checked: self.state.translation.active,
            activate: Box::new(|tray: &mut Self| {
                let on = !tray.state.translation.active;
                tray.translating.send_replace(on);
            }),
            ..Default::default()
        }
        .into()
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Category, Connection};
    use openscq30_lib::settings::{Equalizer, Range};

    fn select(options: &[&'static str]) -> Select {
        Select {
            options: options
                .iter()
                .map(|option| Cow::Borrowed(*option))
                .collect(),
            localized_options: options.iter().map(|option| (*option).to_owned()).collect(),
        }
    }

    fn tray(ambient: &'static str) -> Tray {
        let equalizer = Equalizer {
            band_hz: Cow::Borrowed(&[100, 1000]),
            fraction_digits: 1,
            min: -120,
            max: 120,
        };
        let state = DaemonState {
            connection: Connection::Connected,
            categories: vec![
                Category {
                    id: CategoryId::SoundModes,
                    settings: vec![
                        (
                            SettingId::AmbientSoundMode,
                            Setting::Select {
                                setting: select(&["NoiseCanceling", "Transparency", "Normal"]),
                                value: ambient.into(),
                            },
                        ),
                        (
                            SettingId::NoiseCancelingMode,
                            Setting::Select {
                                setting: select(&["Manual", "Adaptive"]),
                                value: "Manual".into(),
                            },
                        ),
                        (
                            SettingId::ManualNoiseCanceling,
                            Setting::I32Range {
                                setting: Range {
                                    range: 1..=5,
                                    step: 1,
                                },
                                value: 3,
                            },
                        ),
                        (
                            SettingId::AdaptiveNoiseCancelingSensitivityLevel,
                            Setting::I32Range {
                                setting: Range {
                                    range: 0..=10,
                                    step: 1,
                                },
                                value: 0,
                            },
                        ),
                        (
                            SettingId::WindNoiseSuppression,
                            Setting::Toggle { value: true },
                        ),
                    ],
                },
                Category {
                    id: CategoryId::Equalizer,
                    settings: vec![
                        (
                            SettingId::PresetEqualizerProfile,
                            Setting::PresetEqualizerProfileSelect {
                                equalizer,
                                select: select(&["Acoustic", "Classical"]),
                                presets: vec![],
                                value: None,
                            },
                        ),
                        (
                            SettingId::CustomEqualizerProfile,
                            Setting::ModifiableSelect {
                                setting: select(&[]),
                                value: None,
                            },
                        ),
                    ],
                },
            ],
            ..DaemonState::default()
        };
        Tray {
            state,
            commands: mpsc::unbounded_channel().0,
            events: mpsc::unbounded_channel().0,
            translating: watch::channel(false).0,
        }
    }

    fn labels(tray: &Tray) -> Vec<String> {
        tray.quick_menus()
            .into_iter()
            .map(|item| match item {
                MenuItem::SubMenu(menu) => menu.label,
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn offers_the_active_noise_canceling_controls() {
        assert_eq!(
            labels(&tray("NoiseCanceling")),
            [
                "Sound mode: NoiseCanceling",
                "Noise canceling mode: Manual",
                "Noise canceling level: 3",
                "Equalizer: Custom",
            ]
        );
    }

    #[test]
    fn sends_the_same_values_as_the_window() {
        let tray = tray("NoiseCanceling");
        let choices_of = |id| choices(tray.state.setting(id).unwrap()).unwrap();
        let (entries, selected) = choices_of(SettingId::PresetEqualizerProfile);
        assert_eq!(selected, 0);
        assert_eq!(entries[0], ("Custom".into(), Value::OptionalString(None)));
        assert_eq!(
            entries[1],
            (
                "Acoustic".into(),
                Value::OptionalString(Some("Acoustic".into()))
            )
        );
        let (entries, selected) = choices_of(SettingId::AmbientSoundMode);
        assert_eq!(selected, 0);
        assert_eq!(entries[1].1, Value::String("Transparency".into()));
        let (entries, selected) = choices_of(SettingId::ManualNoiseCanceling);
        assert_eq!((entries.len(), selected), (5, 2));
        assert_eq!(entries[4].1, Value::I32(5));
        let profiles = Setting::ModifiableSelect {
            setting: select(&["Mine"]),
            value: None,
        };
        assert_eq!(
            choices(&profiles).unwrap(),
            (
                vec![("Mine".into(), Value::String("Mine".into()))],
                usize::MAX
            )
        );
        let huge = Setting::I32Range {
            setting: Range {
                range: i32::MIN..=i32::MAX,
                step: 1,
            },
            value: 0,
        };
        assert!(choices(&huge).is_none());
    }

    #[test]
    fn drops_noise_canceling_controls_in_transparency() {
        assert_eq!(
            labels(&tray("Transparency")),
            ["Sound mode: Transparency", "Equalizer: Custom"]
        );
    }

    #[test]
    fn hides_everything_while_disconnected() {
        let mut tray = tray("Normal");
        tray.state.connection = Connection::Searching;
        assert!(tray.quick_menus().is_empty());
    }
}
