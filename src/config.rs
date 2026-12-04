use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub meeting: Meeting,
    pub translation: Translation,
}

/// Switch the ambient sound mode while an app records from a microphone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Meeting {
    pub enabled: bool,
    pub mode: String,
}

impl Default for Meeting {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "NoiseCanceling".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Translation {
    /// BCP-47 code.
    pub language: String,
    /// Percent.
    pub original_volume: u8,
}

impl Default for Translation {
    fn default() -> Self {
        Self {
            language: "vi".into(),
            original_volume: 20,
        }
    }
}

#[must_use]
pub fn path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("soundcore-control")
            .join("config.json"),
    )
}

/// The saved configuration, or the defaults when there is none or it cannot be read.
#[must_use]
pub fn load(path: &Path) -> Config {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            tracing::warn!(%error, "ignoring unreadable configuration");
            Config::default()
        }),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(%error, "could not read configuration");
            }
            Config::default()
        }
    }
}

pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let text = serde_json::to_string_pretty(config).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_fills_defaults() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-config-{}", std::process::id()));
        let path = directory.join("config.json");
        let _ = fs::remove_dir_all(&directory);
        assert_eq!(load(&path), Config::default());
        let config = Config {
            meeting: Meeting {
                enabled: true,
                mode: "Transparency".into(),
            },
            translation: Translation {
                language: "ja".into(),
                original_volume: 0,
            },
        };
        save(&path, &config).unwrap();
        assert_eq!(load(&path), config);
        fs::write(&path, r#"{"meeting":{"enabled":true}}"#).unwrap();
        assert_eq!(load(&path).meeting.mode, "NoiseCanceling");
        assert_eq!(load(&path).translation, Translation::default());
        fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), Config::default());
        fs::remove_dir_all(&directory).unwrap();
    }
}
