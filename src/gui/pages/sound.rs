use eframe::egui::{self, RichText, Stroke};
use openscq30_lib::settings::{Select, Setting, SettingId, Value};

use crate::{
    gui::{
        settings::{self, Drafts},
        theme::{ACCENT, CARD_ALT, MUTED, TEXT},
    },
    visibility::{self, select},
};

pub fn show(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    settings: &[(SettingId, Setting)],
) -> Vec<(SettingId, Value)> {
    let mut changes = Vec::new();
    if let Some((setting, value)) = select(settings, SettingId::AmbientSoundMode)
        && let Some(option) = ambient_cards(ui, setting, value)
    {
        changes.push((SettingId::AmbientSoundMode, Value::String(option.into())));
    }
    for (id, setting) in settings {
        if !hidden(settings, *id)
            && let Some(value) = settings::setting(ui, drafts, *id, setting)
        {
            changes.push((*id, value));
        }
    }
    changes
}

fn ambient_cards(ui: &mut egui::Ui, setting: &Select, value: &str) -> Option<String> {
    let options: Vec<_> = setting
        .options
        .iter()
        .zip(&setting.localized_options)
        .collect();
    let per_row = if options.len() == 4 {
        2
    } else {
        options.len().clamp(1, 3)
    };
    let mut chosen = None;
    for row in options.chunks(per_row) {
        ui.columns(per_row, |columns| {
            for (column, (option, label)) in columns.iter_mut().zip(row) {
                if ambient_card(column, label, hint(option), *option == value) {
                    chosen = Some(option.to_string());
                }
            }
        });
    }
    ui.add_space(6.0);
    chosen
}

fn ambient_card(ui: &mut egui::Ui, label: &str, hint: Option<&str>, selected: bool) -> bool {
    let frame = egui::Frame::new()
        .fill(if selected {
            ACCENT.gamma_multiply(0.22)
        } else {
            CARD_ALT
        })
        .stroke(Stroke::new(
            1.5_f32,
            if selected { ACCENT } else { CARD_ALT },
        ))
        .corner_radius(14)
        .inner_margin(12);
    let response = frame
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), 52.0));
                ui.label(RichText::new(label).color(TEXT).strong());
                if let Some(hint) = hint {
                    ui.label(RichText::new(hint).small().color(MUTED));
                }
            });
        })
        .response
        .interact(egui::Sense::click());
    response.clicked() && !selected
}

fn hint(option: &str) -> Option<&'static str> {
    match option {
        "NoiseCanceling" => Some("Block background noise"),
        "Transparency" => Some("Hear your surroundings"),
        "Normal" => Some("No processing"),
        _ => None,
    }
}

/// The ambient mode has its own cards; the rest follows the active modes.
fn hidden(settings: &[(SettingId, Setting)], id: SettingId) -> bool {
    if id == SettingId::AmbientSoundMode {
        return select(settings, id).is_some();
    }
    visibility::inactive(settings, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_mode_is_shown_as_cards_only() {
        let settings = vec![(
            SettingId::AmbientSoundMode,
            Setting::Select {
                setting: Select {
                    options: vec!["Normal".into()],
                    localized_options: vec!["Normal".into()],
                },
                value: "Normal".into(),
            },
        )];
        assert!(hidden(&settings, SettingId::AmbientSoundMode));
        assert!(!hidden(&[], SettingId::AmbientSoundMode));
    }
}
