use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use openscq30_lib::settings::{Equalizer, ModifiableSelectCommand, SettingId, Value};
use serde::{Deserialize, Serialize};

/// Quietest and loudest test levels, in dB relative to full scale.
pub const START_DB: f32 = -70.0;
pub const MAX_DB: f32 = -10.0;
const STEP_DB: f32 = 5.0;
/// Each level lasts two tone pulses.
const LEVEL_TIME: Duration = Duration::from_secs(1);
/// Output buffering plus reaction time: a press refers to what was playing this long ago.
const LAG: Duration = Duration::from_millis(600);
/// Presses this soon after a band starts belong to the previous band and are ignored.
const GRACE: Duration = Duration::from_secs(1);
/// A longer gap between frames means the window was not shown; the test pauses meanwhile.
const MAX_FRAME_GAP: Duration = Duration::from_millis(250);
const MAX_GAIN_DB: f32 = 6.0;
/// Ears this far apart at a band are worth a mention.
pub const EAR_DIFFERENCE_DB: f32 = 15.0;

/// Hearing threshold of young adults with normal hearing (ISO 226:2003), in dB SPL. Below
/// 200 Hz the reference stays flat: there the earbuds' fit and tuning dominate the result.
const REFERENCE: [(f32, f32); 19] = [
    (200.0, 14.4),
    (250.0, 11.4),
    (315.0, 8.6),
    (400.0, 6.2),
    (500.0, 4.4),
    (630.0, 3.0),
    (800.0, 2.2),
    (1000.0, 2.4),
    (1250.0, 3.5),
    (1600.0, 1.7),
    (2000.0, -1.3),
    (2500.0, -4.2),
    (3150.0, -6.0),
    (4000.0, -5.4),
    (5000.0, -1.5),
    (6300.0, 6.0),
    (8000.0, 12.6),
    (10000.0, 13.9),
    (12500.0, 12.3),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ear {
    Left,
    Right,
}

/// What to play now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub ear: Ear,
    pub hz: u16,
    pub db: f32,
}

/// Quietest level heard per band, per ear, in dB relative to full scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Thresholds {
    /// Bands where the ears differ by at least [`EAR_DIFFERENCE_DB`].
    #[must_use]
    pub fn uneven(&self, bands: &[u16]) -> Vec<u16> {
        self.left
            .iter()
            .zip(&self.right)
            .zip(bands)
            .filter(|((left, right), _)| (*left - *right).abs() >= EAR_DIFFERENCE_DB)
            .map(|(_, hz)| *hz)
            .collect()
    }

    /// Nothing was heard at all, so sound most likely did not reach the listener.
    #[must_use]
    pub fn silent(&self) -> bool {
        self.left.iter().chain(&self.right).all(|db| *db >= MAX_DB)
    }
}

/// An ascending-level test: each band of each ear starts quiet and gets louder until heard.
pub struct Audiogram {
    bands: Vec<u16>,
    heard: Vec<f32>,
    started: Instant,
    frame: Instant,
}

impl Audiogram {
    #[must_use]
    pub fn new(bands: &[u16], now: Instant) -> Self {
        Self {
            bands: bands.to_vec(),
            heard: Vec::with_capacity(bands.len() * 2),
            started: now,
            frame: now,
        }
    }

    #[must_use]
    pub fn bands(&self) -> &[u16] {
        &self.bands
    }

    /// `(done, total)` steps, a step being one band of one ear.
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        (self.heard.len(), self.bands.len() * 2)
    }

    #[must_use]
    pub fn tone(&self, now: Instant) -> Option<Tone> {
        let step = self.heard.len();
        if step >= self.bands.len() * 2 {
            return None;
        }
        let ear = if step < self.bands.len() {
            Ear::Left
        } else {
            Ear::Right
        };
        Some(Tone {
            ear,
            hz: self.bands[step % self.bands.len()],
            db: level(now.saturating_duration_since(self.started)),
        })
    }

    /// The listener heard a beep; credits the level that was playing a moment ago.
    pub fn heard(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.started);
        if elapsed >= GRACE && self.tone(now).is_some() {
            self.record(level(elapsed.saturating_sub(LAG)), now);
        }
    }

    /// Call every frame: pauses over gaps and moves on once the loudest level has gone unheard.
    pub fn tick(&mut self, now: Instant) {
        let gap = now.saturating_duration_since(self.frame);
        self.frame = now;
        if gap > MAX_FRAME_GAP {
            self.started += gap;
        }
        if self.tone(now).is_some()
            && now.saturating_duration_since(self.started) >= ramp_time() + LAG
        {
            self.record(MAX_DB, now);
        }
    }

    fn record(&mut self, db: f32, now: Instant) {
        self.heard.push(db);
        self.started = now;
    }

    #[must_use]
    pub fn finish(&self) -> Option<Thresholds> {
        let (left, right) = self.heard.split_at_checked(self.bands.len())?;
        (right.len() == self.bands.len()).then(|| Thresholds {
            left: left.to_vec(),
            right: right.to_vec(),
        })
    }
}

