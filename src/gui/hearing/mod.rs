pub(crate) mod audiogram;
mod tone;

use std::{
    process::Command,
    time::{Duration, Instant},
};

use eframe::egui::{self, Color32, RichText};
use openscq30_lib::settings::{Equalizer, Setting, SettingId, Value};

use self::{
    audiogram::{Audiogram, EAR_DIFFERENCE_DB, Ear, MAX_DB, Record, START_DB, Thresholds},
    tone::Player,
};
use super::{
    settings,
    theme::{ACCENT, CARD_ALT, MUTED, WARN},
    widgets::{self, CONTROL_HEIGHT},
};
use crate::state::DaemonState;

const RIGHT: Color32 = Color32::from_rgb(176, 136, 255);

/// The hearing test wizard shown in the Equalizer tab.
#[derive(Default)]
pub struct Hearing {
    stage: Option<Stage>,
}

enum Stage {
    Intro,
    Testing {
        audiogram: Audiogram,
        player: Player,
        device: String,
    },
    Result {
        thresholds: Thresholds,
        bands: Vec<u16>,
        values: Vec<i16>,
        name: String,
        device: String,
    },
    Failed(String),
}

impl Hearing {
    #[must_use]
    pub fn active(&self) -> bool {
        self.stage.is_some()
    }

    /// Ends the wizard, and any sound it plays.
    pub fn stop(&mut self) {
        self.stage = None;
    }

    /// Whether the device has an editable equalizer and custom profiles.
    #[must_use]
    pub fn available(state: &DaemonState) -> bool {
        target(state).is_some()
    }

    pub fn offer(&mut self, ui: &mut egui::Ui) {
        ui.add(widgets::caption(
            "Tune the equalizer to your ears with a short listening test.",
        ));
        ui.add_space(6.0);
        if ui
            .add(widgets::button("Personalize with a hearing test"))
            .clicked()
        {
            self.stage = Some(Stage::Intro);
        }
    }

    /// The running wizard; returns the changes to save the result.
    pub fn show(&mut self, ui: &mut egui::Ui, state: &DaemonState) -> Vec<(SettingId, Value)> {
        let device = state
            .device
            .as_ref()
            .map(|device| device.mac_address.clone())
            .unwrap_or_default();
        let target = target(state).filter(|_| state.is_connected());
        let lost = match &self.stage {
            Some(Stage::Testing { device: tested, .. } | Stage::Result { device: tested, .. }) => {
                target.is_none() || *tested != device
            }
            _ => false,
        };
        if lost {
            self.stage = Some(Stage::Failed(
                "The device disconnected or changed, so the test stopped.".into(),
            ));
        }
        let mut next = None;
        let mut changes = Vec::new();
        match (self.stage.as_mut(), target) {
            (None | Some(Stage::Failed(_)), _) => {}
            (Some(_), None) => next = Some(None),
            (Some(Stage::Intro), Some((_, equalizer))) => next = intro(ui, equalizer, &device),
            (
                Some(Stage::Testing {
                    audiogram,
                    player,
                    device,
                }),
                Some((_, equalizer)),
            ) => next = testing(ui, audiogram, player, equalizer, device, state),
            (
                Some(Stage::Result {
                    thresholds,
                    bands,
                    values,
                    name,
                    ..
                }),
                Some((id, equalizer)),
            ) => {
                result(ui, thresholds, bands, values, name, equalizer);
                if profiles(state).contains(&name.trim().to_owned()) {
                    ui.add(widgets::caption(
                        "This replaces the saved profile with the same name.",
                    ));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !name.trim().is_empty(),
                            widgets::primary_button("Save and apply")
                                .min_size(egui::vec2(140.0, CONTROL_HEIGHT)),
                        )
                        .clicked()
                    {
                        changes = audiogram::save(id, values.clone(), name.trim());
                        next = Some(None);
                    }
                    if ui
                        .add(widgets::button("Discard").min_size(egui::vec2(90.0, CONTROL_HEIGHT)))
                        .clicked()
                    {
                        next = Some(None);
                    }
                });
            }
        }
        if let Some(Stage::Failed(message)) = &self.stage {
            ui.add(widgets::label(message.as_str()));
            ui.add_space(8.0);
            if ui.add(widgets::button("Close")).clicked() {
                next = Some(None);
            }
        }
        if let Some(stage) = next {
            self.stage = stage;
        }
        changes
    }
}

/// The editable equalizer, when the device can also store custom profiles.
fn target(state: &DaemonState) -> Option<(SettingId, &Equalizer)> {
    state.setting(SettingId::CustomEqualizerProfile)?;
    state.setting(SettingId::PresetEqualizerProfile)?;
    state
        .categories
        .iter()
        .flat_map(|category| &category.settings)
        .find_map(|(id, setting)| match setting {
            Setting::Equalizer {
                setting,
                read_only: false,
                ..
            } if setting.band_hz.len() >= 3 => Some((*id, setting)),
            _ => None,
        })
}

