mod automation;
mod battery;
mod controls;
mod sound;
mod translation;

pub use battery::History;

use crate::battery::Battery;

use eframe::egui::{self, RichText};
use openscq30_i18n::Translate;
use openscq30_lib::settings::{CategoryId, SettingId, Value};

use super::{
    client::Request,
    devices::{self, ModelPicks},
    hearing::Hearing,
    settings::{self, Drafts},
    theme, widgets,
};
use crate::state::{Category, DaemonState};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Sound,
    Equalizer,
    Controls,
    Settings,
    About,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::Sound,
        Self::Equalizer,
        Self::Controls,
        Self::Settings,
        Self::About,
    ];

    fn of(category: CategoryId) -> Self {
        match category {
            CategoryId::General | CategoryId::SoundModes => Self::Sound,
            CategoryId::Equalizer | CategoryId::EqualizerImportExport => Self::Equalizer,
            CategoryId::ButtonConfiguration => Self::Controls,
            CategoryId::DeviceInformation => Self::About,
            CategoryId::Miscellaneous
            | CategoryId::LimitHighVolume
            | CategoryId::DualConnections
            | CategoryId::Case
            | CategoryId::Lights
            | CategoryId::Alarms => Self::Settings,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sound => "Sound",
            Self::Equalizer => "Equalizer",
            Self::Controls => "Controls",
            Self::Settings => "Settings",
            Self::About => "About",
        }
    }
}

#[must_use]
pub fn available(state: &DaemonState) -> Vec<Tab> {
    Tab::ALL
        .into_iter()
        .filter(|tab| {
            (*tab == Tab::About && state.device.is_some())
                || state
                    .categories
                    .iter()
                    .any(|category| Tab::of(category.id) == *tab)
        })
        .collect()
}

pub struct Output {
    pub changes: Vec<(SettingId, Value)>,
    pub request: Option<Request>,
}

pub fn show(
    ui: &mut egui::Ui,
    tab: Tab,
    state: &DaemonState,
    drafts: &mut Drafts,
    picks: &mut ModelPicks,
    history: &mut History,
    hearing: &mut Hearing,
) -> Output {
    let mut changes = Vec::new();
    if tab == Tab::Equalizer && hearing.active() {
        theme::card(ui, |ui| {
            ui.label(widgets::title("Hearing test"));
            ui.add_space(4.0);
            changes = hearing.show(ui, state);
        });
        return Output {
            changes,
            request: None,
        };
    }
    if tab == Tab::About
        && state.is_connected()
        && !Battery::from_state(state).is_empty()
        && let Some(device) = &state.device
    {
        theme::card(ui, |ui| {
            ui.label(widgets::title("Battery"));
            ui.add_space(4.0);
            battery::show(ui, history, &device.mac_address);
        });
        ui.add_space(8.0);
    }
    let categories = state
        .categories
        .iter()
        .filter(|category| Tab::of(category.id) == tab);
    ui.add_enabled_ui(state.is_connected(), |ui| {
        for category in categories {
            if category.id == CategoryId::EqualizerImportExport {
                theme::card(ui, |ui| {
                    egui::CollapsingHeader::new(title(category))
                        .id_salt(category.id)
                        .show(ui, |ui| changes.extend(generic(ui, drafts, category)));
                });
            } else {
                theme::card(ui, |ui| {
                    ui.label(title(category));
                    ui.add_space(4.0);
                    changes.extend(match category.id {
                        CategoryId::SoundModes => sound::show(ui, drafts, &category.settings),
                        CategoryId::ButtonConfiguration => {
                            controls::show(ui, drafts, &category.settings)
                        }
                        _ => generic(ui, drafts, category),
                    });
                });
            }
            ui.add_space(8.0);
        }
    });
    if tab == Tab::Equalizer && state.is_connected() && Hearing::available(state) {
        theme::card(ui, |ui| {
            ui.label(widgets::title("Hearing test"));
            ui.add_space(4.0);
            hearing.offer(ui);
        });
        ui.add_space(8.0);
    }
    let mut request = if tab == Tab::About {
        devices::model_override(ui, state, picks)
    } else {
        None
    };
    if tab == Tab::Settings {
        theme::card(ui, |ui| {
            ui.label(widgets::title("Live translation"));
            ui.add_space(4.0);
            if let Some(next) = translation::show(ui, state) {
                request = Some(next);
            }
        });
        ui.add_space(8.0);
    }
    if tab == Tab::Settings && state.setting(SettingId::AmbientSoundMode).is_some() {
        theme::card(ui, |ui| {
            ui.label(widgets::title("Automation"));
            ui.add_space(4.0);
            if let Some(config) = automation::show(ui, state) {
                request = Some(Request::SetConfig(config));
            }
        });
        ui.add_space(8.0);
    }
    Output { changes, request }
}

fn title(category: &Category) -> RichText {
    widgets::title(category.id.translate())
}

fn generic(ui: &mut egui::Ui, drafts: &mut Drafts, category: &Category) -> Vec<(SettingId, Value)> {
    category
        .settings
        .iter()
        .filter_map(|(id, setting)| {
            settings::setting(ui, drafts, *id, setting).map(|value| (*id, value))
        })
        .collect()
}
