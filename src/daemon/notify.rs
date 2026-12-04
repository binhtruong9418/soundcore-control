use std::{collections::HashMap, time::Duration};

use notify_rust::{Notification, Timeout};
use tokio::sync::watch;

use crate::{
    battery::{Battery, LowBatteryAlerts, earbuds_linked},
    state::{DaemonState, DeviceInfo},
};

/// Battery level and earbud link status arrive in separate updates; a low reading must still hold
/// after this long, so a bud just put in the case does not trigger a warning.
const SETTLE: Duration = Duration::from_secs(3);

pub async fn run(mut state: watch::Receiver<DaemonState>) {
    let mut was_connected = state.borrow().is_connected();
    let mut alerts: HashMap<String, LowBatteryAlerts> = HashMap::new();
    while state.changed().await.is_ok() {
        let current = state.borrow_and_update().clone();
        let Some(device) = connected(&current) else {
            was_connected = false;
            continue;
        };
        if !was_connected {
            let title = format!("{} connected", device.display_name);
            let body = Battery::from_state(&current).summary();
            tokio::task::spawn_blocking(move || show(&title, &body));
            was_connected = true;
        }
        let entry = alerts.entry(device.mac_address.clone()).or_default();
        let Some(due) = entry.due(&in_use(&current)) else {
            continue;
        };
        tokio::time::sleep(SETTLE).await;
        let latest = state.borrow().clone();
        if connected(&latest).is_some_and(|now| now.mac_address == device.mac_address)
            && entry.due(&in_use(&latest)) == Some(due)
        {
            entry.warned(due);
            let title = format!("{} battery low", device.display_name);
            let body = in_use(&latest).summary();
            tokio::task::spawn_blocking(move || show(&title, &body));
        }
    }
}

fn connected(state: &DaemonState) -> Option<&DeviceInfo> {
    state.device.as_ref().filter(|_| state.is_connected())
}

fn in_use(state: &DaemonState) -> Battery {
    Battery::from_state(state).in_use(earbuds_linked(state))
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
