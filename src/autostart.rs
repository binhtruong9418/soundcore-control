//! Start at login: the package installs `/etc/xdg/autostart`; a user entry with `Hidden=true` turns it off.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

const NAME: &str = "soundcore-control-daemon.desktop";
const SYSTEM: &str = "/etc/xdg/autostart/soundcore-control-daemon.desktop";
const HIDDEN: &str =
    "[Desktop Entry]\nType=Application\nName=Soundcore Control tray\nHidden=true\n";

fn user_entry() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart").join(NAME))
}

#[must_use]
pub fn available() -> bool {
    Path::new(SYSTEM).is_file()
}

#[must_use]
pub fn enabled() -> bool {
    available() && user_entry().is_none_or(|path| !hidden(&path))
}

pub fn set(enable: bool) -> io::Result<()> {
    let path = user_entry().ok_or_else(|| io::Error::other("no XDG config directory"))?;
    set_at(&path, enable)
}

fn hidden(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.lines().any(|line| line.trim() == "Hidden=true"))
}

fn set_at(path: &Path, enable: bool) -> io::Result<()> {
    if enable {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(path, HIDDEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_and_restores_the_system_entry() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-autostart-{}", std::process::id()));
        let path = directory.join("autostart").join(NAME);
        let _ = fs::remove_dir_all(&directory);
        set_at(&path, false).unwrap();
        assert!(hidden(&path));
        set_at(&path, true).unwrap();
        assert!(!path.exists());
        set_at(&path, true).unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }
}
