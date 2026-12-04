use openscq30_lib::DeviceModel;

pub struct Entry {
    pub model: DeviceModel,
    pub names: &'static [&'static str],
}

impl Entry {
    #[must_use]
    pub fn display_name(&self) -> &'static str {
        self.names[0]
    }

    #[must_use]
    pub fn label(&self) -> String {
        format!("{} ({})", self.names.join(" / "), code(self.model))
    }
}

macro_rules! catalog {
    ($($model:ident => [$($name:literal),+]),+ $(,)?) => {
        pub const MODELS: &[Entry] = &[
            $(Entry { model: DeviceModel::$model, names: &[$($name),+] }),+
        ];
    };
}

catalog! {
    SoundcoreA3004 => ["Q20i"],
    SoundcoreA3005 => ["Q11i"],
    SoundcoreA3027 => ["Life Q35"],
    SoundcoreA3028 => ["Life Q30", "Q30"],
    SoundcoreA3029 => ["Life Tune"],
    SoundcoreA3030 => ["Life Tune Pro"],
    SoundcoreA3031 => ["Vortex"],
    SoundcoreA3033 => ["Life 2 Neo"],
    SoundcoreA3035 => ["Space One"],
    SoundcoreA3040 => ["Space Q45"],
    SoundcoreA3062 => ["Space One Pro"],
    SoundcoreA3116 => ["Motion+"],
    SoundcoreA3330 => ["C30i"],
    SoundcoreA3388 => ["AeroClip"],
    SoundcoreA3876 => ["V20i"],
    SoundcoreA3909 => ["Liberty 2 Pro"],
    SoundcoreA3926 => ["Life Dot 2S"],
    SoundcoreA3930 => ["Liberty 2 Pro+"],
    SoundcoreA3931 => ["Life Dot 2 NC"],
    SoundcoreA3933 => ["Life Note 3"],
    SoundcoreA3935 => ["Life A2 NC"],
    SoundcoreA3936 => ["Space A40"],
    SoundcoreA3939 => ["Life P3"],
    SoundcoreA3944 => ["Life P2 Mini"],
    SoundcoreA3945 => ["Life Note 3S"],
    SoundcoreA3947 => ["Liberty 4 NC"],
    SoundcoreA3948 => ["A20i"],
    SoundcoreA3949 => ["P20i", "P25i", "R50i"],
    SoundcoreA3951 => ["Liberty Air 2 Pro"],
    SoundcoreA3952 => ["Liberty 3 Pro"],
    SoundcoreA3953 => ["Liberty 4"],
    SoundcoreA3954 => ["Liberty 4 Pro"],
    SoundcoreA3955 => ["P40i"],
    SoundcoreA3957 => ["Liberty 5"],
    SoundcoreA3959 => ["R50i NC", "P30i"],
    SoundcoreA3968 => ["Sport X20"],
    SoundcoreD1101 => ["C50i"],
    SoundcoreD1202 => ["P31i"],
    SoundcoreD1202C => ["R60i NC"],
    SoundcoreD1301 => ["Sleep A30"],
}

#[must_use]
pub fn entry(model: DeviceModel) -> Option<&'static Entry> {
    MODELS.iter().find(|entry| entry.model == model)
}

#[must_use]
pub fn code(model: DeviceModel) -> &'static str {
    let name: &'static str = model.into();
    name.strip_prefix("Soundcore").unwrap_or(name)
}

/// Matches an advertised Bluetooth name such as `soundcore R50i NC` or a bare model code.
#[must_use]
pub fn detect(bluetooth_name: &str) -> Option<(DeviceModel, &'static str)> {
    let wanted = normalize(bluetooth_name);
    if wanted.is_empty() {
        return None;
    }
    MODELS.iter().find_map(|entry| {
        entry
            .names
            .iter()
            .find(|name| normalize(name) == wanted)
            .or_else(|| (normalize(code(entry.model)) == wanted).then(|| &entry.names[0]))
            .map(|name| (entry.model, *name))
    })
}

/// Name to show for a device: the advertised name without the brand prefix.
#[must_use]
pub fn display_name(bluetooth_name: &str, model: DeviceModel) -> String {
    let trimmed = strip_brand(bluetooth_name.trim()).trim();
    if trimmed.is_empty() {
        entry(model).map_or_else(
            || code(model).to_owned(),
            |entry| entry.display_name().to_owned(),
        )
    } else {
        trimmed.to_owned()
    }
}

fn strip_brand(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("soundcore") {
        &name["soundcore".len()..]
    } else {
        name
    }
}

fn normalize(name: &str) -> String {
    strip_brand(name.trim())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '+')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use strum::VariantArray;

    use super::*;

    #[test]
    fn covers_every_supported_model() {
        let listed: HashSet<_> = MODELS.iter().map(|entry| entry.model).collect();
        let missing: Vec<_> = DeviceModel::VARIANTS
            .iter()
            .filter(|model| **model != DeviceModel::SoundcoreDevelopment)
            .filter(|model| !listed.contains(model))
            .collect();
        assert!(
            missing.is_empty(),
            "add these models to the catalog: {missing:?}"
        );
        assert_eq!(listed.len(), MODELS.len(), "duplicate catalog entries");
    }

    #[test]
    fn aliases_are_unambiguous() {
        let mut seen = HashSet::new();
        for entry in MODELS {
            for name in entry.names {
                assert!(seen.insert(normalize(name)), "duplicate alias {name}");
            }
        }
    }

    #[test]
    fn detects_models_from_advertised_names() {
        let cases = [
            ("soundcore R50i NC", DeviceModel::SoundcoreA3959, "R50i NC"),
            ("Soundcore R50i", DeviceModel::SoundcoreA3949, "R50i"),
            (
                "soundcore Liberty 4 Pro",
                DeviceModel::SoundcoreA3954,
                "Liberty 4 Pro",
            ),
            (
                "soundcore Liberty 4",
                DeviceModel::SoundcoreA3953,
                "Liberty 4",
            ),
            (
                "Soundcore Life Q30",
                DeviceModel::SoundcoreA3028,
                "Life Q30",
            ),
            (
                "Liberty 2 Pro+",
                DeviceModel::SoundcoreA3930,
                "Liberty 2 Pro+",
            ),
            ("soundcore R60i NC", DeviceModel::SoundcoreD1202C, "R60i NC"),
            ("A3959", DeviceModel::SoundcoreA3959, "R50i NC"),
        ];
        for (name, model, alias) in cases {
            assert_eq!(detect(name), Some((model, alias)), "{name}");
        }
    }

    #[test]
    fn ignores_other_devices() {
        for name in ["", "soundcore", "Pixel Buds Pro", "soundcore R50i NC2"] {
            assert_eq!(detect(name), None, "{name}");
        }
    }

    #[test]
    fn display_name_drops_brand() {
        assert_eq!(
            display_name("soundcore R50i NC", DeviceModel::SoundcoreA3959),
            "R50i NC"
        );
        assert_eq!(display_name("", DeviceModel::SoundcoreA3959), "R50i NC");
        assert_eq!(
            display_name("My buds", DeviceModel::SoundcoreA3959),
            "My buds"
        );
    }
}
