use std::{
    fs, io,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::PathBuf,
};

pub const LANGUAGES: &[(&str, &str)] = &[
    ("vi", "Vietnamese"),
    ("en", "English"),
    ("zh-Hans", "Chinese (Simplified)"),
    ("zh-Hant", "Chinese (Traditional)"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("th", "Thai"),
    ("id", "Indonesian"),
    ("fr", "French"),
    ("de", "German"),
    ("es", "Spanish"),
    ("ru", "Russian"),
];

#[must_use]
pub fn language_name(code: &str) -> &str {
    LANGUAGES
        .iter()
        .find(|(candidate, _)| *candidate == code)
        .map_or(code, |(_, name)| name)
}

fn key_path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("soundcore-control")
            .join("gemini-api-key"),
    )
}

#[must_use]
pub fn load_key() -> Option<String> {
    let key = fs::read_to_string(key_path()?).ok()?;
    let key = key.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

/// An empty key removes it.
pub fn save_key(key: &str) -> io::Result<()> {
    let path = key_path().ok_or_else(|| io::Error::other("no XDG config directory"))?;
    let key = key.trim();
    if key.is_empty() {
        return match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(key.as_bytes())
}