fn profiles(state: &DaemonState) -> Vec<String> {
    match state.setting(SettingId::CustomEqualizerProfile) {
        Some(Setting::ModifiableSelect { setting, .. }) => {
            setting.options.iter().map(ToString::to_string).collect()
        }
        _ => Vec::new(),
    }
}

type Next = Option<Option<Stage>>;

fn intro(ui: &mut egui::Ui, equalizer: &Equalizer, device: &str) -> Next {
    for line in [
        "Find a quiet place and wear the device as usual, playing through it.",
        "Set the system volume to about half and do not change it during the test.",
        "You will hear short beeps in one ear at a time, getting louder. Press “I hear it” as soon \
         as you hear them.",
        "Your device must be in its music mode: if the beeps reach both ears, stop any app using \
         its microphone and try again.",
    ] {
        ui.add(widgets::label(line));
        ui.add_space(4.0);
    }
    ui.add(widgets::caption(format!(
        "About {} minutes. This personalizes the sound; it is not a medical hearing test.",
        (equalizer.band_hz.len() * 2 * 6).div_ceil(60).max(1)
    )));
    ui.add_space(8.0);
    let mut next = None;
    ui.horizontal(|ui| {
        if ui
            .add(widgets::primary_button("Start").min_size(egui::vec2(110.0, CONTROL_HEIGHT)))
            .clicked()
        {
            next = Some(Some(match Player::start() {
                Ok(player) => Stage::Testing {
                    audiogram: Audiogram::new(&equalizer.band_hz, Instant::now()),
                    player,
                    device: device.to_owned(),
                },
                Err(error) => Stage::Failed(format!(
                    "Could not play sound through PipeWire (pw-cat): {error}"
                )),
            }));
        }
        if ui
            .add(widgets::button("Cancel").min_size(egui::vec2(90.0, CONTROL_HEIGHT)))
            .clicked()
        {
            next = Some(None);
        }
    });
    next
}

fn testing(
    ui: &mut egui::Ui,
    audiogram: &mut Audiogram,
    player: &Player,
    equalizer: &Equalizer,
    device: &str,
    state: &DaemonState,
) -> Next {
    if player.failed() {
        return Some(Some(Stage::Failed(
            "Sound stopped playing through PipeWire (pw-cat), so the test stopped.".into(),
        )));
    }
    let now = Instant::now();
    audiogram.tick(now);
    let tone = audiogram.tone(now);
    player.set(tone);
    let Some(tone) = tone else {
        return Some(Some(finish(audiogram, equalizer, device, state)));
    };
    ui.ctx().request_repaint_after(Duration::from_millis(50));
    let (done, total) = audiogram.progress();
    let ear = match tone.ear {
        Ear::Left => "Left ear",
        Ear::Right => "Right ear",
    };
    ui.add(widgets::label(format!(
        "{ear} · {} · {} of {total}",
        hertz(tone.hz),
        done + 1
    )));
    ui.add_space(4.0);
    #[expect(clippy::cast_precision_loss, reason = "a few dozen steps")]
    ui.add(egui::ProgressBar::new(done as f32 / total as f32).fill(ACCENT));
    ui.add_space(10.0);
    let mut next = None;
    ui.horizontal(|ui| {
        let space = ui.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
        let heard = ui
            .add(widgets::primary_button("I hear it").min_size(egui::vec2(160.0, 48.0)))
            .clicked();
        if heard || space {
            audiogram.heard(now);
        }
        if ui
            .add(widgets::button("Cancel").min_size(egui::vec2(90.0, 48.0)))
            .clicked()
        {
            next = Some(None);
        }
    });
    ui.add_space(4.0);
    ui.add(widgets::caption("Space also counts as “I hear it”."));
    next
}

fn finish(
    audiogram: &Audiogram,
    equalizer: &Equalizer,
    device: &str,
    state: &DaemonState,
) -> Stage {
    let Some(thresholds) = audiogram.finish() else {
        return Stage::Failed("The test did not finish.".into());
    };
    if thresholds.silent() {
        return Stage::Failed(
            "No beep was heard. Check that sound plays through the device and try again.".into(),
        );
    }
    let bands = audiogram.bands().to_vec();
    if let Some(path) = audiogram::log_path() {
        let record = Record {
            t: crate::history::now(),
            device: device.to_owned(),
            bands: bands.clone(),
            thresholds: thresholds.clone(),
        };
        if let Err(error) = audiogram::append(&path, &record) {
            tracing::warn!(%error, "could not save the hearing test result");
        }
    }
    let values = audiogram::gains(&thresholds, equalizer);
    let base = match today() {
        Some(date) => format!("Hearing {date}"),
        None => "Hearing".to_owned(),
    };
    Stage::Result {
        name: audiogram::unique_name(&base, &profiles(state)),
        thresholds,
        bands,
        values,
        device: device.to_owned(),
    }
}