fn ramp_time() -> Duration {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "13 levels"
    )]
    let levels = ((MAX_DB - START_DB) / STEP_DB) as u32 + 1;
    LEVEL_TIME * levels
}

fn level(elapsed: Duration) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a few dozen levels")]
    let steps = (elapsed.as_millis() / LEVEL_TIME.as_millis()) as f32;
    (START_DB + steps * STEP_DB).min(MAX_DB)
}

fn reference(hz: u16) -> f32 {
    let hz = f32::from(hz);
    let (first, last) = (REFERENCE[0], REFERENCE[REFERENCE.len() - 1]);
    if hz <= first.0 {
        return first.1;
    }
    if hz >= last.0 {
        return last.1;
    }
    let upper = REFERENCE.iter().position(|(f, _)| *f >= hz).unwrap_or(1);
    let ((f0, db0), (f1, db1)) = (REFERENCE[upper - 1], REFERENCE[upper]);
    db0 + (db1 - db0) * (hz / f0).log2() / (f1 / f0).log2()
}

/// Equalizer values that lift the bands heard worse than a normal ear would, relative to the
/// other bands, by half the difference and at most 6 dB. Both ears are averaged.
#[must_use]
pub fn gains(thresholds: &Thresholds, equalizer: &Equalizer) -> Vec<i16> {
    let deviation: Vec<f32> = thresholds
        .left
        .iter()
        .zip(&thresholds.right)
        .zip(equalizer.band_hz.iter())
        .map(|((left, right), hz)| (left + right) / 2.0 - reference(*hz))
        .collect();
    let median = median(&deviation);
    let scale = 10f32.powi(i32::from(equalizer.fraction_digits));
    deviation
        .iter()
        .map(|level| {
            let gain = ((level - median) * 0.5).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "clamped to the device range"
            )]
            let units = (gain * scale)
                .round()
                .clamp(equalizer.min.into(), equalizer.max.into()) as i16;
            units
        })
        .collect()
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    match sorted.len() {
        0 => 0.0,
        n if n % 2 == 1 => sorted[n / 2],
        n => (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0,
    }
}

/// Switches to a custom equalizer with `values` and saves it as profile `name`.
#[must_use]
pub fn save(equalizer: SettingId, values: Vec<i16>, name: &str) -> Vec<(SettingId, Value)> {
    vec![
        (
            SettingId::PresetEqualizerProfile,
            Value::OptionalString(None),
        ),
        (equalizer, Value::I16Vec(values)),
        (
            SettingId::CustomEqualizerProfile,
            Value::ModifiableSelectCommand(ModifiableSelectCommand::Add(name.to_owned().into())),
        ),
    ]
}

/// `base`, or `base 2`, `base 3`… so an existing profile is not replaced.
#[must_use]
pub fn unique_name(base: &str, taken: &[String]) -> String {
    (1..)
        .map(|index| {
            if index == 1 {
                base.to_owned()
            } else {
                format!("{base} {index}")
            }
        })
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| base.to_owned())
}

/// One finished test, kept on this computer only.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub t: u64,
    pub device: String,
    pub bands: Vec<u16>,
    #[serde(flatten)]
    pub thresholds: Thresholds,
}

#[must_use]
pub fn log_path() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join("soundcore-control")
            .join("hearing.jsonl"),
    )
}

