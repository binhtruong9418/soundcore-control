use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2, pos2, vec2};

use super::{
    client::Request,
    theme::{self, BAD, CARD_ALT, GOOD, MUTED, TEXT, WARN},
};
use crate::{
    battery::{Battery, Level},
    state::{Connection, DaemonState},
};

#[derive(Clone, Copy)]
enum Part {
    Headphones,
    LeftBud,
    RightBud,
    Case,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &DaemonState,
    service_running: bool,
    photo: Option<&egui::TextureHandle>,
) -> Option<Request> {
    let mut request = None;
    theme::card(ui, |ui| {
        let name = state
            .device
            .as_ref()
            .map_or("Soundcore Control", |device| device.display_name.as_str());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(name).size(24.0).color(TEXT).strong());
                status_line(ui, state, service_running);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                request = action(ui, state, service_running);
            });
        });

        if let Some(photo) = photo
            && state.device.is_some()
        {
            ui.add_space(8.0);
            show_photo(ui, photo);
        }
        let battery = Battery::from_state(state);
        if state.is_connected() && !battery.is_empty() {
            ui.add_space(10.0);
            let parts = parts(&battery);
            ui.columns(parts.len(), |columns| {
                for (column, (part, label, level)) in columns.iter_mut().zip(parts) {
                    gauge(column, photo.is_none().then_some(part), label, level);
                }
            });
        }
    });
    request
}

fn status_line(ui: &mut egui::Ui, state: &DaemonState, service_running: bool) {
    let (color, text) = if service_running {
        let color = match state.connection {
            Connection::Connected => GOOD,
            Connection::Failed { .. } => BAD,
            Connection::Searching | Connection::Unrecognized | Connection::Connecting => WARN,
        };
        (color, state.status_text())
    } else {
        (BAD, "Background service is not running".into())
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 5.0, color);
        ui.add(egui::Label::new(RichText::new(text).color(MUTED)).truncate());
    });
}

fn action(ui: &mut egui::Ui, state: &DaemonState, service_running: bool) -> Option<Request> {
    if !service_running {
        return ui
            .button("Start service")
            .clicked()
            .then_some(Request::StartService);
    }
    if state.is_connected() {
        return ui
            .button("Disconnect")
            .clicked()
            .then_some(Request::Disconnect);
    }
    if state.device.is_some() {
        return ui.button("Retry").clicked().then_some(Request::Reconnect);
    }
    None
}

fn parts(battery: &Battery) -> Vec<(Part, &'static str, Level)> {
    let mut parts = Vec::new();
    if let Some(level) = battery.single {
        parts.push((Part::Headphones, "Battery", level));
    }
    if let Some(level) = battery.left {
        parts.push((Part::LeftBud, "Left", level));
    }
    if let Some(level) = battery.right {
        parts.push((Part::RightBud, "Right", level));
    }
    if let Some(level) = battery.case {
        parts.push((Part::Case, "Case", level));
    }
    parts
}

fn show_photo(ui: &mut egui::Ui, photo: &egui::TextureHandle) {
    let height = 160.0;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    for (radius, alpha) in [(92.0, 10), (74.0, 16), (56.0, 22)] {
        painter.circle_filled(
            rect.center(),
            radius,
            Color32::from_rgba_unmultiplied(220, 232, 255, alpha),
        );
    }
    let size = photo.size_vec2();
    let scale = (height / size.y).min(rect.width() * 0.8 / size.x);
    let image_rect = Rect::from_center_size(rect.center(), size * scale);
    painter.image(
        photo.id(),
        image_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn gauge(ui: &mut egui::Ui, part: Option<Part>, label: &str, level: Level) {
    ui.vertical_centered(|ui| {
        let color = level_color(level.percent);
        if let Some(part) = part {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
            draw_part(ui.painter(), rect, part, color);
        }
        ui.label(RichText::new(label).small().color(MUTED));
        let charging = if level.charging { " ⚡" } else { "" };
        ui.label(
            RichText::new(format!("{}%{charging}", level.percent))
                .size(20.0)
                .color(TEXT)
                .strong(),
        );
        ui.add(
            egui::ProgressBar::new(f32::from(level.percent) / 100.0)
                .fill(color)
                .desired_width(ui.available_width().min(96.0))
                .desired_height(6.0),
        );
    });
}

fn level_color(percent: u8) -> Color32 {
    match percent {
        0..=20 => BAD,
        21..=40 => WARN,
        _ => GOOD,
    }
}

fn draw_part(painter: &egui::Painter, rect: Rect, part: Part, accent: Color32) {
    let center = rect.center();
    let body = Color32::from_rgb(236, 236, 240);
    let outline = Stroke::new(2.0_f32, CARD_ALT);
    match part {
        Part::LeftBud | Part::RightBud => {
            let mirror = if matches!(part, Part::LeftBud) {
                1.0
            } else {
                -1.0
            };
            let head = center + vec2(4.0 * mirror, -10.0);
            painter.circle(head, 15.0, body, outline);
            painter.circle_filled(head + vec2(-6.0 * mirror, 0.0), 6.0, accent);
            let stem = Rect::from_center_size(head + vec2(6.0 * mirror, 22.0), vec2(10.0, 30.0));
            painter.rect(stem, 5.0, body, outline, egui::StrokeKind::Middle);
        }
        Part::Case => {
            let case = Rect::from_center_size(center, vec2(52.0, 38.0));
            painter.rect(case, 16.0, body, outline, egui::StrokeKind::Middle);
            painter.hline(
                case.x_range().shrink(4.0),
                case.top() + 13.0,
                Stroke::new(1.5_f32, CARD_ALT),
            );
            painter.circle_filled(pos2(center.x, case.bottom() - 9.0), 3.5, accent);
        }
        Part::Headphones => {
            let band: Vec<Pos2> = (0..=24)
                .map(|step| {
                    let angle = std::f32::consts::PI * (1.0 + step as f32 / 24.0);
                    center + Vec2::angled(angle) * 22.0 + vec2(0.0, 6.0)
                })
                .collect();
            painter.add(egui::Shape::line(band, Stroke::new(5.0_f32, body)));
            for side in [-1.0, 1.0] {
                let cup =
                    Rect::from_center_size(center + vec2(22.0 * side, 12.0), vec2(16.0, 26.0));
                painter.rect(cup, 7.0, body, outline, egui::StrokeKind::Middle);
                painter.circle_filled(cup.center(), 3.5, accent);
            }
        }
    }
}
