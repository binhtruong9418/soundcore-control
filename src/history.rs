use std::{
    fs,
    io::{self, BufRead, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::battery::Battery;

pub const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MIN_OBSERVED: u64 = 20 * 60;

/// One battery reading, written whenever a level changes. `session` is when the connection began,
/// so time spent switched off is not counted as discharge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub t: u64,
    pub device: String,
    pub session: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single: Option<u8>,
    #[serde(default)]
    pub charging: bool,
}

impl Sample {
    #[must_use]
    pub fn new(t: u64, device: &str, session: u64, battery: &Battery) -> Self {
        let percent = |level: Option<crate::battery::Level>| level.map(|level| level.percent);
        Self {
            t,
            device: device.to_owned(),
            session,
            left: percent(battery.left),
            right: percent(battery.right),
            case: percent(battery.case),
            single: percent(battery.single),
            charging: battery.charging(),
        }
    }

    #[must_use]
    pub fn lowest(&self) -> Option<u8> {
        self.single
            .or_else(|| self.left.into_iter().chain(self.right).min())
    }

    /// Same readings, ignoring time and session.
    #[must_use]
    pub fn same_levels(&self, other: &Self) -> bool {
        (self.left, self.right, self.case, self.single, self.charging)
            == (
                other.left,
                other.right,
                other.case,
                other.single,
                other.charging,
            )
    }
}

#[must_use]
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[must_use]
pub fn path() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join("soundcore-control")
            .join("battery.jsonl"),
    )
}

pub fn append(path: &Path, sample: &Sample) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut line = serde_json::to_string(sample).map_err(io::Error::other)?;
    line.push('\n');
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Readings of `device` taken at or after `since`, oldest first. Unreadable lines are skipped.
#[must_use]
pub fn load(path: &Path, device: &str, since: u64) -> Vec<Sample> {
    let Ok(file) = fs::File::open(path) else {
        return Vec::new();
    };
    io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Sample>(&line).ok())
        .filter(|sample| sample.device == device && sample.t >= since)
        .collect()
}

/// Rewrites the log without readings older than `keep`.
pub fn prune(path: &Path, now: u64, keep: Duration) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let cutoff = now.saturating_sub(keep.as_secs());
    let kept: String = text
        .lines()
        .filter(|line| serde_json::from_str::<Sample>(line).is_ok_and(|sample| sample.t >= cutoff))
        .map(|line| format!("{line}\n"))
        .collect();
    if kept.len() == text.len() {
        return Ok(());
    }
    let temporary = path.with_extension("jsonl.tmp");
    fs::write(&temporary, kept)?;
    fs::rename(temporary, path)
}

/// Time left at `now`, at the discharge rate measured since the last charge counting only connected
/// time. `None` until at least one 10 % drop over 20 minutes of use has been seen.
#[must_use]
pub fn estimate(samples: &[Sample], now: u64) -> Option<Duration> {
    let start = samples
        .windows(2)
        .rposition(|pair| {
            pair[1].charging
                || pair[1]
                    .lowest()
                    .zip(pair[0].lowest())
                    .is_some_and(|(b, a)| b > a)
        })
        .map_or(0, |index| index + 1);
    let recent = samples.get(start..)?;
    let recent = &recent[recent.iter().position(|sample| !sample.charging)?..];
    let current = recent.last()?;
    if current.charging {
        return None;
    }
    let (mut dropped, mut elapsed) = (0u64, 0u64);
    for session in recent.chunk_by(|a, b| a.session == b.session) {
        let (first, last) = (session.first()?, session.last()?);
        if let (Some(from), Some(to)) = (first.lowest(), last.lowest()) {
            dropped += u64::from(from.saturating_sub(to));
            elapsed += last.t.saturating_sub(first.t);
        }
    }
    if dropped == 0 || elapsed < MIN_OBSERVED {
        return None;
    }
    let left = u64::from(current.lowest()?) * elapsed / dropped;
    Some(Duration::from_secs(
        left.saturating_sub(now.saturating_sub(current.t)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: u64, session: u64, left: u8, right: u8) -> Sample {
        Sample {
            t,
            device: "buds".into(),
            session,
            left: Some(left),
            right: Some(right),
            case: None,
            single: None,
            charging: false,
        }
    }

    #[test]
    fn estimates_from_connected_time_since_the_last_charge() {
        let hour = 3600;
        let samples = [
            sample(0, 0, 40, 40),
            sample(hour, 0, 30, 40),
            sample(2 * hour, 0, 100, 100),
            sample(3 * hour, 0, 90, 100),
            sample(10 * hour, 10 * hour, 90, 90),
            sample(11 * hour, 10 * hour, 80, 90),
        ];
        assert_eq!(
            estimate(&samples, 11 * hour),
            Some(Duration::from_secs(8 * hour))
        );
        assert_eq!(
            estimate(&samples, 13 * hour),
            Some(Duration::from_secs(6 * hour))
        );
    }

    #[test]
    fn waits_for_enough_data() {
        assert_eq!(estimate(&[], 0), None);
        assert_eq!(estimate(&[sample(0, 0, 90, 90)], 0), None);
        assert_eq!(
            estimate(&[sample(0, 0, 90, 90), sample(600, 0, 80, 90)], 600),
            None
        );
        let mut charging = sample(3600, 0, 80, 90);
        charging.charging = true;
        assert_eq!(estimate(&[sample(0, 0, 90, 90), charging], 3600), None);
    }

    #[test]
    fn ignores_time_spent_plugged_in() {
        let hour = 3600;
        let single = |t, level, charging| Sample {
            left: None,
            right: None,
            single: Some(level),
            charging,
            ..sample(t, 0, 0, 0)
        };
        let samples = [
            single(0, 90, true),
            single(hour, 100, true),
            single(8 * hour, 100, false),
            single(9 * hour, 90, false),
        ];
        assert_eq!(
            estimate(&samples, 9 * hour),
            Some(Duration::from_secs(9 * hour))
        );
    }

    #[test]
    fn appends_loads_and_prunes() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-history-{}", std::process::id()));
        let path = directory.join("battery.jsonl");
        let _ = fs::remove_dir_all(&directory);
        let mut other = sample(500, 0, 50, 50);
        other.device = "other".into();
        for entry in [sample(100, 0, 90, 90), sample(500, 0, 80, 90), other] {
            append(&path, &entry).unwrap();
        }
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"not json\n")
            .unwrap();
        assert_eq!(load(&path, "buds", 0).len(), 2);
        assert_eq!(load(&path, "buds", 200), [sample(500, 0, 80, 90)]);
        prune(&path, 1000, Duration::from_secs(600)).unwrap();
        assert_eq!(load(&path, "buds", 0), [sample(500, 0, 80, 90)]);
        assert_eq!(load(&path, "other", 0).len(), 1);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn compares_levels_without_time() {
        assert!(sample(1, 1, 50, 60).same_levels(&sample(9, 9, 50, 60)));
        assert!(!sample(1, 1, 50, 60).same_levels(&sample(1, 1, 40, 60)));
        assert_eq!(sample(0, 0, 50, 60).lowest(), Some(50));
    }
}
