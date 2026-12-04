use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};

pub const BG: Color32 = Color32::from_rgb(14, 15, 17);
pub const CARD: Color32 = Color32::from_rgb(28, 29, 32);
pub const CARD_ALT: Color32 = Color32::from_rgb(44, 45, 49);
pub const TEXT: Color32 = Color32::from_rgb(244, 244, 247);
pub const MUTED: Color32 = Color32::from_rgb(160, 161, 170);
pub const ACCENT: Color32 = Color32::from_rgb(32, 186, 232);
pub const GOOD: Color32 = Color32::from_rgb(64, 204, 96);
pub const WARN: Color32 = Color32::from_rgb(255, 176, 96);
pub const BAD: Color32 = Color32::from_rgb(240, 96, 96);

pub fn apply(context: &egui::Context) {
    let mut style = (*context.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = CARD_ALT;
    style.visuals.widgets.inactive.bg_fill = CARD_ALT;
    style.visuals.widgets.inactive.weak_bg_fill = CARD_ALT;
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(54, 60, 68);
    style.visuals.widgets.active.weak_bg_fill = ACCENT;
    style.visuals.selection.bg_fill = ACCENT.linear_multiply(0.75);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.slider_width = 220.0;
    context.set_style(style);
}

pub fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}
