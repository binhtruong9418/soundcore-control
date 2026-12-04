mod battery_log;
mod bluez;
mod manager;
mod meeting;
mod notify;
mod service;
mod tray;

use anyhow::{Context, Result};
use openscq30_lib::OpenSCQ30Session;
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::{mpsc, watch},
};

pub use manager::Backend;
use manager::Manager;
use service::DaemonInterface;

use crate::{
    config,
    ipc::{BUS_NAME, OBJECT_PATH},
    state::DaemonState,
    window,
};

pub enum Event {
    OpenWindow,
    Quit,
}

pub struct Options {
    pub backend: Backend,
    pub preferred_mac: Option<macaddr::MacAddr6>,
}

pub async fn run(options: Options) -> Result<()> {
    let (state_tx, state_rx) = watch::channel(DaemonState::default());
    let (command_tx, command_rx) = mpsc::unbounded_channel();
    let initial = config::path()
        .map(|path| config::load(&path))
        .unwrap_or_default();
    state_tx.send_modify(|state| state.automation.config = initial.clone());
    let (config_tx, config_rx) = watch::channel(initial);
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let interface = DaemonInterface {
        state: state_rx.clone(),
        commands: command_tx.clone(),
        events: event_tx.clone(),
        config: config_tx,
    };
    let bus = match zbus::connection::Builder::session()?
        .name(BUS_NAME)?
        .serve_at(OBJECT_PATH, interface)?
        .build()
        .await
    {
        Ok(bus) => bus,
        Err(zbus::Error::NameTaken) => {
            tracing::info!("another soundcore-control daemon is already running");
            return Ok(());
        }
        Err(error) => return Err(error).context("could not connect to the session bus"),
    };
    let session = OpenSCQ30Session::new(database_path()?)
        .await
        .context("could not open the device database")?;

    tokio::spawn(emit_state_changes(bus.clone(), state_rx.clone()));
    if matches!(options.backend, Backend::Bluetooth) {
        tokio::spawn(battery_log::run(state_rx.clone()));
    }
    tokio::spawn(notify::run(state_rx.clone()));
    tokio::spawn(keep_autostart(config_rx.clone()));
    tokio::spawn(meeting::run(
        state_tx.clone(),
        config_rx,
        command_tx.clone(),
    ));
    tokio::spawn(tray::run(state_rx, command_tx, event_tx));
    let manager = tokio::spawn(
        Manager::new(
            session,
            options.backend,
            options.preferred_mac,
            state_tx,
            command_rx,
        )
        .run(),
    );

    let mut terminate =
        signal(SignalKind::terminate()).context("could not listen for termination")?;
    loop {
        tokio::select! {
            event = event_rx.recv() => match event {
                Some(Event::OpenWindow) => window::open(&bus).await,
                Some(Event::Quit) | None => break,
            },
            _ = tokio::signal::ctrl_c() => break,
            _ = terminate.recv() => break,
        }
    }
    manager.abort();
    Ok(())
}

async fn keep_autostart(mut config: watch::Receiver<config::Config>) {
    loop {
        let enable = config.borrow_and_update().start_at_login;
        let _ = tokio::task::spawn_blocking(move || crate::autostart::sync(enable)).await;
        if config.changed().await.is_err() {
            return;
        }
    }
}

async fn emit_state_changes(bus: zbus::Connection, mut state: watch::Receiver<DaemonState>) {
    while state.changed().await.is_ok() {
        let json = serde_json::to_string(&*state.borrow_and_update()).unwrap_or_default();
        let emitter = match zbus::object_server::SignalEmitter::new(&bus, OBJECT_PATH) {
            Ok(emitter) => emitter,
            Err(error) => {
                tracing::warn!(%error, "could not create signal emitter");
                continue;
            }
        };
        if let Err(error) = DaemonInterface::state_changed(&emitter, &json).await {
            tracing::warn!(%error, "could not emit state change");
        }
    }
}

fn database_path() -> Result<std::path::PathBuf> {
    let directory = dirs::data_local_dir()
        .context("no XDG data directory")?
        .join("soundcore-control");
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("could not create {}", directory.display()))?;
    Ok(directory.join("openscq30.sqlite"))
}
