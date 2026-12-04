use eframe::egui::{self, RichText, Stroke};
use openscq30_lib::settings::{Select, Setting, SettingId, Value};

use crate::gui::{
    settings::{self, Drafts},
    theme::{ACCENT, CARD_ALT, MUTED, TEXT},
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

fn select(settings: &[(SettingId, Setting)], wanted: SettingId) -> Option<(&Select, &str)> {
    settings.iter().find_map(|(id, setting)| match setting {
        Setting::Select { setting, value } if *id == wanted => Some((setting, value.as_ref())),
        _ => None,
    })
}

/// Hides controls that only apply to an ambient or noise canceling mode that is not active.
fn hidden(settings: &[(SettingId, Setting)], id: SettingId) -> bool {
    if id == SettingId::AmbientSoundMode {
        return select(settings, id).is_some();
    }
    let name = id.to_string().to_ascii_lowercase();
    let noise_canceling = name.contains("noisecanceling");
    if let Some((modes, ambient)) = select(settings, SettingId::AmbientSoundMode)
        && modes
            .options
            .iter()
            .filter(|mode| mode.as_ref() != ambient)
            .any(|mode| name.contains(&mode.to_ascii_lowercase()))
    {
        return true;
    }
    if noise_canceling
        && let Some((modes, current)) = select(settings, SettingId::NoiseCancelingMode)
    {
        return modes
            .options
            .iter()
            .filter(|mode| mode.as_ref() != current)
            .any(|mode| name.starts_with(&mode.to_ascii_lowercase()));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(options: &[&'static str], value: &'static str) -> Setting {
        Setting::Select {
            setting: Select {
                options: options.iter().map(|option| (*option).into()).collect(),
                localized_options: options.iter().map(|option| (*option).to_owned()).collect(),
            },
            value: value.into(),
        }
    }

    fn sound_modes(ambient: &'static str, nc_mode: &'static str) -> Vec<(SettingId, Setting)> {
        vec![
            (
                SettingId::AmbientSoundMode,
                choice(&["NoiseCanceling", "Transparency", "Normal"], ambient),
            ),
            (
                SettingId::NoiseCancelingMode,
                choice(&["Manual", "Adaptive", "MultiScene"], nc_mode),
            ),
        ]
    }

    #[test]
    fn shows_only_the_active_noise_canceling_controls() {
        let settings = sound_modes("NoiseCanceling", "Manual");
        assert!(!hidden(&settings, SettingId::NoiseCancelingMode));
        assert!(!hidden(&settings, SettingId::ManualNoiseCanceling));
        assert!(hidden(&settings, SettingId::AdaptiveNoiseCanceling));
        assert!(hidden(&settings, SettingId::MultiSceneNoiseCanceling));
        assert!(hidden(&settings, SettingId::TransparencyMode));
        assert!(!hidden(&settings, SettingId::WindNoiseSuppression));
    }

    #[test]
    fn hides_noise_canceling_controls_in_other_modes() {
        let settings = sound_modes("Transparency", "Manual");
        assert!(hidden(&settings, SettingId::NoiseCancelingMode));
        assert!(hidden(&settings, SettingId::ManualNoiseCanceling));
        assert!(!hidden(&settings, SettingId::TransparencyMode));
    }

    #[test]
    fn hides_settings_named_after_an_inactive_ambient_mode() {
        let settings = vec![(
            SettingId::AmbientSoundMode,
            choice(
                &["NoiseCanceling", "Transparency", "Normal", "AirplaneMode"],
                "Normal",
            ),
        )];
        assert!(hidden(&settings, SettingId::AirplaneMode));
        assert!(!hidden(&settings, SettingId::WindNoiseSuppression));
    }

    #[test]
    fn keeps_everything_without_an_ambient_selector() {
        assert!(!hidden(&[], SettingId::ManualNoiseCanceling));
        assert!(!hidden(&[], SettingId::AmbientSoundMode));
    }
}
