use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use openscq30_lib::DeviceModel;
use soundcore_control::{
    battery::Battery,
    catalog,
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
  models            List supported models
  autostart on|off  Start the tray service at login (XDG autostart)
  help, --help      Show this help
  --version         Show the version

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
        ["models"] => {
            for entry in catalog::MODELS {
                println!(
                    "{:<7} {}",
                    catalog::code(entry.model),
                    entry.names.join(" / ")
                );
            }
            Ok(())
        }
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

fn autostart(enable: bool) -> Result<()> {
    let path = dirs::config_dir()
        .context("no XDG config directory")?
        .join("autostart/soundcore-control-daemon.desktop");
    if !enable {
        match std::fs::remove_file(&path) {
            Ok(()) => println!("Removed {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("could not remove {}", path.display()));
            }
        }
        return Ok(());
    }
    let exe = window::executable().context("could not locate own executable")?;
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Soundcore Control tray\nExec=\"{}\" daemon\n\
         Icon=soundcore-control\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::create_dir_all(path.parent().expect("autostart path has a parent"))?;
    std::fs::write(&path, entry).with_context(|| format!("could not write {}", path.display()))?;
    println!("Created {}", path.display());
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

async fn status(json: bool) -> Result<()> {
    let bus = zbus::Connection::session().await?;
    let proxy = DaemonProxy::new(&bus).await?;
    let raw = proxy
        .state()
        .await
        .context("the tray service is not running (start it with `soundcore-control daemon`)")?;
    if json {
        println!("{raw}");
        return Ok(());
    }
    let state: DaemonState = serde_json::from_str(&raw)?;
    let name = state
        .device
        .as_ref()
        .map_or("No earbuds", |device| device.display_name.as_str());
    println!("{name}: {}", state.status_text());
    if state.is_connected() {
        println!("{}", Battery::from_state(&state).summary());
    }
    Ok(())
}
