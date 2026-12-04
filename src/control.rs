use std::borrow::Cow;

use anyhow::{Context, Result, bail};
use openscq30_i18n::Translate;
use openscq30_lib::settings::{Equalizer, Range, Select, Setting, SettingId, Value};

use crate::state::DaemonState;

pub const ALIASES: &[(&str, SettingId)] = &[
    ("ambient", SettingId::AmbientSoundMode),
    ("nc-mode", SettingId::NoiseCancelingMode),
    ("nc-level", SettingId::ManualNoiseCanceling),
    ("eq", SettingId::PresetEqualizerProfile),
    ("profile", SettingId::CustomEqualizerProfile),
];

/// Lowercase alphanumerics only, so `noise-canceling`, `NoiseCanceling` and `noise_canceling` match.
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Built-in ids in CLI spelling: `NoiseCanceling` → `noise-canceling`.
#[must_use]
pub fn kebab(text: &str) -> String {
    if !text.chars().all(|c| c.is_ascii_alphanumeric()) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 4);
    for (index, c) in text.chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

pub fn resolve<'a>(input: &str, state: &'a DaemonState) -> Result<(SettingId, &'a Setting)> {
    let wanted = normalize(input);
    if wanted.is_empty() {
        bail!("missing setting name");
    }
    let alias = ALIASES
        .iter()
        .find(|(alias, _)| normalize(alias) == wanted)
        .map(|(_, id)| *id);
    let id = alias.or_else(|| {
        state
            .categories
            .iter()
            .flat_map(|category| &category.settings)
            .map(|(id, _)| *id)
            .find(|id| normalize(&id.to_string()) == wanted || normalize(&id.translate()) == wanted)
    });
    match id {
        Some(id) => state
            .setting(id)
            .map(|setting| (id, setting))
            .with_context(|| format!("{} is not available on this device", kebab(&id.to_string()))),
        None => bail!("unknown setting {input}; run `soundcore-control settings`"),
    }
}

pub fn parse_value(setting: &Setting, input: &str) -> Result<Value> {
    let input = input.trim();
    let word = normalize(input);
    Ok(match setting {
        Setting::Toggle { value } => Value::Bool(match word.as_str() {
            "on" | "true" | "yes" | "1" => true,
            "off" | "false" | "no" | "0" => false,
            "toggle" => !value,
            _ => bail!("expected on, off or toggle"),
        }),
        Setting::I32Range { setting, .. } => Value::I32(range_value(setting, input)?),
        Setting::Select { setting, .. } | Setting::ModifiableSelect { setting, .. } => {
            Value::String(option(setting, input)?)
        }
        Setting::OptionalSelect { setting, .. } => Value::OptionalString(optional_option(
            setting,
            input,
            &["none", "disabled", "off"],
        )?),
        Setting::PresetEqualizerProfileSelect { select, .. } => {
            Value::OptionalString(optional_option(select, input, &["custom", "none"])?)
        }
        Setting::Equalizer {
            read_only: true, ..
        } => bail!("the equalizer follows the preset; run `set eq custom` first"),
        Setting::Equalizer { setting, .. } => Value::I16Vec(equalizer_values(setting, input)?),
        Setting::Action if matches!(word.as_str(), "run" | "now") => Value::Bool(true),
        Setting::Action => bail!("expected run"),
        Setting::TimeOfDay { .. } => Value::I32(time_of_day(input)?),
        Setting::HueColorPicker { .. } => {
            let hue: f32 = input.parse().context("expected a hue in degrees")?;
            if !(0.0..=360.0).contains(&hue) {
                bail!("hue must be between 0 and 360");
            }
            Value::F32(hue)
        }
        _ => bail!("this setting cannot be changed from the command line"),
    })
}

/// The value after the current one: the next option (wrapping), the next step, or the toggled state.
/// Sound modes skip those the device leaves out of its button cycle (`*ModeInCycle` toggles).
pub fn next_value(state: &DaemonState, id: SettingId, setting: &Setting) -> Result<Value> {
    let in_cycle = |option: &str| {
        id != SettingId::AmbientSoundMode || {
            let toggle = normalize(option) + "modeincycle";
            !state
                .categories
                .iter()
                .flat_map(|category| &category.settings)
                .any(|(id, setting)| {
                    normalize(&id.to_string()) == toggle
                        && matches!(setting, Setting::Toggle { value: false })
                })
        }
    };
    Ok(match setting {
        Setting::Toggle { value } => Value::Bool(!value),
        Setting::I32Range { setting, value } => {
            let (start, end) = (*setting.range.start(), *setting.range.end());
            Value::I32(
                value
                    .checked_add(setting.step.max(1))
                    .filter(|next| (start..=end).contains(next))
                    .unwrap_or(start),
            )
        }
        Setting::Select { setting, value } => {
            Value::String(next_option(setting, Some(value), in_cycle)?)
        }
        Setting::ModifiableSelect { setting, value } => {
            Value::String(next_option(setting, value.as_ref(), |_| true)?)
        }
        Setting::OptionalSelect { setting, value } => {
            Value::OptionalString(Some(next_option(setting, value.as_ref(), |_| true)?))
        }
        Setting::PresetEqualizerProfileSelect { select, value, .. } => {
            Value::OptionalString(Some(next_option(select, value.as_ref(), |_| true)?))
        }
        _ => bail!("only toggles, ranges and selects can be cycled"),
    })
}

