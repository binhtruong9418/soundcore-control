use std::process::Stdio;

use zbus::fdo::DBusProxy;

pub const BUS_NAME: &str = "io.github.binhtruong9418.SoundcoreControl.Window";
pub const OBJECT_PATH: &str = "/io/github/binhtruong9418/SoundcoreControl/Window";

#[zbus::proxy(
    interface = "io.github.binhtruong9418.SoundcoreControl1.Window",
    default_service = "io.github.binhtruong9418.SoundcoreControl.Window",
    default_path = "/io/github/binhtruong9418/SoundcoreControl/Window"
)]
pub trait Window {
    fn present(&self) -> zbus::Result<()>;
}

/// Raises the running window, or starts a new GUI process.
pub async fn open(bus: &zbus::Connection) {
    if !present(bus).await {
        spawn_self(&[]);
    }
}

pub async fn present(bus: &zbus::Connection) -> bool {
    if !is_running(bus).await {
        return false;
    }
    let result = match WindowProxy::new(bus).await {
        Ok(proxy) => proxy.present().await,
        Err(error) => Err(error),
    };
    if let Err(error) = &result {
        tracing::warn!(%error, "could not raise the open window");
    }
    result.is_ok()
}

pub async fn is_running(bus: &zbus::Connection) -> bool {
    let Ok(dbus) = DBusProxy::new(bus).await else {
        return false;
    };
    match BUS_NAME.try_into() {
        Ok(name) => dbus.name_has_owner(name).await.unwrap_or(false),
        Err(_) => false,
    }
}

pub fn spawn_self(args: &[&str]) {
    let exe = match executable() {
        Ok(exe) => exe,
        Err(error) => {
            tracing::error!(%error, "could not locate own executable");
            return;
        }
    };
    let child = tokio::process::Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .process_group(0)
        .spawn();
    match child {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        Err(error) => tracing::error!(%error, "could not start soundcore-control"),
    }
}

/// After a package upgrade, `current_exe` reads `<path> (deleted)`; the path holds the new version.
pub fn executable() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map_or(exe.clone(), std::path::PathBuf::from))
}