pub fn append(path: &Path, record: &Record) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut line = serde_json::to_string(record).map_err(io::Error::other)?;
    line.push('\n');
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?
        .write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> impl Fn(u64) -> Instant {
        let start = Instant::now();
        move |millis| start + Duration::from_millis(millis)
    }

    /// Ticks every 50 ms up to `until`, like a repainting window.
    fn run(test: &mut Audiogram, at: &impl Fn(u64) -> Instant, from: u64, until: u64) {
        for millis in (from..=until).step_by(50) {
            test.tick(at(millis));
        }
    }

    #[test]
    fn walks_both_ears_with_rising_levels() {
        let at = clock();
        let mut test = Audiogram::new(&[100, 1000], at(0));
        assert_eq!(
            test.tone(at(0)),
            Some(Tone {
                ear: Ear::Left,
                hz: 100,
                db: -70.0
            })
        );
        run(&mut test, &at, 0, 2600);
        assert_eq!(test.tone(at(2600)).unwrap().db, -60.0);
        test.heard(at(2600));
        assert_eq!(test.progress(), (1, 4));
        assert_eq!(test.tone(at(2600)).unwrap().hz, 1000);
        run(&mut test, &at, 2600, 2600 + 13_550);
        assert_eq!(test.progress(), (1, 4));
        run(&mut test, &at, 2600 + 13_550, 2600 + 13_600);
        assert_eq!(test.progress(), (2, 4));
        let right = test.tone(at(16_200)).unwrap();
        assert_eq!((right.ear, right.hz, right.db), (Ear::Right, 100, -70.0));
        run(&mut test, &at, 16_200, 17_400);
        test.heard(at(17_400));
        assert_eq!(test.finish(), None);
        run(&mut test, &at, 17_400, 18_600);
        test.heard(at(18_600));
        assert_eq!(test.tone(at(18_600)), None);
        assert_eq!(
            test.finish(),
            Some(Thresholds {
                left: vec![-60.0, -10.0],
                right: vec![-70.0, -70.0]
            })
        );
    }

    #[test]
    fn ignores_presses_meant_for_the_previous_band() {
        let at = clock();
        let mut test = Audiogram::new(&[100, 1000], at(0));
        test.heard(at(500));
        assert_eq!(test.progress(), (0, 4));
        run(&mut test, &at, 0, 4000);
        test.heard(at(4000));
        test.heard(at(4300));
        assert_eq!(test.progress(), (1, 4));
        run(&mut test, &at, 4000, 4000 + 13_400);
        test.heard(at(4000 + 13_400));
        assert_eq!(test.finish(), None);
        assert_eq!(test.heard, [-55.0, -10.0]);
    }

    #[test]
    fn pauses_while_the_window_is_hidden() {
        let at = clock();
        let mut test = Audiogram::new(&[100], at(0));
        run(&mut test, &at, 0, 2000);
        test.tick(at(60_000));
        assert_eq!(test.progress(), (0, 2));
        assert_eq!(test.tone(at(60_000)).unwrap().db, -60.0);
    }

    #[test]
    fn corrects_for_normal_hearing_and_clamps() {
        let equalizer = Equalizer {
            band_hz: vec![100, 400, 1000, 3150, 12500].into(),
            fraction_digits: 1,
            min: -120,
            max: 50,
        };
        let normal = Thresholds {
            left: vec![
                -50.0 + 14.4,
                -50.0 + 6.2,
                -50.0 + 2.4,
                -50.0 - 6.0,
                -50.0 + 12.3,
            ],
            right: vec![
                -50.0 + 14.4,
                -50.0 + 6.2,
                -50.0 + 2.4,
                -50.0 - 6.0,
                -50.0 + 12.3,
            ],
        };
        assert_eq!(gains(&normal, &equalizer), [0, 0, 0, 0, 0]);
        let worse_400 = Thresholds {
            left: vec![-35.6, -23.8, -47.6, -56.0, -37.7],
            right: vec![-35.6, -23.8, -47.6, -56.0, -37.7],
        };
        assert_eq!(gains(&worse_400, &equalizer), [0, 50, 0, 0, 0]);
        assert!((reference(800) - 2.2).abs() < 0.01);
        assert!((reference(1600) - 1.7).abs() < 0.01);
        assert!((reference(6400) - 6.4).abs() < 0.2);
    }

    #[test]
    fn spots_uneven_ears_and_silence() {
        let thresholds = Thresholds {
            left: vec![-60.0, -40.0],
            right: vec![-45.0, -45.0],
        };
        assert_eq!(thresholds.uneven(&[100, 200]), [100]);
        assert!(!thresholds.silent());
        let silent = Thresholds {
            left: vec![MAX_DB],
            right: vec![MAX_DB],
        };
        assert!(silent.silent());
    }

    #[test]
    fn saves_as_a_new_custom_profile() {
        let changes = save(SettingId::VolumeAdjustments, vec![1, 2], "Hearing");
        assert_eq!(changes[0].0, SettingId::PresetEqualizerProfile);
        assert_eq!(
            changes[1],
            (SettingId::VolumeAdjustments, Value::I16Vec(vec![1, 2]))
        );
        assert_eq!(changes[2].0, SettingId::CustomEqualizerProfile);
        let taken = ["Hearing".to_owned(), "Hearing 2".to_owned()];
        assert_eq!(unique_name("Hearing", &taken), "Hearing 3");
        assert_eq!(unique_name("Other", &taken), "Other");
    }

    #[test]
    fn appends_records() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-hearing-{}", std::process::id()));
        let path = directory.join("hearing.jsonl");
        let _ = fs::remove_dir_all(&directory);
        let record = Record {
            t: 1,
            device: "buds".into(),
            bands: vec![100],
            thresholds: Thresholds {
                left: vec![-50.0],
                right: vec![-45.0],
            },
        };
        append(&path, &record).unwrap();
        let line = fs::read_to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<Record>(line.trim()).unwrap(), record);
        fs::remove_dir_all(&directory).unwrap();
    }
}
