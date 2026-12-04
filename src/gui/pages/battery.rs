use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};

use crate::{
    gui::{
        theme::{ACCENT, CARD_ALT},
        widgets,
    },
    history::{self, Sample},
};

type Series = (&'static str, Color32, fn(&Sample) -> Option<u8>);

const WINDOW: u64 = 24 * 60 * 60;
const RIGHT: Color32 = Color32::from_rgb(176, 136, 255);
const RELOAD: Duration = Duration::from_secs(15);

/// The battery log of the shown device, re-read at most every few seconds.
#[derive(Default)]
pub struct History {
    device: String,
    loaded: Option<Instant>,
    samples: Vec<Sample>,
}

impl History {
    fn samples(&mut self, device: &str) -> &[Sample] {
        let stale = self.loaded.is_none_or(|loaded| loaded.elapsed() > RELOAD);
        if self.device != device || stale {
            let since = history::now().saturating_sub(history::RETENTION.as_secs());
            self.samples = history::path()
                .map(|path| history::load(&path, device, since))
                .unwrap_or_default();
            self.device = device.to_owned();
            self.loaded = Some(Instant::now());
        }
        &self.samples
    }
}

pub fn show(ui: &mut egui::Ui, history: &mut History, device: &str) {
    let samples = history.samples(device);
    if samples.is_empty() {
        ui.add(widgets::caption(
            "A battery chart and the time left appear here after a few minutes of use.",
        ));
        return;
    }
    let now = history::now();
    let live = samples.last().map(|sample| sample.session);
    let picks: [Series; 3] = [
        ("Left", ACCENT, |sample| sample.left),
        ("Right", RIGHT, |sample| sample.right),
        ("Battery", ACCENT, |sample| sample.single),
    ];
    let shown: Vec<_> = picks
        .into_iter()
        .filter(|(_, _, pick)| samples.iter().any(|sample| pick(sample).is_some()))
        .collect();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 9.0, CARD_ALT.gamma_multiply(0.5));
    let plot = rect.shrink2(vec2(10.0, 10.0));
    for level in [25.0, 50.0, 75.0] {
        let y = plot.bottom() - level / 100.0 * plot.height();
        painter.hline(plot.x_range(), y, Stroke::new(1.0_f32, CARD_ALT));
    }
    for (_, color, pick) in &shown {
        for line in series(samples, *pick, now, live) {
            let points: Vec<Pos2> = line.iter().map(|point| place(plot, now, *point)).collect();
            painter.line(points, Stroke::new(2.0_f32, *color));
        }
    }
    ui.horizontal(|ui| {
        ui.add(widgets::caption("24 h ago"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(widgets::caption("now"));
        });
    });
    ui.horizontal(|ui| {
        for (name, color, _) in &shown {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, *color);
            ui.add(widgets::label(*name));
            ui.add_space(8.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(widgets::label(remaining(samples, now)));
        });
    });
}

fn remaining(samples: &[Sample], now: u64) -> String {
    if samples.last().is_some_and(|sample| sample.charging) {
        return "Charging".into();
    }
    match history::estimate(samples, now) {
        Some(left) => {
            let minutes = (left.as_secs() + 300) / 600 * 10;
            match (minutes / 60, minutes % 60) {
                (0, 0) => "Under 10 min left".into(),
                (0, minutes) => format!("≈ {minutes} min left"),
                (hours, 0) => format!("≈ {hours} h left"),
                (hours, minutes) => format!("≈ {hours} h {minutes} min left"),
            }
        }
        None => "Estimating time left…".into(),
    }
}

/// Step lines `(time, percent)` per connection; the live connection runs on to `now`.
fn series(
    samples: &[Sample],
    pick: fn(&Sample) -> Option<u8>,
    now: u64,
    live: Option<u64>,
) -> Vec<Vec<(u64, u8)>> {
    let start = now.saturating_sub(WINDOW);
    let mut lines = Vec::new();
    let mut finish = |line: &mut Vec<(u64, u8)>| {
        if line.len() == 1 {
            line.push(line[0]);
        }
        if !line.is_empty() {
            lines.push(std::mem::take(line));
        }
    };
    for session in samples.chunk_by(|a, b| a.session == b.session) {
        let mut line: Vec<(u64, u8)> = Vec::new();
        for sample in session {
            match pick(sample) {
                Some(level) => {
                    if let Some(&(_, previous)) = line.last() {
                        line.push((sample.t, previous));
                    }
                    line.push((sample.t, level));
                }
                None => finish(&mut line),
            }
        }
        if let Some(&(_, level)) = line.last()
            && Some(session[0].session) == live
        {
            line.push((now, level));
        }
        finish(&mut line);
    }
    lines.retain(|line| line.last().is_some_and(|(t, _)| *t >= start));
    lines
}

fn place(plot: Rect, now: u64, (t, level): (u64, u8)) -> Pos2 {
    let start = now.saturating_sub(WINDOW);
    #[expect(clippy::cast_precision_loss, reason = "seconds within a day")]
    let x = (t.max(start) - start) as f32 / WINDOW as f32;
    pos2(
        plot.left() + x * plot.width(),
        plot.bottom() - f32::from(level) / 100.0 * plot.height(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: u64, session: u64, left: Option<u8>) -> Sample {
        Sample {
            t,
            device: "buds".into(),
            session,
            left,
            right: None,
            case: None,
            single: None,
            charging: false,
        }
    }

    #[test]
    fn draws_steps_per_connection() {
        let now = 100_000;
        let samples = [
            sample(10, 10, Some(90)),
            sample(50_000, 40_000, Some(80)),
            sample(60_000, 40_000, Some(70)),
            sample(90_000, 90_000, Some(60)),
        ];
        let lines = series(&samples, |sample| sample.left, now, Some(90_000));
        assert_eq!(
            lines,
            [
                vec![(50_000, 80), (60_000, 80), (60_000, 70)],
                vec![(90_000, 60), (now, 60)],
            ]
        );
    }

    #[test]
    fn breaks_lines_on_missing_readings() {
        let samples = [
            sample(10, 0, Some(90)),
            sample(20, 0, None),
            sample(30, 0, Some(80)),
        ];
        let lines = series(&samples, |sample| sample.left, 100, None);
        assert_eq!(lines, [vec![(10, 90), (10, 90)], vec![(30, 80), (30, 80)]]);
    }

    #[test]
    fn formats_time_left() {
        assert_eq!(remaining(&[], 0), "Estimating time left…");
        let mut charging = sample(0, 0, Some(50));
        charging.charging = true;
        assert_eq!(remaining(&[charging], 0), "Charging");
        let hour = 3600;
        let used = [sample(0, 0, Some(100)), sample(hour, 0, Some(90))];
        assert_eq!(remaining(&used, hour), "≈ 9 h left");
        let short = [sample(0, 0, Some(30)), sample(hour, 0, Some(10))];
        assert_eq!(remaining(&short, hour), "≈ 30 min left");
        assert_eq!(remaining(&short, 2 * hour), "Under 10 min left");
    }
}