/// The first allowed option after `current`, wrapping; any next option when none is allowed.
fn next_option(
    select: &Select,
    current: Option<&Cow<'static, str>>,
    allowed: impl Fn(&str) -> bool,
) -> Result<Cow<'static, str>> {
    let count = select.options.len();
    if count == 0 {
        bail!("no options to cycle");
    }
    let start = current
        .and_then(|current| select.options.iter().position(|option| option == current))
        .map_or(0, |index| index + 1);
    let candidates = (0..count).map(|offset| &select.options[(start + offset) % count]);
    Ok(candidates
        .clone()
        .find(|option| allowed(option))
        .or_else(|| candidates.clone().next())
        .expect("count > 0")
        .clone())
}

/// Current value and accepted input, for listing. User-named options are shown as stored.
#[must_use]
pub fn describe(setting: &Setting) -> (String, String) {
    let options = |select: &Select, extra: Option<&str>, spell: fn(&str) -> String| {
        let list: Vec<_> = extra
            .into_iter()
            .map(str::to_owned)
            .chain(select.options.iter().map(|option| spell(option)))
            .collect();
        if list.is_empty() {
            "no options yet".to_owned()
        } else {
            list.join(" | ")
        }
    };
    let optional = |value: Option<&Cow<'static, str>>, none: &str, spell: fn(&str) -> String| {
        value.map_or_else(|| none.to_owned(), |value| spell(value))
    };
    let raw: fn(&str) -> String = str::to_owned;
    match setting {
        Setting::Toggle { value } => (on_off(*value).into(), "on | off | toggle".into()),
        Setting::I32Range { setting, value } => (
            value.to_string(),
            format!(
                "{}..{} step {}",
                setting.range.start(),
                setting.range.end(),
                setting.step
            ),
        ),
        Setting::Select { setting, value } => (kebab(value), options(setting, None, kebab)),
        Setting::OptionalSelect { setting, value } => (
            optional(value.as_ref(), "none", kebab),
            options(setting, Some("none"), kebab),
        ),
        Setting::ModifiableSelect { setting, value } => (
            optional(value.as_ref(), "-", raw),
            options(setting, None, raw),
        ),
        Setting::PresetEqualizerProfileSelect { select, value, .. } => (
            optional(value.as_ref(), "custom", kebab),
            options(select, Some("custom"), kebab),
        ),
        Setting::Equalizer {
            setting,
            read_only,
            value,
        } => (
            value
                .iter()
                .map(|gain| format_db(*gain, setting.fraction_digits))
                .collect::<Vec<_>>()
                .join(","),
            if *read_only {
                "follows the preset (set eq custom to edit)".into()
            } else {
                format!(
                    "{} gains in dB, {}..{}",
                    setting.band_hz.len(),
                    format_db(setting.min, setting.fraction_digits),
                    format_db(setting.max, setting.fraction_digits)
                )
            },
        ),
        Setting::Information {
            translated_value, ..
        } => (translated_value.clone(), "read only".into()),
        Setting::Action => ("-".into(), "run".into()),
        Setting::TimeOfDay {
            minutes_after_midnight,
        } => (
            format!(
                "{:02}:{:02}",
                minutes_after_midnight / 60,
                minutes_after_midnight % 60
            ),
            "HH:MM".into(),
        ),
        Setting::HueColorPicker { hue } => (format!("{hue:.0}"), "0..360".into()),
        _ => ("-".into(), "not settable here".into()),
    }
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

