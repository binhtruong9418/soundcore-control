use openscq30_lib::settings::{Select, Setting, SettingId};

/// True for controls of an ambient or noise canceling mode that is not the active one, e.g. the
/// manual noise canceling level while transparency or adaptive noise canceling is selected.
pub fn inactive(settings: &[(SettingId, Setting)], id: SettingId) -> bool {
    if id == SettingId::AmbientSoundMode {
        return false;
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

/// The options and current value of the `wanted` select.
pub fn select(settings: &[(SettingId, Setting)], wanted: SettingId) -> Option<(&Select, &str)> {
    settings.iter().find_map(|(id, setting)| match setting {
        Setting::Select { setting, value } if *id == wanted => Some((setting, value.as_ref())),
        _ => None,
    })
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
        assert!(!inactive(&settings, SettingId::NoiseCancelingMode));
        assert!(!inactive(&settings, SettingId::ManualNoiseCanceling));
        assert!(inactive(&settings, SettingId::AdaptiveNoiseCanceling));
        assert!(inactive(&settings, SettingId::MultiSceneNoiseCanceling));
        assert!(inactive(&settings, SettingId::TransparencyMode));
        assert!(!inactive(&settings, SettingId::WindNoiseSuppression));
    }

    #[test]
    fn hides_noise_canceling_controls_in_other_modes() {
        let settings = sound_modes("Transparency", "Manual");
        assert!(inactive(&settings, SettingId::NoiseCancelingMode));
        assert!(inactive(&settings, SettingId::ManualNoiseCanceling));
        assert!(!inactive(&settings, SettingId::TransparencyMode));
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
        assert!(inactive(&settings, SettingId::AirplaneMode));
        assert!(!inactive(&settings, SettingId::WindNoiseSuppression));
    }

    #[test]
    fn keeps_everything_without_an_ambient_selector() {
        assert!(!inactive(&[], SettingId::ManualNoiseCanceling));
        assert!(!inactive(&[], SettingId::AmbientSoundMode));
    }
}
