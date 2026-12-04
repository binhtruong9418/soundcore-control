//! Starting the tray service at login through an XDG autostart entry.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[must_use]
pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart/soundcore-control-daemon.desktop"))
}

fn entry(executable: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Soundcore Control tray\nExec=\"{}\" daemon\n\
         Icon=soundcore-control\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        executable.display()
    )
}

/// Adds or removes the entry at `path`; an existing entry is rewritten only when it changed.
pub fn apply(path: &Path, enable: bool, executable: &Path) -> io::Result<()> {
    if !enable {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let entry = entry(executable);
    if fs::read_to_string(path).is_ok_and(|existing| existing == entry) {
        return Ok(());
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(path, entry)
}

/// Keeps the entry in line with the setting for the AppImage this process runs from, so a moved or
/// renamed AppImage still starts at login. Other installs manage their own startup.
pub fn sync(enable: bool) {
    let (Some(appimage), Some(path)) = (crate::window::appimage(), path()) else {
        return;
    };
    if !appimage.is_file() {
        return;
    }
    if let Err(error) = apply(&path, enable, &appimage) {
        tracing::warn!(%error, "could not update the login autostart entry");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_updates_and_removes_the_entry() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-autostart-{}", std::process::id()));
        let path = directory.join("autostart/app.desktop");
        let _ = fs::remove_dir_all(&directory);
        apply(&path, true, Path::new("/apps/Old.AppImage")).unwrap();
        apply(&path, true, Path::new("/apps/New.AppImage")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("Exec=\"/apps/New.AppImage\" daemon"),
            "{text}"
        );
        apply(&path, false, Path::new("/apps/New.AppImage")).unwrap();
        assert!(!path.exists());
        apply(&path, false, Path::new("/apps/New.AppImage")).unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }
}
