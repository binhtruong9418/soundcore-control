use std::{
    sync::{Arc, OnceLock, mpsc as std_mpsc},
    time::Duration,
};

use eframe::egui;
use futures_util::StreamExt;
use openscq30_lib::DeviceModel;
use tokio::sync::mpsc;

use crate::{
    config::Config,
    ipc::{BUS_NAME, DaemonProxy, SettingChanges},
    state::DaemonState,
    window,
};

pub enum Request {
    Set(SettingChanges),
    SetConfig(Config),
    SetTranslating(bool),
    Reconnect,
    Disconnect,
    SelectDevice(String),
    SetModel(String, DeviceModel),
    StartService,
    /// Stops the tray service.
    Quit,
}

pub enum Update {
    State(Box<DaemonState>),
    ServiceRunning(bool),
    Error(String),
    Present,
}

pub struct Client {
    requests: mpsc::UnboundedSender<Request>,
    updates: std_mpsc::Receiver<Update>,
}

impl Client {
    pub fn send(&self, request: Request) {
        let _ = self.requests.send(request);
    }

    pub fn poll(&self) -> impl Iterator<Item = Update> + '_ {
        self.updates.try_iter()
    }
}

#[derive(Clone)]
struct Sink {
    updates: std_mpsc::Sender<Update>,
    context: Arc<OnceLock<egui::Context>>,
}

impl Sink {
    fn send(&self, update: Update) {
        let _ = self.updates.send(update);
        if let Some(context) = self.context.get() {
            context.request_repaint();
        }
    }
}

pub struct Session {
    pub bus: zbus::Connection,
    sink: Sink,
    updates: std_mpsc::Receiver<Update>,
}

/// Connects as the window instance; `None` when another window already runs.
pub async fn connect() -> zbus::Result<Option<Session>> {
    let (updates_tx, updates) = std_mpsc::channel();
    let sink = Sink {
        updates: updates_tx,
        context: Arc::default(),
    };
    let built = zbus::connection::Builder::session()?
        .name(window::BUS_NAME)?
        .serve_at(window::OBJECT_PATH, WindowInterface(sink.clone()))?
        .build()
        .await;
    match built {
        Ok(bus) => Ok(Some(Session { bus, sink, updates })),
        Err(zbus::Error::NameTaken) => Ok(None),
        Err(error) => Err(error),
    }
}

struct WindowInterface(Sink);

#[zbus::interface(name = "io.github.binhtruong9418.SoundcoreControl1.Window")]
impl WindowInterface {
    fn present(&self) {
        self.0.send(Update::Present);
    }
}

pub async fn start(session: Session, context: egui::Context) -> zbus::Result<Client> {
    let _ = session.sink.context.set(context);
    let (request_tx, request_rx) = mpsc::unbounded_channel();
    let proxy = DaemonProxy::new(&session.bus).await?;
    tokio::spawn(forward_requests(
        proxy.clone(),
        request_rx,
        session.sink.clone(),
    ));
    tokio::spawn(follow_daemon(proxy, session.sink));
    Ok(Client {
        requests: request_tx,
        updates: session.updates,
    })
}

pub async fn ensure_daemon(bus: &zbus::Connection) {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(bus).await else {
        return;
    };
    let Ok(name) = BUS_NAME.try_into() else {
        return;
    };
    if dbus.name_has_owner(name).await.unwrap_or(false) {
        return;
    }
    window::spawn_self(&["daemon"]);
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if dbus
            .name_has_owner(BUS_NAME.try_into().expect("valid bus name"))
            .await
            .unwrap_or(false)
        {
            return;
        }
    }
}

async fn forward_requests(
    proxy: DaemonProxy<'static>,
    mut requests: mpsc::UnboundedReceiver<Request>,
    sink: Sink,
) {
    while let Some(request) = requests.recv().await {
        let result = match request {
            Request::Set(changes) => match serde_json::to_string(&changes) {
                Ok(json) => proxy.set_settings(&json).await,
                Err(error) => {
                    sink.send(Update::Error(error.to_string()));
                    continue;
                }
            },
            Request::SetConfig(config) => match serde_json::to_string(&config) {
                Ok(json) => proxy.set_config(&json).await,
                Err(error) => {
                    sink.send(Update::Error(error.to_string()));
                    continue;
                }
            },
            Request::SetTranslating(on) => proxy.set_translating(on).await,
            Request::Reconnect => proxy.reconnect().await,
            Request::Disconnect => proxy.disconnect().await,
            Request::SelectDevice(mac) => proxy.select_device(&mac).await,
            Request::SetModel(mac, model) => proxy.set_model(&mac, model.as_ref()).await,
            Request::StartService => {
                window::spawn_self(&["daemon"]);
                Ok(())
            }
            Request::Quit => proxy.quit().await,
        };
        if let Err(error) = result {
            sink.send(Update::Error(describe(&error)));
        }
    }
}

async fn follow_daemon(proxy: DaemonProxy<'static>, sink: Sink) {
    let (Ok(mut states), Ok(mut owners)) = (
        proxy.receive_state_changed().await,
        proxy.inner().receive_owner_changed().await,
    ) else {
        sink.send(Update::Error(
            "Could not watch the background service".into(),
        ));
        return;
    };
    refresh(&proxy, &sink).await;
    loop {
        tokio::select! {
            Some(signal) = states.next() => {
                if let Ok(args) = signal.args()
                    && let Ok(state) = serde_json::from_str(args.state())
                {
                    sink.send(Update::State(Box::new(state)));
                }
            }
            Some(owner) = owners.next() => {
                if owner.is_some() {
                    refresh(&proxy, &sink).await;
                } else {
                    sink.send(Update::ServiceRunning(false));
                }
            }
            else => return,
        }
    }
}

async fn refresh(proxy: &DaemonProxy<'static>, sink: &Sink) {
    match proxy.state().await {
        Ok(json) => {
            sink.send(Update::ServiceRunning(true));
            if let Ok(state) = serde_json::from_str(&json) {
                sink.send(Update::State(Box::new(state)));
            }
        }
        Err(_) => sink.send(Update::ServiceRunning(false)),
    }
}

fn describe(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        zbus::Error::FDO(error) => match error.as_ref() {
            zbus::fdo::Error::Failed(message) | zbus::fdo::Error::InvalidArgs(message) => {
                message.clone()
            }
            other => other.to_string(),
        },
        other => other.to_string(),
    }
}