/// Exact id, then exact label, then a unique loose match; never guesses between two options.
fn option(select: &Select, input: &str) -> Result<Cow<'static, str>> {
    let labelled = || select.options.iter().zip(&select.localized_options);
    if let Some(option) = select.options.iter().find(|option| *option == input) {
        return Ok(option.clone());
    }
    if let Some((option, _)) = labelled().find(|(_, label)| *label == input) {
        return Ok(option.clone());
    }
    let wanted = normalize(input);
    let mut matches: Vec<&Cow<'static, str>> = Vec::new();
    if !wanted.is_empty() {
        for (option, label) in labelled() {
            if (normalize(option) == wanted || normalize(label) == wanted)
                && !matches.contains(&option)
            {
                matches.push(option);
            }
        }
    }
    match matches.as_slice() {
        [option] => Ok((*option).clone()),
        [] if select.options.is_empty() => bail!("there are no options yet"),
        [] => {
            let valid: Vec<_> = select.options.iter().map(|option| kebab(option)).collect();
            bail!("expected one of: {}", valid.join(", "))
        }
        several => {
            let names: Vec<_> = several.iter().map(|option| format!("{option:?}")).collect();
            bail!(
                "{input:?} matches {}; type the exact name",
                names.join(", ")
            )
        }
    }
}

/// An option, or `None` for one of `keywords` when no option has that name.
fn optional_option(
    select: &Select,
    input: &str,
    keywords: &[&str],
) -> Result<Option<Cow<'static, str>>> {
    match option(select, input) {
        Ok(option) => Ok(Some(option)),
        Err(_) if keywords.contains(&normalize(input).as_str()) => Ok(None),
        Err(error) => Err(error),
    }
}

fn range_value(setting: &Range<i32>, input: &str) -> Result<i32> {
    let value: i32 = input.parse().context("expected a whole number")?;
    let (start, end) = (*setting.range.start(), *setting.range.end());
    if !setting.range.contains(&value) || (value - start) % setting.step.max(1) != 0 {
        bail!("expected {start}..{end} in steps of {}", setting.step);
    }
    Ok(value)
}

fn equalizer_values(setting: &Equalizer, input: &str) -> Result<Vec<i16>> {
    let scale = 10f64.powi(i32::from(setting.fraction_digits));
    let values = input
        .split(',')
        .map(|part| {
            let db: f64 = part
                .trim()
                .parse()
                .with_context(|| format!("{part:?} is not a number"))?;
            let raw = (db * scale).round();
            if !raw.is_finite() || raw < f64::from(setting.min) || raw > f64::from(setting.max) {
                bail!(
                    "gains must be between {} and {} dB",
                    format_db(setting.min, setting.fraction_digits),
                    format_db(setting.max, setting.fraction_digits)
                );
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "checked against i16 bounds"
            )]
            Ok(raw as i16)
        })
        .collect::<Result<Vec<_>>>()?;
    if values.len() != setting.band_hz.len() {
        bail!("expected {} comma-separated gains", setting.band_hz.len());
    }
    Ok(values)
}

fn format_db(value: i16, fraction_digits: i16) -> String {
    let scale = 10f64.powi(i32::from(fraction_digits));
    let digits = usize::try_from(fraction_digits).unwrap_or(0);
    format!("{:.digits$}", f64::from(value) / scale)
}

