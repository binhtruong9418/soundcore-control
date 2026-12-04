//! Desktop integration for the AppImage: a launcher and the logo in `~/.local/share`, so the app is
//! listed with its icon and the window gets it too (Wayland looks the icon up by app id).

use std::{fs, io, path::Path};

const ICON: &str = include_str!("../packaging/soundcore-control.svg");
const LAUNCHER: &str = include_str!("../packaging/soundcore-control.desktop");
/// Marks launchers written here, so one installed by `install.sh` is left alone.
const MARKER: &str = "X-SoundcoreControl-AppImage=true";

/// Writes the launcher and icon for the running AppImage when they are missing or out of date.
pub fn integrate() {
    let (Some(appimage), Some(data)) = (crate::window::appimage(), dirs::data_local_dir()) else {
        return;
    };
    let icon = data.join("icons/hicolor/scalable/apps/soundcore-control.svg");
    // The full path, as an icon cache built earlier by another app would hide a new themed icon.
    let launcher = format!(
        "{}{MARKER}\n",
        LAUNCHER
            .replace("@EXEC@", &format!("\"{}\"", appimage.display()))
            .replace(
                "Icon=soundcore-control",
                &format!("Icon={}", icon.display())
            )
    );
    let launcher_path = data.join("applications/soundcore-control.desktop");
    let ours =
        fs::read_to_string(&launcher_path).map_or(true, |existing| existing.contains(MARKER));
    let result = write_if_changed(&icon, ICON).and_then(|()| {
        if ours {
            write_if_changed(&launcher_path, &launcher)
        } else {
            Ok(())
        }
    });
    if let Err(error) = result {
        tracing::warn!(%error, "could not add the app launcher");
    }
}

fn write_if_changed(path: &Path, content: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|existing| existing == content) {
        return Ok(());
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(path, content)
}
