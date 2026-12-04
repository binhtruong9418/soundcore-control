use notify_rust::{Notification, Timeout};
use tokio::sync::watch;

use crate::{battery::Battery, state::DaemonState};

pub async fn run(mut state: watch::Receiver<DaemonState>) {
    let mut was_connected = state.borrow().is_connected();
    while state.changed().await.is_ok() {
        let current = state.borrow_and_update().clone();
        let connected = current.is_connected();
        if connected && !was_connected {
            let name = current
                .device
                .as_ref()
                .map_or("Earbuds", |device| device.display_name.as_str())
                .to_owned();
            let body = Battery::from_state(&current).summary();
            tokio::task::spawn_blocking(move || show(&format!("{name} connected"), &body));
        }
        was_connected = connected;
    }
}

fn show(summary: &str, body: &str) {
    if let Err(error) = Notification::new()
        .appname("Soundcore Control")
        .summary(summary)
        .body(body)
        .icon("soundcore-control")
        .timeout(Timeout::Milliseconds(6000))
        .show()
    {
        tracing::warn!(%error, "could not show desktop notification");
    }
}