fn time_of_day(input: &str) -> Result<i32> {
    let parse = |part: &str| {
        part.parse::<u8>()
            .ok()
            .filter(|_| part.chars().all(|c| c.is_ascii_digit()))
    };
    let (hours, minutes) = input
        .split_once(':')
        .and_then(|(hours, minutes)| Some((parse(hours)?, parse(minutes)?)))
        .filter(|(hours, minutes)| *hours < 24 && *minutes < 60)
        .context("expected a time between 00:00 and 23:59")?;
    Ok(i32::from(hours) * 60 + i32::from(minutes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Category, Connection};
    use openscq30_lib::settings::CategoryId;

    fn select(options: &[&'static str], labels: &[&str]) -> Select {
        Select {
            options: options
                .iter()
                .map(|option| Cow::Borrowed(*option))
                .collect(),
            localized_options: labels.iter().map(|label| (*label).to_owned()).collect(),
        }
    }

    fn ambient() -> Setting {
        Setting::Select {
            setting: select(
                &["Normal", "Transparency", "NoiseCanceling"],
                &["Normal", "Transparency", "Noise Canceling"],
            ),
            value: Cow::Borrowed("NoiseCanceling"),
        }
    }

    fn level() -> Setting {
        Setting::I32Range {
            setting: Range {
                range: 1..=5,
                step: 1,
            },
            value: 5,
        }
    }

    fn state() -> DaemonState {
        DaemonState {
            connection: Connection::Connected,
            categories: vec![Category {
                id: CategoryId::SoundModes,
                settings: vec![
                    (SettingId::AmbientSoundMode, ambient()),
                    (SettingId::ManualNoiseCanceling, level()),
                    (SettingId::TouchTone, Setting::Toggle { value: true }),
                ],
            }],
            ..DaemonState::default()
        }
    }

    fn next(setting: &Setting) -> Result<Value> {
        next_value(
            &DaemonState::default(),
            SettingId::AmbientSoundMode,
            setting,
        )
    }

    #[test]
    fn ambient_cycle_follows_button_cycle() {
        let mut state = state();
        state.categories[0].settings.extend([
            (
                SettingId::NormalModeInCycle,
                Setting::Toggle { value: false },
            ),
            (
                SettingId::TransparencyModeInCycle,
                Setting::Toggle { value: true },
            ),
        ]);
        let cycle = |state: &DaemonState| {
            let setting = state.setting(SettingId::AmbientSoundMode).unwrap();
            next_value(state, SettingId::AmbientSoundMode, setting).unwrap()
        };
        assert_eq!(cycle(&state), Value::String("Transparency".into()));
        let Some(Setting::Select { value, .. }) = state.categories[0]
            .settings
            .iter_mut()
            .find_map(|(id, setting)| (*id == SettingId::AmbientSoundMode).then_some(setting))
        else {
            unreachable!()
        };
        *value = "Transparency".into();
        assert_eq!(cycle(&state), Value::String("NoiseCanceling".into()));
    }

    #[test]
    fn resolves_aliases_and_any_spelling() {
        let state = state();
        for input in [
            "ambient",
            "ambient-sound-mode",
            "AmbientSoundMode",
            "AMBIENT_SOUND_MODE",
        ] {
            assert_eq!(
                resolve(input, &state).unwrap().0,
                SettingId::AmbientSoundMode
            );
        }
        assert_eq!(
            resolve("nc-level", &state).unwrap().0,
            SettingId::ManualNoiseCanceling
        );
        assert_eq!(
            resolve("touch tone", &state).unwrap().0,
            SettingId::TouchTone
        );
        let missing = resolve("eq", &state).unwrap_err().to_string();
        assert!(missing.contains("not available"), "{missing}");
        assert!(resolve("bogus", &state).is_err());
    }

    #[test]
    fn parses_select_by_id_or_label() {
        let setting = ambient();
        for input in ["noise-canceling", "NoiseCanceling", "Noise Canceling"] {
            assert_eq!(
                parse_value(&setting, input).unwrap(),
                Value::String("NoiseCanceling".into())
            );
        }
        let error = parse_value(&setting, "loud").unwrap_err().to_string();
        assert!(
            error.contains("normal, transparency, noise-canceling"),
            "{error}"
        );
    }

    #[test]
    fn parses_toggles_ranges_and_times() {
        let toggle = Setting::Toggle { value: true };
        assert_eq!(parse_value(&toggle, "off").unwrap(), Value::Bool(false));
        assert_eq!(parse_value(&toggle, "toggle").unwrap(), Value::Bool(false));
        assert!(parse_value(&toggle, "maybe").is_err());
        assert_eq!(parse_value(&level(), "3").unwrap(), Value::I32(3));
        assert!(parse_value(&level(), "6").is_err());
        assert!(parse_value(&level(), "x").is_err());
        let time = Setting::TimeOfDay {
            minutes_after_midnight: 0,
        };
        assert_eq!(parse_value(&time, "07:30").unwrap(), Value::I32(450));
        assert!(parse_value(&time, "24:00").is_err());
    }

    #[test]
    fn parses_presets_and_equalizer_gains() {
        let equalizer = Equalizer {
            band_hz: Cow::Borrowed(&[100, 1000, 10000]),
            fraction_digits: 1,
            min: -120,
            max: 120,
        };
        let preset = Setting::PresetEqualizerProfileSelect {
            equalizer: equalizer.clone(),
            select: select(
                &["SoundcoreSignature", "Acoustic"],
                &["Soundcore Signature", "Acoustic"],
            ),
            presets: vec![],
            value: None,
        };
        assert_eq!(
            parse_value(&preset, "Soundcore Signature").unwrap(),
            Value::OptionalString(Some("SoundcoreSignature".into()))
        );
        assert_eq!(
            parse_value(&preset, "custom").unwrap(),
            Value::OptionalString(None)
        );
        let bands = Setting::Equalizer {
            setting: equalizer,
            read_only: false,
            value: vec![0, 0, 0],
        };
        assert_eq!(
            parse_value(&bands, "1.5, -2, 0").unwrap(),
            Value::I16Vec(vec![15, -20, 0])
        );
        assert!(parse_value(&bands, "1,2").is_err());
        assert!(parse_value(&bands, "13,0,0").is_err());
    }

    #[test]
    fn cycles_and_wraps() {
        assert_eq!(next(&ambient()).unwrap(), Value::String("Normal".into()));
        assert_eq!(next(&level()).unwrap(), Value::I32(1));
        assert_eq!(
            next(&Setting::Toggle { value: false }).unwrap(),
            Value::Bool(true)
        );
        assert!(next(&Setting::Action).is_err());
    }

    #[test]
    fn describes_in_cli_spelling() {
        assert_eq!(
            describe(&ambient()),
            (
                "noise-canceling".into(),
                "normal | transparency | noise-canceling".into()
            )
        );
        assert_eq!(describe(&level()), ("5".into(), "1..5 step 1".into()));
        assert_eq!(kebab("Alarm1Enabled"), "alarm1-enabled");
        assert_eq!(kebab("My Bass"), "My Bass");
    }

    #[test]
    fn matches_exact_names_before_loose_ones() {
        let profiles = select(
            &["Bass", "Bass+", "Nhạc", "Nhac"],
            &["Bass", "Bass+", "Nhạc", "Nhac"],
        );
        assert_eq!(option(&profiles, "Bass+").unwrap(), "Bass+");
        assert_eq!(option(&profiles, "Nhạc").unwrap(), "Nhạc");
        assert_eq!(option(&profiles, "nhạc").unwrap(), "Nhạc");
        let error = option(&profiles, "bass").unwrap_err().to_string();
        assert!(error.contains("type the exact name"), "{error}");
        assert!(option(&profiles, "!!").is_err());
        let empty = select(&[], &[]);
        assert!(
            option(&empty, "x")
                .unwrap_err()
                .to_string()
                .contains("no options")
        );
    }

    #[test]
    fn keywords_yield_to_real_options() {
        let optional = Setting::OptionalSelect {
            setting: select(&["Off", "On"], &["Off", "On"]),
            value: None,
        };
        assert_eq!(
            parse_value(&optional, "off").unwrap(),
            Value::OptionalString(Some("Off".into()))
        );
        assert_eq!(
            parse_value(&optional, "disabled").unwrap(),
            Value::OptionalString(None)
        );
        let profiles = Setting::ModifiableSelect {
            setting: select(&["Mine"], &["Mine"]),
            value: None,
        };
        assert_eq!(
            parse_value(&profiles, "Mine").unwrap(),
            Value::String("Mine".into())
        );
        assert_eq!(next(&profiles).unwrap(), Value::String("Mine".into()));
        assert_eq!(describe(&profiles), ("-".into(), "Mine".into()));
    }

    #[test]
    fn rejects_unsafe_input() {
        assert!(parse_value(&Setting::Action, "").is_err());
        assert_eq!(
            parse_value(&Setting::Action, "run").unwrap(),
            Value::Bool(true)
        );
        let hue = Setting::HueColorPicker { hue: 0.0 };
        assert_eq!(parse_value(&hue, "120").unwrap(), Value::F32(120.0));
        assert!(parse_value(&hue, "nan").is_err());
        let equalizer = Equalizer {
            band_hz: Cow::Borrowed(&[100]),
            fraction_digits: 0,
            min: -12,
            max: 12,
        };
        let locked = Setting::Equalizer {
            setting: equalizer.clone(),
            read_only: true,
            value: vec![0],
        };
        assert!(
            parse_value(&locked, "1")
                .unwrap_err()
                .to_string()
                .contains("set eq custom")
        );
        let open = Setting::Equalizer {
            setting: equalizer,
            read_only: false,
            value: vec![0],
        };
        assert!(parse_value(&open, "nan").is_err());
        assert!(parse_value(&open, "inf").is_err());
        let time = Setting::TimeOfDay {
            minutes_after_midnight: 0,
        };
        assert!(parse_value(&time, "-0:30").is_err());
        assert!(parse_value(&time, "+7:05").is_err());
    }

    #[test]
    fn range_cycling_survives_odd_ranges() {
        let zero_step = Setting::I32Range {
            setting: Range {
                range: 0..=2,
                step: 0,
            },
            value: 1,
        };
        assert_eq!(next(&zero_step).unwrap(), Value::I32(2));
        let at_max = Setting::I32Range {
            setting: Range {
                range: i32::MAX - 1..=i32::MAX,
                step: 1,
            },
            value: i32::MAX,
        };
        assert_eq!(next(&at_max).unwrap(), Value::I32(i32::MAX - 1));
        let below = Setting::I32Range {
            setting: Range {
                range: 5..=9,
                step: 1,
            },
            value: -3,
        };
        assert_eq!(next(&below).unwrap(), Value::I32(5));
    }
}
