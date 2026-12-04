use openscq30_lib::settings::{Setting, SettingId};

use crate::state::DaemonState;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Level {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub left: Option<Level>,
    pub right: Option<Level>,
    pub case: Option<Level>,
    pub single: Option<Level>,
}

impl Battery {
    #[must_use]
    pub fn from_state(state: &DaemonState) -> Self {
        let level = |level_id: SettingId, charging_id: Option<SettingId>| {
            let percent = state.setting(level_id).and_then(percent)?;
            let charging = charging_id
                .and_then(|id| state.setting(id))
                .is_some_and(is_charging);
            Some(Level { percent, charging })
        };
        Self {
            left: level(SettingId::BatteryLevelLeft, Some(SettingId::IsChargingLeft)),
            right: level(
                SettingId::BatteryLevelRight,
                Some(SettingId::IsChargingRight),
            ),
            case: level(SettingId::CaseBatteryLevel, None),
            single: level(SettingId::BatteryLevel, Some(SettingId::IsCharging)),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.left.is_none() && self.right.is_none() && self.case.is_none() && self.single.is_none()
    }

    /// Compact text for the top bar, e.g. `L70 R60⚡ C80` or `80%`.
    #[must_use]
    pub fn panel_label(&self) -> String {
        if let Some(level) = self.single {
            return format!("{}%{}", level.percent, charging_mark(level));
        }
        if self.left.is_none() && self.right.is_none() {
            return String::new();
        }
        let mut label = format!("L{} R{}", short(self.left), short(self.right));
        if let Some(case) = self.case {
            label.push_str(&format!(" C{}", case.percent));
        }
        label
    }

    #[must_use]
    pub fn summary(&self) -> String {
        if let Some(level) = self.single {
            return format!("Battery {}", long(Some(level)));
        }
        let mut parts = vec![
            format!("Left {}", long(self.left)),
            format!("Right {}", long(self.right)),
        ];
        if self.case.is_some() {
            parts.push(format!("Case {}", long(self.case)));
        }
        parts.join(" · ")
    }
}

fn percent(setting: &Setting) -> Option<u8> {
    match setting {
        Setting::Information { value, .. } => {
            let (current, maximum) = value.split_once('/')?;
            let current: u32 = current.trim().parse().ok()?;
            let maximum: u32 = maximum.trim().parse().ok()?;
            if maximum == 0 {
                return None;
            }
            let percent = (current.min(maximum) * 100 + maximum / 2) / maximum;
            u8::try_from(percent).ok()
        }
        Setting::I32Range { setting, value } => {
            let (start, end) = (*setting.range.start(), *setting.range.end());
            if end <= start {
                return None;
            }
            let percent =
                (i64::from((*value).clamp(start, end) - start) * 100) / i64::from(end - start);
            u8::try_from(percent).ok()
        }
        _ => None,
    }
}

fn is_charging(setting: &Setting) -> bool {
    matches!(setting, Setting::Information { value, .. } if value == "Yes")
}

fn charging_mark(level: Level) -> &'static str {
    if level.charging { "⚡" } else { "" }
}

fn short(level: Option<Level>) -> String {
    level.map_or_else(
        || "–".into(),
        |level| format!("{}{}", level.percent, charging_mark(level)),
    )
}

fn long(level: Option<Level>) -> String {
    level.map_or_else(
        || "—".into(),
        |level| {
            let charging = if level.charging { " (charging)" } else { "" };
            format!("{}%{charging}", level.percent)
        },
    )
}

#[cfg(test)]
mod tests {
    use openscq30_lib::settings::CategoryId;

    use super::*;
    use crate::state::{Category, Connection};

    fn info(value: &str) -> Setting {
        Setting::Information {
            value: value.into(),
            translated_value: value.into(),
        }
    }

    fn state(settings: Vec<(SettingId, Setting)>) -> DaemonState {
        DaemonState {
            connection: Connection::Connected,
            categories: vec![Category {
                id: CategoryId::DeviceInformation,
                settings,
            }],
            ..DaemonState::default()
        }
    }

    #[test]
    fn reads_earbud_levels_and_charging() {
        let battery = Battery::from_state(&state(vec![
            (SettingId::BatteryLevelLeft, info("7/10")),
            (SettingId::IsChargingLeft, info("No")),
            (SettingId::BatteryLevelRight, info("6/10")),
            (SettingId::IsChargingRight, info("Yes")),
        ]));

        assert_eq!(battery.panel_label(), "L70 R60⚡");
        assert_eq!(battery.summary(), "Left 70% · Right 60% (charging)");
    }

    #[test]
    fn marks_missing_side_and_appends_case() {
        let battery = Battery::from_state(&state(vec![
            (SettingId::BatteryLevelLeft, info("3/5")),
            (SettingId::CaseBatteryLevel, info("4/5")),
        ]));

        assert_eq!(battery.panel_label(), "L60 R– C80");
    }

    #[test]
    fn shows_single_battery_for_headphones() {
        let battery = Battery::from_state(&state(vec![(SettingId::BatteryLevel, info("4/5"))]));

        assert_eq!(battery.panel_label(), "80%");
    }

    #[test]
    fn empty_without_battery_settings() {
        let battery = Battery::from_state(&DaemonState::default());

        assert!(battery.is_empty());
        assert_eq!(battery.panel_label(), "");
    }

    #[test]
    fn rejects_malformed_fractions() {
        for value in ["0/0", "a/b", "7", ""] {
            assert_eq!(percent(&info(value)), None, "{value}");
        }
        assert_eq!(percent(&info("11/10")), Some(100));
        assert_eq!(percent(&info("700/10")), Some(100));
    }
}
