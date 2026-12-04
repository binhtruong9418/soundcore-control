use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use openscq30_i18n::Translate;
use openscq30_lib::{DeviceModel, settings::SettingId};
use soundcore_control::{
    autostart,
    battery::Battery,
    catalog, config, control,
    daemon::{self, Backend},
    gui,
    ipc::DaemonProxy,
    state::DaemonState,
    window,
};
use tracing_subscriber::EnvFilter;

const USAGE: &str = "\
Usage: soundcore-control [COMMAND]

Commands:
  (none)            Open the control window (starts the tray service if needed)
  daemon            Run the tray service that keeps the device connected
  daemon --demo [MODEL]
                    Run the tray service against a simulated device (default A3959)
  status [--json]   Print the current connection and battery state
  settings [--json] List the connected device's settings with their values and accepted input
  get SETTING       Print the current value of a setting
  set SETTING VALUE Change a setting, e.g. `set ambient transparency`, `set eq acoustic`
  cycle SETTING     Switch a setting to its next option, e.g. `cycle ambient`
  models            List supported models
  autostart on|off  Start the tray service at login (XDG autostart)
  help, --help      Show this help
  --version         Show the version

Setting shortcuts: ambient, nc-mode, nc-level, eq, profile. Any setting id from
`settings` works too, spelled in any case (touch-tone, TouchTone).

Environment:
  SOUNDCORE_CONTROL_MAC   Prefer this Bluetooth address when several devices are connected
  RUST_LOG                Log filter, e.g. soundcore_control=debug";

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("soundcore_control=info,warn")),
        )
        .init();
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("soundcore-control: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => gui::run(),
        ["daemon", rest @ ..] => {
            let backend = match rest {
                [] => Backend::Bluetooth,
                ["--demo"] => Backend::Demo(DeviceModel::SoundcoreA3959),
                ["--demo", model] => Backend::Demo(parse_model(model)?),
                _ => bail!("unknown daemon option\n\n{USAGE}"),
            };
            tokio_runtime()?.block_on(daemon::run(daemon::Options {
                backend,
                preferred_mac: preferred_mac()?,
            }))
        }
        ["status", rest @ ..] => {
            let json = match rest {
                [] => false,
                ["--json"] => true,
                _ => bail!("unknown status option\n\n{USAGE}"),
            };
            tokio_runtime()?.block_on(status(json))
        }
        ["settings", rest @ ..] => {
            let json = match rest {
                [] => false,
                ["--json"] => true,
                _ => bail!("unknown settings option\n\n{USAGE}"),
            };
            tokio_runtime()?.block_on(settings(json))
        }
        ["get", id] => tokio_runtime()?.block_on(get(id)),
        ["set", id, value @ ..] if !value.is_empty() => {
            tokio_runtime()?.block_on(set(id, Change::To(&value.join(" "))))
        }
        ["cycle", id] => tokio_runtime()?.block_on(set(id, Change::Next)),
        ["models"] => write_stdout(
            &catalog::MODELS
                .iter()
                .map(|entry| {
                    format!(
                        "{:<7} {}\n",
                        catalog::code(entry.model),
                        entry.names.join(" / ")
                    )
                })
                .collect::<String>(),
        ),
        ["autostart", "on"] => autostart(true),
        ["autostart", "off"] => autostart(false),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["--version" | "-V"] => {
            println!("soundcore-control {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => bail!("unknown command\n\n{USAGE}"),
    }
}

/// Saves the setting (through the tray service when it runs, so it keeps the entry up to date) and
/// writes the entry for this executable right away.
fn autostart(enable: bool) -> Result<()> {
    let path = autostart::path().context("no XDG config directory")?;
    let exe = window::executable().context("could not locate own executable")?;
    if enable && std::env::var_os("APPDIR").is_some_and(|appdir| exe.starts_with(appdir)) {
        bail!("the AppImage file was moved or deleted; run `autostart on` from the AppImage again");
    }
    let saved = tokio_runtime()?.block_on(async {
        let (proxy, state) = daemon().await.ok()?;
        let mut config = state.automation.config;
        config.start_at_login = enable;
        let json = serde_json::to_string(&config).ok()?;
        proxy.set_config(&json).await.ok()
    });
    if saved.is_none()
        && let Some(config_path) = config::path()
    {
        let mut config = config::load(&config_path);
        config.start_at_login = enable;
        config::save(&config_path, &config).context("could not save the setting")?;
    }
    autostart::apply(&path, enable, &exe)
        .with_context(|| format!("could not update {}", path.display()))?;
    if enable {
        println!("Created {}", path.display());
    } else {
        println!("Removed {}", path.display());
    }
    Ok(())
}

fn parse_model(value: &str) -> Result<DeviceModel> {
    let wanted = value.trim_start_matches("Soundcore");
    catalog::MODELS
        .iter()
        .map(|entry| entry.model)
        .find(|model| catalog::code(*model).eq_ignore_ascii_case(wanted))
        .or_else(|| catalog::detect(value).map(|(model, _)| model))
        .with_context(|| format!("unknown model {value}; run `soundcore-control models`"))
}

fn tokio_runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Runtime::new().context("could not start async runtime")
}

