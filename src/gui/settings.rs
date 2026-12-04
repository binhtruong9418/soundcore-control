use std::{borrow::Cow, collections::HashMap};

use eframe::egui::{self, RichText};
use openscq30_i18n::Translate;
use openscq30_lib::settings::{
    Equalizer, ModifiableSelectCommand, MultiSelectWithRemoveCommand, Range, Select, Setting,
    SettingId, Value,
};

use super::theme::{ACCENT, CARD_ALT, MUTED, TEXT};

#[derive(Default)]
pub struct Drafts {
    ranges: HashMap<SettingId, i32>,
    equalizers: HashMap<SettingId, Vec<i16>>,
    texts: HashMap<SettingId, String>,
    hues: HashMap<SettingId, f32>,
}

pub fn setting(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    setting: &Setting,
) -> Option<Value> {
    let name = id.translate();
    match setting {
        Setting::Toggle { value } => {
            let mut checked = *value;
            row(ui, &name, |ui| ui.add(toggle(&mut checked)).changed())
                .then_some(Value::Bool(checked))
        }
        Setting::I32Range { setting, value } => range(ui, drafts, id, &name, setting, *value),
        Setting::Select { setting, value } => {
            labelled(ui, &name, |ui| select(ui, id, setting, Some(value))).map(Value::String)
        }
        Setting::OptionalSelect { setting, value } => labelled(ui, &name, |ui| {
            combo(ui, id, setting, value.as_ref(), Some("Disabled"))
        })
        .map(Value::OptionalString),
        Setting::ModifiableSelect { setting, value } => {
            custom_profiles(ui, drafts, id, &name, setting, value.as_ref())
        }
        Setting::MultiSelect { setting, values } => multi_select(ui, &name, setting, values),
        Setting::MultiSelectWithRemove { setting, values } => {
            removable_list(ui, &name, setting, values)
        }
        Setting::Equalizer {
            setting,
            read_only,
            value,
        } => equalizer(ui, drafts, id, setting, *read_only, value),
        Setting::PresetEqualizerProfileSelect { select, value, .. } => labelled(ui, &name, |ui| {
            combo(ui, id, select, value.as_ref(), Some("Custom"))
        })
        .map(Value::OptionalString),
        Setting::Information {
            translated_value, ..
        } => {
            information(ui, &name, translated_value);
            None
        }
        Setting::ImportString {
            confirmation_message,
        } => import(ui, drafts, id, &name, confirmation_message.as_deref()),
        Setting::Action => ui.button(name).clicked().then_some(Value::Bool(true)),
        Setting::TimeOfDay {
            minutes_after_midnight,
        } => time_of_day(ui, &name, *minutes_after_midnight).map(Value::I32),
        Setting::HueColorPicker { hue } => hue_picker(ui, drafts, id, &name, *hue).map(Value::F32),
    }
}

fn row<R>(ui: &mut egui::Ui, name: &str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), content)
            .inner
    })
    .inner
}

fn labelled<R>(ui: &mut egui::Ui, name: &str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.label(RichText::new(name).color(TEXT));
    content(ui)
}

fn select(
    ui: &mut egui::Ui,
    id: SettingId,
    setting: &Select,
    value: Option<&Cow<'static, str>>,
) -> Option<Cow<'static, str>> {
    let text_length: usize = setting.localized_options.iter().map(String::len).sum();
    if setting.options.len() > 4 || text_length > 36 {
        return combo(ui, id, setting, value, None).flatten();
    }
    let mut chosen = None;
    ui.columns(setting.options.len().max(1), |columns| {
        for (column, (option, label)) in columns
            .iter_mut()
            .zip(setting.options.iter().zip(&setting.localized_options))
        {
            let selected = value == Some(option);
            let button = egui::Button::selectable(selected, label.as_str())
                .wrap_mode(egui::TextWrapMode::Truncate)
                .min_size(egui::vec2(column.available_width(), 34.0));
            if column.add(button).clicked() && !selected {
                chosen = Some(option.clone());
            }
        }
    });
    chosen
}

fn combo(
    ui: &mut egui::Ui,
    id: SettingId,
    setting: &Select,
    value: Option<&Cow<'static, str>>,
    none_label: Option<&str>,
) -> Option<Option<Cow<'static, str>>> {
    let current = value
        .and_then(|value| setting.options.iter().position(|option| option == value))
        .map_or_else(
            || none_label.unwrap_or("—").to_owned(),
            |index| setting.localized_options[index].clone(),
        );
    let mut chosen = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(current)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            if let Some(none_label) = none_label
                && ui.selectable_label(value.is_none(), none_label).clicked()
                && value.is_some()
            {
                chosen = Some(None);
            }
            for (option, label) in setting.options.iter().zip(&setting.localized_options) {
                let selected = value == Some(option);
                if ui.selectable_label(selected, label).clicked() && !selected {
                    chosen = Some(Some(option.clone()));
                }
            }
        });
    chosen
}

