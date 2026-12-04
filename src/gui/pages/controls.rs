use eframe::egui;
use openscq30_i18n::Translate;
use openscq30_lib::settings::{Setting, SettingId, Value};

use crate::gui::{
    settings::{self, Drafts},
    widgets,
};

type Entry<'a> = (SettingId, &'a Setting);

pub fn show(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    settings: &[(SettingId, Setting)],
) -> Vec<(SettingId, Value)> {
    let mut changes = Vec::new();
    let pairs = pairs(settings);
    if !pairs.is_empty() {
        ui.columns(2, |columns| {
            columns[0].add(widgets::caption("Left earbud"));
            columns[1].add(widgets::caption("Right earbud"));
        });
        for (label, left, right) in &pairs {
            ui.add(widgets::label(label));
            ui.columns(2, |columns| {
                for (column, (id, setting)) in columns.iter_mut().zip([left, right]) {
                    if let Some(value) = settings::control(column, drafts, *id, setting) {
                        changes.push((*id, value));
                    }
                }
            });
        }
        ui.add_space(6.0);
    }
    for (id, setting) in settings {
        let paired = pairs
            .iter()
            .any(|(_, left, right)| left.0 == *id || right.0 == *id);
        if !paired && let Some(value) = settings::setting(ui, drafts, *id, setting) {
            changes.push((*id, value));
        }
    }
    changes
}

/// Matches `leftX` with `rightX`, labelled by the left setting's name without its side.
fn pairs(settings: &[(SettingId, Setting)]) -> Vec<(String, Entry<'_>, Entry<'_>)> {
    settings
        .iter()
        .filter_map(|(left, left_setting)| {
            let rest = left.to_string().strip_prefix("left")?.to_owned();
            let (right, right_setting) = settings.iter().find(|(right, _)| {
                right.to_string().strip_prefix("right") == Some(rest.as_str())
            })?;
            let name = left.translate();
            let label = name.strip_prefix("Left ").unwrap_or(&name).to_owned();
            Some((label, (*left, left_setting), (*right, right_setting)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_left_and_right_buttons() {
        let action = || Setting::Toggle { value: false };
        let settings = vec![
            (SettingId::LeftSinglePress, action()),
            (SettingId::RightSinglePress, action()),
            (SettingId::LeftDoublePress, action()),
            (SettingId::RightDoublePress, action()),
            (SettingId::LeftLongPress, action()),
            (SettingId::TouchTone, action()),
        ];
        let pairs = pairs(&settings);
        let labels: Vec<_> = pairs.iter().map(|(label, ..)| label.as_str()).collect();
        assert_eq!(labels, ["Single Press", "Double Press"]);
        assert_eq!(pairs[1].2.0, SettingId::RightDoublePress);
    }
}
