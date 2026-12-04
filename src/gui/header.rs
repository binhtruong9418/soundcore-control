use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2, pos2, vec2};

use super::{
    client::Request,
    theme::{self, BAD, CARD_ALT, GOOD, MUTED, TEXT, WARN},
    widgets,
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
}

pub fn show(
    ui: &mut egui::Ui,
    state: &DaemonState,
    service_running: bool,
    photo: Option<&egui::TextureHandle>,
) -> Option<Request> {
    let mut request = None;
    let battery = Battery::from_state(state);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            if state.device.is_some() {
                hero(ui, photo, &battery);
            }
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let name = state
                        .device
                        .as_ref()
                        .map_or("Soundcore Control", |device| device.display_name.as_str());
                    ui.add(
                        egui::Label::new(RichText::new(name).size(22.0).color(TEXT).strong())
                            .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        request = action(ui, state, service_running);
                    });
                });
                status_line(ui, state, service_running);
                if state.is_connected() && !battery.is_empty() {
                    ui.add_space(4.0);
                    let parts = parts(&battery);
                    ui.columns(parts.len(), |columns| {
                        for (column, (label, level)) in columns.iter_mut().zip(parts) {
                            gauge(column, label, level);
                        }
                    });
                }
            });
        });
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
            .add(widgets::primary_button("Start service"))
            .clicked()
            .then_some(Request::StartService);
    }
    if state.is_connected() {
        return ui
            .add(widgets::button("Disconnect"))
            .clicked()
            .then_some(Request::Disconnect);
    }
    if state.device.is_some() {
        return ui
            .add(widgets::primary_button("Retry"))
            .clicked()
            .then_some(Request::Reconnect);
    }
    None
}

fn parts(battery: &Battery) -> Vec<(&'static str, Level)> {
    [
        ("Battery", battery.single),
        ("Left", battery.left),
        ("Right", battery.right),
        ("Case", battery.case),
    ]
    .into_iter()
    .filter_map(|(label, level)| Some((label, level?)))
    .collect()
}

const HERO: Vec2 = vec2(128.0, 112.0);

fn hero(ui: &mut egui::Ui, photo: Option<&egui::TextureHandle>, battery: &Battery) {
    let (rect, _) = ui.allocate_exact_size(HERO, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 14.0, CARD_ALT.gamma_multiply(0.55));
    painter.circle_filled(
        rect.center(),
        rect.height() * 0.42,
        Color32::from_rgba_unmultiplied(220, 232, 255, 14),
    );
    let inner = rect.shrink(8.0);
    if let Some(photo) = photo {
        let size = photo.size_vec2();
        let scale = (inner.width() / size.x).min(inner.height() / size.y);
        painter.image(
            photo.id(),
            Rect::from_center_size(inner.center(), size * scale),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let tint = |level: Option<Level>| level.map_or(MUTED, |level| level_color(level.percent));
    if battery.left.is_some() || battery.right.is_some() {
        let half = vec2(inner.width() / 2.0, inner.height());
        draw_part(
            &painter,
            Rect::from_min_size(inner.min, half),
            Part::LeftBud,
            tint(battery.left),
        );
        draw_part(
            &painter,
            Rect::from_min_size(inner.min + vec2(half.x, 0.0), half),
            Part::RightBud,
            tint(battery.right),
        );
    } else {
        draw_part(&painter, inner, Part::Headphones, tint(battery.single));
    }
}

fn gauge(ui: &mut egui::Ui, label: &str, level: Level) {
    let color = level_color(level.percent);
    ui.label(RichText::new(label).small().color(MUTED));
    let charging = if level.charging { " ⚡" } else { "" };
    ui.label(
        RichText::new(format!("{}%{charging}", level.percent))
            .size(18.0)
            .color(TEXT)
            .strong(),
    );
    ui.add(
        egui::ProgressBar::new(f32::from(level.percent) / 100.0)
            .fill(color)
            .desired_width(ui.available_width().min(96.0))
            .desired_height(5.0),
    );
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