fn range(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    name: &str,
    setting: &Range<i32>,
    value: i32,
) -> Option<Value> {
    let draft = drafts.ranges.entry(id).or_insert(value);
    let response = labelled(ui, name, |ui| {
        ui.add(
            egui::Slider::new(draft, setting.range.clone()).step_by(f64::from(setting.step.max(1))),
        )
    });
    let committed = response.drag_stopped() || (response.changed() && !response.dragged());
    let result = (committed && *draft != value).then_some(Value::I32(*draft));
    if !response.dragged() && !committed {
        *draft = value;
    }
    result
}

fn equalizer(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    setting: &Equalizer,
    read_only: bool,
    value: &[i16],
) -> Option<Value> {
    let draft = drafts
        .equalizers
        .entry(id)
        .or_insert_with(|| value.to_vec());
    if draft.len() != value.len() {
        *draft = value.to_vec();
    }
    let digits = usize::try_from(setting.fraction_digits).unwrap_or(0);
    let scale = 10f64.powi(i32::from(setting.fraction_digits));
    let mut committed = false;
    let mut dragging = false;
    curve(ui, setting, draft);
    ui.add_enabled_ui(!read_only, |ui| {
        ui.columns(draft.len().max(1), |columns| {
            for ((column, gain), hz) in columns
                .iter_mut()
                .zip(draft.iter_mut())
                .zip(setting.band_hz.iter())
            {
                column.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(format!("{:+.digits$}", f64::from(*gain) / scale))
                            .small()
                            .color(ACCENT),
                    );
                    let response = ui.add(
                        egui::Slider::new(gain, setting.min..=setting.max)
                            .vertical()
                            .show_value(false),
                    );
                    dragging |= response.dragged();
                    committed |=
                        response.drag_stopped() || (response.changed() && !response.dragged());
                    ui.label(RichText::new(frequency(*hz)).small().color(MUTED));
                });
            }
        });
    });
    if read_only {
        ui.label(
            RichText::new("Pick “Custom” in Preset Profile to edit the bands.")
                .small()
                .color(MUTED),
        );
    }
    let result = (committed && draft.as_slice() != value).then(|| Value::I16Vec(draft.clone()));
    if !dragging && !committed {
        *draft = value.to_vec();
    }
    result
}

fn curve(ui: &mut egui::Ui, setting: &Equalizer, gains: &[i16]) {
    let height = 90.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 10.0, CARD_ALT);
    let span = f32::from(setting.max - setting.min).max(1.0);
    let zero = rect.bottom() - (f32::from(-setting.min) / span) * rect.height();
    painter.hline(
        rect.x_range(),
        zero.clamp(rect.top(), rect.bottom()),
        egui::Stroke::new(1.0_f32, MUTED.gamma_multiply(0.4)),
    );
    if gains.len() < 2 {
        return;
    }
    let step = rect.width() / (gains.len() - 1) as f32;
    let points: Vec<egui::Pos2> = gains
        .iter()
        .enumerate()
        .map(|(index, gain)| {
            let level = f32::from(gain - setting.min) / span;
            egui::pos2(
                rect.left() + step * index as f32,
                rect.bottom() - level.clamp(0.0, 1.0) * (rect.height() - 12.0) - 6.0,
            )
        })
        .collect();
    let mut fill = points.clone();
    fill.push(egui::pos2(rect.right(), rect.bottom()));
    fill.push(egui::pos2(rect.left(), rect.bottom()));
    painter.add(egui::Shape::convex_polygon(
        fill,
        ACCENT.gamma_multiply(0.12),
        egui::Stroke::NONE,
    ));
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(2.5_f32, ACCENT),
    ));
}

fn time_of_day(ui: &mut egui::Ui, name: &str, minutes: i32) -> Option<i32> {
    let (mut hours, mut mins) = (minutes.div_euclid(60), minutes.rem_euclid(60));
    let changed = row(ui, name, |ui| {
        let minute = ui
            .add(
                egui::DragValue::new(&mut mins)
                    .range(0..=59)
                    .custom_formatter(|v, _| format!("{v:02.0}")),
            )
            .changed();
        ui.label(":");
        let hour = ui
            .add(
                egui::DragValue::new(&mut hours)
                    .range(0..=23)
                    .custom_formatter(|v, _| format!("{v:02.0}")),
            )
            .changed();
        minute || hour
    });
    changed.then_some(hours * 60 + mins)
}

