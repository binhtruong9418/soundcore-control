use eframe::egui;
use openscq30_lib::settings::{Setting, SettingId};

use crate::{
    config::Config,
    gui::{settings, widgets},
    state::DaemonState,
};

/// Meeting mode settings; shown for devices with an ambient sound mode. Returns the new config.
pub fn show(ui: &mut egui::Ui, state: &DaemonState) -> Option<Config> {
    let Some(Setting::Select { setting: modes, .. }) = state.setting(SettingId::AmbientSoundMode)
    else {
        return None;
    };
    let automation = &state.automation;
    let mut config = automation.config.clone();
    settings::row(ui, "Switch sound mode during calls", |ui| {
        ui.add(widgets::toggle(&mut config.meeting.enabled));
    });
    ui.add(widgets::caption(
        "While an app uses a microphone, such as a video call, the device switches to the mode \
         below and back afterwards.",
    ));
    if config.meeting.enabled {
        ui.add_space(4.0);
        let selected = modes
            .options
            .iter()
            .position(|option| *option == config.meeting.mode)
            .map_or_else(
                || "Choose a mode".to_owned(),
                |index| modes.localized_options[index].clone(),
            );
        widgets::dropdown(ui, "meeting-mode", selected, |ui| {
            for (option, label) in modes.options.iter().zip(&modes.localized_options) {
                if ui
                    .selectable_label(*option == config.meeting.mode, label)
                    .clicked()
                {
                    config.meeting.mode = option.to_string();
                }
            }
        });
        let status = if !automation.available {
            "PipeWire is not available, so calls cannot be detected."
        } else if automation.in_call {
            "A call is in progress."
        } else {
            ""
        };
        if !status.is_empty() {
            ui.add_space(2.0);
            ui.add(widgets::caption(status));
        }
    }
    (config != automation.config).then_some(config)
}
