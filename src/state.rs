use openscq30_lib::{
    DeviceModel,
    settings::{CategoryId, Setting, SettingId},
};
use serde::{Deserialize, Serialize};

use crate::config::Config;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Connection {
    #[default]
    Searching,
    Unrecognized,
    Connecting,
    Connected,
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    pub display_name: String,
    pub mac_address: String,
    pub model: DeviceModel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub name: String,
    pub mac_address: String,
    pub model: Option<DeviceModel>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: CategoryId,
    pub settings: Vec<(SettingId, Setting)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonState {
    pub connection: Connection,
    pub device: Option<DeviceInfo>,
    pub candidates: Vec<Candidate>,
    pub categories: Vec<Category>,
    /// Last failed command while connected; does not change `connection`.
    pub last_error: Option<String>,
    #[serde(default)]
    pub automation: Automation,
    #[serde(default)]
    pub translation: TranslationState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TranslationState {
    pub active: bool,
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Automation {
    pub config: Config,
    /// Whether PipeWire can be watched for microphone use.
    pub available: bool,
    pub in_call: bool,
}

impl DaemonState {
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.connection == Connection::Connected
    }

    #[must_use]
    pub fn setting(&self, id: SettingId) -> Option<&Setting> {
        self.categories
            .iter()
            .flat_map(|category| &category.settings)
            .find_map(|(setting_id, setting)| (*setting_id == id).then_some(setting))
    }

    #[must_use]
    pub fn status_text(&self) -> String {
        match &self.connection {
            Connection::Searching => "Waiting for a Soundcore device".into(),
            Connection::Unrecognized => "Choose the model of the connected device".into(),
            Connection::Connecting => "Connecting…".into(),
            Connection::Connected => "Connected".into(),
            Connection::Failed { message } => format!("Connection failed: {message}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let state = DaemonState {
            connection: Connection::Failed {
                message: "timed out".into(),
            },
            device: Some(DeviceInfo {
                name: "soundcore R50i NC".into(),
                display_name: "R50i NC".into(),
                mac_address: "00:11:22:33:44:55".into(),
                model: DeviceModel::SoundcoreA3959,
            }),
            candidates: vec![Candidate {
                name: "soundcore Mystery".into(),
                mac_address: "00:11:22:33:44:66".into(),
                model: None,
            }],
            categories: vec![Category {
                id: CategoryId::Miscellaneous,
                settings: vec![(SettingId::TouchTone, Setting::Toggle { value: true })],
            }],
            last_error: None,
            automation: Automation {
                available: true,
                in_call: true,
                ..Automation::default()
            },
            translation: TranslationState {
                active: true,
                status: "Translating into Vietnamese".into(),
            },
        };

        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<DaemonState>(&json).unwrap(), state);
    }

    #[test]
    fn finds_settings_across_categories() {
        let state = DaemonState {
            categories: vec![
                Category {
                    id: CategoryId::SoundModes,
                    settings: vec![],
                },
                Category {
                    id: CategoryId::Miscellaneous,
                    settings: vec![(SettingId::TouchTone, Setting::Toggle { value: true })],
                },
            ],
            ..DaemonState::default()
        };

        assert_eq!(
            state.setting(SettingId::TouchTone),
            Some(&Setting::Toggle { value: true })
        );
        assert!(state.setting(SettingId::SurroundSound).is_none());
    }
}