fn preferred_mac() -> Result<Option<macaddr::MacAddr6>> {
    match std::env::var("SOUNDCORE_CONTROL_MAC") {
        Ok(value) if !value.trim().is_empty() => value
            .trim()
            .parse()
            .map(Some)
            .with_context(|| format!("SOUNDCORE_CONTROL_MAC is not a valid address: {value}")),
        _ => Ok(None),
    }
}

async fn raw_state() -> Result<(DaemonProxy<'static>, String)> {
    let bus = zbus::Connection::session().await?;
    let proxy = DaemonProxy::new(&bus).await?;
    let raw = proxy
        .state()
        .await
        .context("the tray service is not running (start it with `soundcore-control daemon`)")?;
    Ok((proxy, raw))
}

fn parse_state(raw: &str) -> Result<DaemonState> {
    serde_json::from_str(raw)
        .context("the tray service is a different version; restart it (quit it from the tray)")
}

async fn daemon() -> Result<(DaemonProxy<'static>, DaemonState)> {
    let (proxy, raw) = raw_state().await?;
    Ok((proxy, parse_state(&raw)?))
}

fn device_name(state: &DaemonState) -> &str {
    state
        .device
        .as_ref()
        .map_or("No earbuds", |device| device.display_name.as_str())
}

async fn connected() -> Result<(DaemonProxy<'static>, DaemonState)> {
    let (proxy, state) = daemon().await?;
    if !state.is_connected() {
        bail!("{}: {}", device_name(&state), state.status_text());
    }
    Ok((proxy, state))
}

async fn status(json: bool) -> Result<()> {
    let (_, raw) = raw_state().await?;
    if json {
        return write_stdout(&(raw + "\n"));
    }
    let state = parse_state(&raw)?;
    let mut text = format!("{}: {}\n", device_name(&state), state.status_text());
    if state.is_connected() {
        text += &format!("{}\n", Battery::from_state(&state).summary());
    }
    write_stdout(&text)
}

async fn settings(json: bool) -> Result<()> {
    let (_, state) = connected().await?;
    let rows: Vec<_> = state
        .categories
        .iter()
        .flat_map(|category| {
            category.settings.iter().map(move |(id, setting)| {
                let (mut value, accepts) = control::describe(setting);
                if matches!(id, SettingId::SerialNumber | SettingId::CaseSerialNumber) {
                    value = "hidden (use `get`)".into();
                }
                (category, control::kebab(&id.to_string()), value, accepts)
            })
        })
        .collect();
    let text = if json {
        let rows: Vec<_> = rows
            .iter()
            .map(|(category, id, value, accepts)| {
                serde_json::json!({
                    "category": control::kebab(&category.id.to_string()),
                    "id": id,
                    "value": value,
                    "accepts": accepts,
                })
            })
            .collect();
        serde_json::to_string_pretty(&rows)? + "\n"
    } else {
        let width = rows.iter().map(|(_, id, ..)| id.len()).max().unwrap_or(0);
        let mut text = String::new();
        let mut current = None;
        for (category, id, value, accepts) in &rows {
            if current != Some(category.id) {
                current = Some(category.id);
                text += &format!("{}\n", category.id.translate());
            }
            text += &format!("  {id:<width$}  {value:<20}  {accepts}\n");
        }
        text
    };
    write_stdout(&text)
}

/// Writes all output at once and treats a closed pipe (`| head`) as success.
fn write_stdout(text: &str) -> Result<()> {
    use std::io::Write;
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

async fn get(input: &str) -> Result<()> {
    let (_, state) = connected().await?;
    let (_, setting) = control::resolve(input, &state)?;
    write_stdout(&format!("{}\n", control::describe(setting).0))
}

enum Change<'a> {
    To(&'a str),
    Next,
}

async fn set(input: &str, change: Change<'_>) -> Result<()> {
    let (proxy, state) = connected().await?;
    let (id, setting) = control::resolve(input, &state)?;
    let name = control::kebab(&id.to_string());
    let value = match change {
        Change::To(text) => control::parse_value(setting, text),
        Change::Next => control::next_value(&state, id, setting),
    }
    .with_context(|| format!("cannot set {name}"))?;
    proxy
        .set_settings(&serde_json::to_string(&[(id, value)])?)
        .await
        .with_context(|| format!("the device rejected the new {name}"))?;
    let updated = proxy.state().await.ok();
    let setting = updated
        .as_deref()
        .and_then(|raw| serde_json::from_str::<DaemonState>(raw).ok())
        .and_then(|state| state.setting(id).cloned());
    match setting {
        Some(setting) => write_stdout(&format!("{name}: {}\n", control::describe(&setting).0)),
        None => Ok(()),
    }
}
