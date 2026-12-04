//! Finds a newer release on GitHub and replaces the running AppImage with it.

use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str =
    "https://api.github.com/repos/binhtruong9418/soundcore-control/releases/latest";

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
    /// `sha256:<hex>`, computed by GitHub on upload.
    #[serde(default)]
    pub digest: Option<String>,
}

impl Release {
    #[must_use]
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    #[must_use]
    pub fn is_newer(&self) -> bool {
        newer(self.version(), CURRENT)
    }

    /// The AppImage built for this machine.
    #[must_use]
    pub fn appimage(&self) -> Option<&Asset> {
        let suffix = format!("-{}.AppImage", std::env::consts::ARCH);
        self.assets
            .iter()
            .find(|asset| asset.name.ends_with(&suffix))
    }
}

fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split(['-', '+']).next()?.split('.');
    let mut next = || parts.next()?.parse().ok();
    Some((next()?, next()?, next()?))
}

fn newer(candidate: &str, current: &str) -> bool {
    matches!((parse(candidate), parse(current)), (Some(a), Some(b)) if a > b)
}

/// No overall limit, so slow connections can finish a download; a stalled one still fails.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("soundcore-control/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

fn describe(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(403 | 429) => {
            anyhow::anyhow!("GitHub is limiting requests; try again in an hour")
        }
        ureq::Error::StatusCode(404) => anyhow::anyhow!("no release is published yet"),
        error => anyhow::Error::new(error).context("could not reach GitHub"),
    }
}

/// The latest published release.
pub fn latest() -> Result<Release> {
    let mut response = agent()
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(describe)?;
    let body = response
        .body_mut()
        .read_to_string()
        .context("could not read GitHub's answer")?;
    serde_json::from_str(&body).context("unexpected answer from GitHub")
}

/// The AppImage file this process runs from, when it can be replaced.
#[must_use]
pub fn running_appimage() -> Option<PathBuf> {
    crate::window::appimage().filter(|path| path.is_file())
}

/// Downloads `asset` and puts it in place of `target`, reporting downloaded bytes to `progress`.
/// The running program keeps working: it uses the old file until it restarts.
pub fn install(asset: &Asset, target: &Path, progress: impl FnMut(u64)) -> Result<()> {
    let expected = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("the release does not publish a checksum")?;
    let mut response = agent()
        .get(&asset.browser_download_url)
        .call()
        .map_err(describe)?;
    replace(
        response.body_mut().as_reader(),
        target,
        asset.size,
        expected,
        progress,
    )
}

/// Writes `source` next to `target` and renames it over `target` once its size and SHA-256 match,
/// so `target` is never left half written.
fn replace(
    source: impl Read,
    target: &Path,
    size: u64,
    sha256: &str,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let directory = target.parent().context("the AppImage has no folder")?;
    let name = target.file_name().context("the AppImage has no name")?;
    let partial = directory.join(format!(".{}.part", name.to_string_lossy()));
    let _ = fs::remove_file(&partial);
    let mut source = source.take(size + 1);
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&partial)
            .with_context(|| format!("could not write to {}", directory.display()))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let mut written = 0;
        loop {
            let read = source
                .read(&mut buffer)
                .context("the download was interrupted")?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            written += read as u64;
            progress(written);
        }
        file.sync_all()?;
        let actual: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if written != size || !actual.eq_ignore_ascii_case(sha256) {
            bail!("the download does not match the published checksum");
        }
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o755))?;
        fs::rename(&partial, target)
            .with_context(|| format!("could not replace {}", target.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "0.2.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
        assert!(!newer("latest", "0.2.0"));
        assert!(newer("0.3.0-rc1", "0.2.0"));
    }

    #[test]
    fn reads_a_github_release() {
        let release: Release = serde_json::from_str(
            r#"{"tag_name":"v9.0.0","html_url":"https://example.invalid/r","assets":[
                {"name":"notes.txt","size":1,"browser_download_url":"u1","digest":null},
                {"name":"Soundcore-Control-v9.0.0-x86_64.AppImage","size":2,
                 "browser_download_url":"u2","digest":"sha256:ab"}],"body":"ignored"}"#,
        )
        .unwrap();
        assert_eq!(release.version(), "9.0.0");
        assert!(release.is_newer());
        if std::env::consts::ARCH == "x86_64" {
            assert_eq!(release.appimage().unwrap().browser_download_url, "u2");
        }
    }

    #[test]
    #[ignore = "downloads the latest release from GitHub"]
    fn installs_the_latest_release() {
        let release = latest().unwrap();
        let asset = release.appimage().unwrap();
        let directory =
            std::env::temp_dir().join(format!("soundcore-latest-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("Soundcore-Control-x86_64.AppImage");
        fs::write(&target, "old").unwrap();
        install(asset, &target, |_| {}).unwrap();
        assert_eq!(fs::metadata(&target).unwrap().len(), asset.size);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn replaces_only_a_verified_download() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("App.AppImage");
        fs::write(&target, "old").unwrap();
        let sha256 = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

        let error = replace(&b"hellx"[..], &target, 5, sha256, |_| {}).unwrap_err();
        assert!(error.to_string().contains("checksum"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert!(!directory.join(".App.AppImage.part").exists());

        let mut seen = 0;
        replace(&b"hello"[..], &target, 5, sha256, |bytes| seen = bytes).unwrap();
        assert_eq!(seen, 5);
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        fs::remove_dir_all(&directory).unwrap();
    }
}
