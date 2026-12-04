use tokio::sync::watch;

use crate::{
    battery::{Battery, earbuds_linked},
    history::{self, Sample},
    state::DaemonState,
};

/// Appends a reading to the battery history whenever a connected device's levels change, and drops
/// readings past the retention period at the start of every connection.
pub async fn run(mut state: watch::Receiver<DaemonState>) {
    let Some(path) = history::path() else {
        return;
    };
    let mut session: Option<(String, u64)> = None;
    let mut last: Option<Sample> = None;
    loop {
        let current = state.borrow_and_update().clone();
        match current.device.as_ref().filter(|_| current.is_connected()) {
            Some(device) => {
                let battery = Battery::from_state(&current).in_use(earbuds_linked(&current));
                let now = history::now();
                let start = match &session {
                    Some((mac, start)) if *mac == device.mac_address => *start,
                    _ => {
                        prune(&path).await;
                        session = Some((device.mac_address.clone(), now));
                        last = None;
                        now
                    }
                };
                let sample = Sample::new(now, &device.mac_address, start, &battery);
                let changed = !last.as_ref().is_some_and(|last| last.same_levels(&sample));
                if !battery.is_empty() && changed {
                    let (path, entry) = (path.clone(), sample.clone());
                    match tokio::task::spawn_blocking(move || history::append(&path, &entry)).await
                    {
                        Ok(Ok(())) => last = Some(sample),
                        Ok(Err(error)) => tracing::warn!(%error, "could not write battery history"),
                        Err(error) => tracing::warn!(%error, "could not write battery history"),
                    }
                }
            }
            None => {
                session = None;
                last = None;
            }
        }
        if state.changed().await.is_err() {
            return;
        }
    }
}

async fn prune(path: &std::path::Path) {
    let path = path.to_owned();
    let result = tokio::task::spawn_blocking(move || {
        history::prune(&path, history::now(), history::RETENTION)
    })
    .await;
    if let Ok(Err(error)) = result {
        tracing::warn!(%error, "could not prune battery history");
    }
}
