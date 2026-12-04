use std::{hash::Hash, ops::RangeInclusive};

use eframe::egui::{self, Color32, RichText, Stroke, Vec2, vec2};

use super::theme::{ACCENT, BG, CARD_ALT, MUTED, TEXT};

/// Shared height of buttons, inputs, dropdowns and value boxes so they line up in a row.
pub const CONTROL_HEIGHT: f32 = 34.0;
const RADIUS: u8 = 9;
const VALUE_WIDTH: f32 = 56.0;
const INPUT_PADDING: f32 = 10.0;

pub fn label(text: impl Into<String>) -> egui::Label {
    egui::Label::new(RichText::new(text).color(TEXT))
}

pub fn caption(text: impl Into<String>) -> egui::Label {
    egui::Label::new(RichText::new(text).small().color(MUTED))
}

pub fn title(text: impl Into<String>) -> RichText {
    RichText::new(text).size(16.0).color(ACCENT).strong()
}

pub fn button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(TEXT))
        .fill(CARD_ALT)
        .stroke(Stroke::NONE)
        .corner_radius(RADIUS)
        .min_size(vec2(0.0, CONTROL_HEIGHT))
}

pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(BG).strong())
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .corner_radius(RADIUS)
        .min_size(vec2(0.0, CONTROL_HEIGHT))
}

/// One option of a segmented control; fills `width` and centers its text.
pub fn segment(ui: &mut egui::Ui, selected: bool, text: &str, width: f32) -> egui::Response {
    let (fill, color) = if selected {
        (ACCENT, BG)
    } else {
        (Color32::TRANSPARENT, MUTED)
    };
    let button = egui::Button::new(RichText::new(text).color(color).strong())
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(RADIUS)
        .truncate()
        .min_size(vec2(width, CONTROL_HEIGHT - 4.0));
    ui.add_sized(vec2(width, CONTROL_HEIGHT - 4.0), button)
}

/// Options laid out as equal-width segments on a shared track; returns the clicked index.
pub fn segmented(ui: &mut egui::Ui, labels: &[&str], selected: Option<usize>) -> Option<usize> {
    let mut clicked = None;
    egui::Frame::new()
        .fill(CARD_ALT.gamma_multiply(0.6))
        .corner_radius(RADIUS + 3)
        .inner_margin(2)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let count = labels.len().max(1) as f32;
            let width = (ui.available_width() - 2.0 * (count - 1.0)) / count;
            ui.horizontal(|ui| {
                for (index, text) in labels.iter().enumerate() {
                    if segment(ui, selected == Some(index), text, width).clicked() {
                        clicked = Some(index);
                    }
                }
            });
        });
    clicked
}

pub fn input<'a>(text: &'a mut String, hint: &str, width: f32) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .margin(vec2(INPUT_PADDING, 0.0))
        .vertical_align(egui::Align::Center)
        .min_size(vec2(width, CONTROL_HEIGHT))
        .desired_width(width - 2.0 * INPUT_PADDING)
}

/// A dropdown that fills the available width; `contents` lists the choices.
pub fn dropdown<R>(
    ui: &mut egui::Ui,
    id: impl Hash,
    selected: impl Into<String>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = CONTROL_HEIGHT;
        let visuals = &mut ui.visuals_mut().widgets;
        for state in [
            &mut visuals.inactive,
            &mut visuals.hovered,
            &mut visuals.open,
        ] {
            state.corner_radius = RADIUS.into();
        }
        egui::ComboBox::from_id_salt(id)
            .selected_text(RichText::new(selected).color(TEXT))
            .width(ui.available_width())
            .truncate()
            .height(320.0)
            .show_ui(ui, contents)
            .inner
    })
    .inner
}

/// Horizontal slider with its value box, centred on one row.
pub fn slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut T,
    range: RangeInclusive<T>,
    step: f64,
    suffix: &str,
) -> egui::Response {
    ui.horizontal(|ui| {
        ui.set_min_height(CONTROL_HEIGHT);
        ui.spacing_mut().slider_width =
            (ui.available_width() - VALUE_WIDTH - ui.spacing().item_spacing.x).max(80.0);
        let rail = ui.add(
            egui::Slider::new(value, range.clone())
                .step_by(step)
                .show_value(false),
        );
        let field = ui.add_sized(
            vec2(VALUE_WIDTH, CONTROL_HEIGHT),
            egui::DragValue::new(value)
                .range(range)
                .speed(step)
                .suffix(suffix),
        );
        rail | field
    })
    .inner
}

pub fn toggle(on: &mut bool) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let size = Vec2::new(40.0, 22.0);
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let t = ui.ctx().animate_bool_responsive(response.id, *on);
            let radius = 0.5 * rect.height();
            let fill = if *on {
                ACCENT
            } else {
                ui.style().interact(&response).bg_fill
            };
            ui.painter().rect_filled(rect, radius, fill);
            let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
            ui.painter()
                .circle_filled(egui::pos2(x, rect.center().y), 0.75 * radius, TEXT);
        }
        response
    }
}

/// Vertical slider for one equalizer band, drawn centred in its own allocation.
pub fn band_slider(
    ui: &mut egui::Ui,
    value: &mut i16,
    range: RangeInclusive<i16>,
    height: f32,
) -> egui::Response {
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(24.0, height), egui::Sense::click_and_drag());
    let (min, max) = (*range.start(), *range.end());
    let span = f32::from(max - min).max(1.0);
    let rail = rect.shrink2(vec2(0.0, 9.0));
    let y_of = |gain: i16| rail.bottom() - f32::from(gain - min) / span * rail.height();
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        let level = ((rail.bottom() - pointer.y) / rail.height()).clamp(0.0, 1.0);
        let next = min + (level * span).round() as i16;
        if next != *value {
            *value = next;
            response.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let x = rect.center().x;
        let track = egui::Rect::from_center_size(rail.center(), vec2(4.0, rail.height()));
        painter.rect_filled(track, 2.0, CARD_ALT);
        let zero = y_of(0.clamp(min, max));
        let handle = y_of(*value);
        let active =
            egui::Rect::from_two_pos(egui::pos2(x - 2.0, zero), egui::pos2(x + 2.0, handle));
        painter.rect_filled(active, 2.0, ACCENT);
        let visuals = ui.style().interact(&response);
        painter.rect(
            egui::Rect::from_center_size(egui::pos2(x, handle), Vec2::splat(16.0))
                .expand(visuals.expansion),
            4.0,
            visuals.bg_fill,
            visuals.fg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    response
}
