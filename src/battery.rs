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

impl Battery {
    /// Only the earbuds in the ears: a charging bud, or one reporting 0 % while the buds are not
    /// linked, is resting in the case.
    #[must_use]
    pub fn in_use(mut self, linked: bool) -> Self {
        for side in [&mut self.left, &mut self.right] {
            if side.is_some_and(|level| level.charging || (!linked && level.percent == 0)) {
                *side = None;
            }
        }
        self
    }

    /// The emptiest earbud (or the single battery), ignoring the case.
    #[must_use]
    pub fn lowest(&self) -> Option<u8> {
        if let Some(level) = self.single {
            return Some(level.percent);
        }
        [self.left, self.right]
            .into_iter()
            .flatten()
            .map(|level| level.percent)
            .min()
    }

    #[must_use]
    pub fn charging(&self) -> bool {
        [self.left, self.right, self.single]
            .into_iter()
            .flatten()
            .any(|level| level.charging)
    }
}

/// False when the device says its earbuds are not connected to each other.
#[must_use]
pub fn earbuds_linked(state: &DaemonState) -> bool {
    !matches!(
        state.setting(SettingId::TwsStatus),
        Some(Setting::Information { value, .. }) if value == "Disconnected"
    )
}

pub const LOW_THRESHOLDS: [u8; 2] = [10, 20];

/// Warns once per threshold while discharging. Charging, or climbing two 10 % steps above the last
/// warning, re-arms; a single step up is how readings jitter at a boundary.
#[derive(Clone, Copy, Debug, Default)]
pub struct LowBatteryAlerts {
    warned: Option<u8>,
}

impl LowBatteryAlerts {
    /// The threshold a warning is due for, after re-arming; call `warned` once it is shown.
    pub fn due(&mut self, battery: &Battery) -> Option<u8> {
        let level = battery.lowest()?;
        if battery.charging() {
            self.warned = None;
            return None;
        }
        if self.warned.is_some_and(|warned| level >= warned + 20) {
            self.warned = None;
        }
        let due = LOW_THRESHOLDS
            .into_iter()
            .find(|threshold| level <= *threshold)?;
        (!self.warned.is_some_and(|warned| warned <= due)).then_some(due)
    }

    pub fn warned(&mut self, threshold: u8) {
        self.warned = Some(threshold);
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

    fn buds(left: u8, right: u8) -> Battery {
        let level = |percent| {
            Some(Level {
                percent,
                charging: false,
            })
        };
        Battery {
            left: level(left),
            right: level(right),
            ..Battery::default()
        }
    }

    trait Update {
        fn update(&mut self, battery: &Battery) -> Option<u8>;
    }

    impl Update for LowBatteryAlerts {
        fn update(&mut self, battery: &Battery) -> Option<u8> {
            let due = self.due(battery)?;
            self.warned(due);
            Some(due)
        }
    }

    #[test]
    fn a_charging_bud_is_resting_in_the_case() {
        let mut battery = buds(50, 20);
        battery.left = Some(Level {
            percent: 50,
            charging: true,
        });
        let in_use = battery.in_use(true);
        assert_eq!((in_use.lowest(), in_use.charging()), (Some(20), false));
        let mut alerts = LowBatteryAlerts::default();
        assert_eq!(alerts.update(&in_use), Some(20));
        assert_eq!(alerts.update(&in_use), None);
    }

    #[test]
    fn warns_once_per_threshold() {
        let mut alerts = LowBatteryAlerts::default();
        assert_eq!(alerts.update(&buds(30, 40)), None);
        assert_eq!(alerts.update(&buds(20, 40)), Some(20));
        assert_eq!(alerts.update(&buds(20, 30)), None);
        assert_eq!(alerts.update(&buds(10, 30)), Some(10));
        assert_eq!(alerts.update(&buds(0, 20)), None);
    }

    #[test]
    fn a_big_drop_warns_once_and_charging_rearms() {
        let mut alerts = LowBatteryAlerts::default();
        assert_eq!(alerts.update(&buds(10, 50)), Some(10));
        assert_eq!(alerts.update(&buds(20, 50)), None);
        let mut charging = buds(30, 50);
        charging.left = Some(Level {
            percent: 30,
            charging: true,
        });
        assert_eq!(alerts.update(&charging), None);
        assert_eq!(alerts.update(&buds(20, 50)), Some(20));
        let mut recovered = LowBatteryAlerts::default();
        assert_eq!(recovered.update(&buds(20, 50)), Some(20));
        assert_eq!(recovered.update(&buds(30, 50)), None);
        assert_eq!(recovered.update(&buds(20, 50)), None);
        assert_eq!(recovered.update(&buds(40, 50)), None);
        assert_eq!(recovered.update(&buds(20, 50)), Some(20));
    }

    #[test]
    fn ignores_an_earbud_resting_in_the_case() {
        assert_eq!(buds(0, 60).in_use(false).lowest(), Some(60));
        assert_eq!(buds(0, 60).in_use(true).lowest(), Some(0));
        let linked = state(vec![(SettingId::TwsStatus, info("Disconnected"))]);
        assert!(!earbuds_linked(&linked));
        assert!(earbuds_linked(&state(vec![])));
    }
}
