//! Finds a newer release on GitHub and installs its Debian package.

use std::{
    fs::{self, DirBuilder},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    process::Command,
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

    /// The Debian package built for this machine.
    #[must_use]
    pub fn package(&self) -> Option<&Asset> {
        let suffix = format!("_{}.deb", deb_architecture());
        self.assets
            .iter()
            .find(|asset| asset.name.ends_with(&suffix))
    }
}

fn deb_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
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

const INSTALLED: &str = "/usr/bin/soundcore-control";

#[must_use]
pub fn can_install() -> bool {
    crate::window::executable().is_ok_and(|exe| exe == Path::new(INSTALLED))
        && Path::new("/usr/bin/pkexec").is_file()
}

/// Downloads the package into a private folder, checks its SHA-256 and installs it with `pkexec apt-get`.
pub fn install(asset: &Asset, progress: impl FnMut(u64)) -> Result<()> {
    let expected = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .context("the release does not publish a checksum")?;
    if !asset
        .name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-+~".contains(c))
    {
        bail!("unexpected package name {}", asset.name);
    }
    let directory =
        std::env::temp_dir().join(format!("soundcore-control-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .context("could not create a download folder")?;
    let package = directory.join(&asset.name);
    let result = (|| {
        let mut response = agent()
            .get(&asset.browser_download_url)
            .call()
            .map_err(describe)?;
        download(
            response.body_mut().as_reader(),
            &package,
            asset.size,
            expected,
            progress,
        )?;
        let status = Command::new("pkexec")
            .args(["apt-get", "install", "--yes"])
            .arg(&package)
            .status()
            .context("could not start pkexec")?;
        match status.code() {
            Some(0) => Ok(()),
            Some(126 | 127) => bail!("the installation was cancelled"),
            _ => bail!("apt could not install the package"),
        }
    })();
    let _ = fs::remove_dir_all(&directory);
    result
}

fn download(
    source: impl Read,
    path: &Path,
    size: u64,
    sha256: &str,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut source = source.take(size + 1);
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(path)
            .with_context(|| format!("could not write {}", path.display()))?;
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
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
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
                {"name":"soundcore-control_9.0.0-1_amd64.deb","size":2,
                 "browser_download_url":"u2","digest":"sha256:ab"}],"body":"ignored"}"#,
        )
        .unwrap();
        assert_eq!(release.version(), "9.0.0");
        assert!(release.is_newer());
        if std::env::consts::ARCH == "x86_64" {
            assert_eq!(release.package().unwrap().browser_download_url, "u2");
        }
    }

    #[test]
    fn keeps_only_a_verified_download() {
        let directory =
            std::env::temp_dir().join(format!("soundcore-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("app.deb");
        let sha256 = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

        let error = download(&b"hellx"[..], &path, 5, sha256, |_| {}).unwrap_err();
        assert!(error.to_string().contains("checksum"));
        assert!(!path.exists());
        assert!(download(&b"hello!"[..], &path, 5, sha256, |_| {}).is_err());

        let mut seen = 0;
        download(&b"hello"[..], &path, 5, sha256, |bytes| seen = bytes).unwrap();
        assert_eq!(seen, 5);
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
        fs::remove_dir_all(&directory).unwrap();
    }
}