fn hue_picker(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    name: &str,
    hue: f32,
) -> Option<f32> {
    let draft = drafts.hues.entry(id).or_insert(hue);
    let response = labelled(ui, name, |ui| {
        ui.horizontal(|ui| {
            let color = egui::ecolor::Hsva::new(*draft / 360.0, 0.9, 0.95, 1.0);
            let (swatch, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            ui.painter().rect_filled(swatch, 6.0, color);
            ui.add(egui::Slider::new(draft, 0.0..=360.0).suffix("°"))
        })
        .inner
    });
    let committed = response.drag_stopped() || (response.changed() && !response.dragged());
    let result = (committed && (*draft - hue).abs() > f32::EPSILON).then_some(*draft);
    if !response.dragged() && !committed {
        *draft = hue;
    }
    result
}

fn frequency(hz: u16) -> String {
    if hz >= 1000 {
        format!("{}k", f32::from(hz) / 1000.0)
    } else {
        hz.to_string()
    }
}

fn custom_profiles(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    name: &str,
    setting: &Select,
    value: Option<&Cow<'static, str>>,
) -> Option<Value> {
    ui.label(RichText::new(name).color(TEXT));
    let mut result = None;
    if !setting.options.is_empty()
        && let Some(Some(chosen)) = combo(ui, id, setting, value, Some("—"))
    {
        result = Some(Value::String(chosen));
    }
    ui.horizontal(|ui| {
        let text = drafts.texts.entry(id).or_default();
        ui.add(
            egui::TextEdit::singleline(text)
                .hint_text("Profile name")
                .desired_width(170.0),
        );
        let name = text.trim().to_owned();
        if ui
            .add_enabled(!name.is_empty(), egui::Button::new("Save current"))
            .clicked()
        {
            result = Some(Value::ModifiableSelectCommand(
                ModifiableSelectCommand::Add(name.into()),
            ));
            text.clear();
        }
        if let Some(selected) = value
            && ui.button("Delete").clicked()
        {
            result = Some(Value::ModifiableSelectCommand(
                ModifiableSelectCommand::Remove(selected.clone()),
            ));
        }
    });
    result
}

fn multi_select(
    ui: &mut egui::Ui,
    name: &str,
    setting: &Select,
    values: &[Cow<'static, str>],
) -> Option<Value> {
    ui.label(RichText::new(name).color(TEXT));
    if setting.options.is_empty() {
        ui.label(RichText::new("Nothing to choose yet").color(MUTED));
        return None;
    }
    let mut result = None;
    for (option, label) in setting.options.iter().zip(&setting.localized_options) {
        let mut checked = values.contains(option);
        if ui.checkbox(&mut checked, label).changed() {
            let next = setting
                .options
                .iter()
                .filter(|candidate| {
                    if *candidate == option {
                        checked
                    } else {
                        values.contains(candidate)
                    }
                })
                .cloned()
                .collect();
            result = Some(Value::StringVec(next));
        }
    }
    result
}

fn removable_list(
    ui: &mut egui::Ui,
    name: &str,
    setting: &Select,
    values: &[Cow<'static, str>],
) -> Option<Value> {
    ui.label(RichText::new(name).color(TEXT));
    if setting.options.is_empty() {
        ui.label(RichText::new("No paired devices reported").color(MUTED));
        return None;
    }
    let mut result = None;
    for (option, label) in setting.options.iter().zip(&setting.localized_options) {
        row(ui, label, |ui| {
            if ui.small_button("Remove").clicked() {
                result = Some(Value::MultiSelectWithRemoveCommand(
                    MultiSelectWithRemoveCommand::Remove(option.clone()),
                ));
            }
            if values.contains(option) {
                ui.label(RichText::new("Connected").small().color(ACCENT));
            }
        });
    }
    result
}

fn information(ui: &mut egui::Ui, name: &str, value: &str) {
    if value.len() <= 48 && !value.contains('\n') {
        row(ui, name, |ui| ui.label(RichText::new(value).color(MUTED)));
        return;
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(TEXT));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
    });
    let mut text = value;
    ui.add(
        egui::TextEdit::multiline(&mut text)
            .code_editor()
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
}

fn import(
    ui: &mut egui::Ui,
    drafts: &mut Drafts,
    id: SettingId,
    name: &str,
    confirmation: Option<&str>,
) -> Option<Value> {
    ui.label(RichText::new(name).color(TEXT));
    let text = drafts.texts.entry(id).or_default();
    ui.add(
        egui::TextEdit::multiline(text)
            .hint_text("Paste exported JSON")
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    if let Some(confirmation) = confirmation {
        ui.label(RichText::new(confirmation).small().color(MUTED));
    }
    if ui
        .add_enabled(!text.trim().is_empty(), egui::Button::new("Import"))
        .clicked()
    {
        return Some(Value::String(std::mem::take(text).into()));
    }
    None
}

fn toggle(on: &mut bool) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let size = ui.spacing().interact_size.y * egui::vec2(2.0, 1.0);
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let t = ui.ctx().animate_bool_responsive(response.id, *on);
            let visuals = ui.style().interact_selectable(&response, *on);
            let radius = 0.5 * rect.height();
            let fill = if *on { ACCENT } else { visuals.bg_fill };
            ui.painter()
                .rect_filled(rect.expand(visuals.expansion), radius, fill);
            let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
            ui.painter()
                .circle_filled(egui::pos2(x, rect.center().y), 0.75 * radius, TEXT);
        }
        response
    }
}