fn result(
    ui: &mut egui::Ui,
    thresholds: &Thresholds,
    bands: &[u16],
    values: &[i16],
    name: &mut String,
    equalizer: &Equalizer,
) {
    ui.add(widgets::label("Quietest beep you heard"));
    ui.add_space(4.0);
    audiogram_chart(ui, thresholds, bands);
    ui.horizontal(|ui| {
        for (label, color) in [("Left", ACCENT), ("Right", RIGHT)] {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, color);
            ui.add(widgets::label(label));
            ui.add_space(8.0);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(widgets::caption("higher = heard quieter beeps"));
        });
    });
    ui.add_space(4.0);
    levels_table(ui, thresholds, bands);
    let uneven = thresholds.uneven(bands);
    if !uneven.is_empty() {
        ui.add_space(4.0);
        let list: Vec<String> = uneven.into_iter().map(hertz).collect();
        ui.label(
            RichText::new(format!(
                "Your ears differ by {EAR_DIFFERENCE_DB:.0} dB or more at {}. If that is \
                 unexpected, try again, and consider a hearing test by a professional.",
                list.join(", ")
            ))
            .small()
            .color(WARN),
        );
    }
    ui.add_space(10.0);
    ui.add(widgets::label("Your equalizer"));
    ui.add_space(4.0);
    settings::curve(ui, equalizer, values, ui.spacing().item_spacing.x);
    let scale = 10f64.powi(i32::from(equalizer.fraction_digits));
    ui.columns(values.len().max(1), |columns| {
        for ((column, value), hz) in columns.iter_mut().zip(values).zip(bands) {
            column.vertical_centered(|ui| {
                ui.label(
                    RichText::new(format!("{:+.1}", f64::from(*value) / scale))
                        .small()
                        .color(ACCENT),
                );
                ui.label(RichText::new(settings::frequency(*hz)).small().color(MUTED));
            });
        }
    });
    ui.add_space(8.0);
    ui.add(widgets::input(name, "Profile name", ui.available_width()));
}

/// Thresholds per ear in dB below full scale, one column per band.
fn levels_table(ui: &mut egui::Ui, thresholds: &Thresholds, bands: &[u16]) {
    ui.columns(bands.len() + 1, |columns| {
        let cell = |ui: &mut egui::Ui, text: String, color: Color32| {
            ui.vertical_centered(|ui| ui.label(RichText::new(text).small().color(color)));
        };
        cell(&mut columns[0], "dB".into(), MUTED);
        cell(&mut columns[0], "L".into(), ACCENT);
        cell(&mut columns[0], "R".into(), RIGHT);
        for (index, hz) in bands.iter().enumerate() {
            let column = &mut columns[index + 1];
            cell(column, settings::frequency(*hz), MUTED);
            for (levels, color) in [(&thresholds.left, ACCENT), (&thresholds.right, RIGHT)] {
                let text = levels
                    .get(index)
                    .map_or_else(String::new, |db| format!("{db:.0}"));
                cell(column, text, color);
            }
        }
    });
}

fn audiogram_chart(ui: &mut egui::Ui, thresholds: &Thresholds, bands: &[u16]) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 110.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 10.0, CARD_ALT.gamma_multiply(0.5));
    let plot = rect.shrink2(egui::vec2(16.0, 12.0));
    let count = bands.len().max(2);
    #[expect(clippy::cast_precision_loss, reason = "a handful of bands")]
    let x_of = |index: usize| plot.left() + plot.width() * index as f32 / (count - 1) as f32;
    let y_of = |db: f32| plot.top() + plot.height() * (db - START_DB) / (MAX_DB - START_DB);
    for (levels, color) in [(&thresholds.left, ACCENT), (&thresholds.right, RIGHT)] {
        let points: Vec<egui::Pos2> = levels
            .iter()
            .enumerate()
            .map(|(index, db)| egui::pos2(x_of(index), y_of(*db)))
            .collect();
        for point in &points {
            painter.circle_filled(*point, 3.0, color);
        }
        painter.add(egui::Shape::line(points, egui::Stroke::new(2.0_f32, color)));
    }
}

fn hertz(hz: u16) -> String {
    if hz >= 1000 {
        format!("{} kHz", f32::from(hz) / 1000.0)
    } else {
        format!("{hz} Hz")
    }
}

/// Today's local date as `YYYY-MM-DD`.
fn today() -> Option<String> {
    let output = Command::new("date").arg("+%F").output().ok()?;
    let date = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (date.len() == 10).then_some(date)
}
