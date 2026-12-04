use std::{
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use eframe::egui::{self, RichText};

use super::{
    settings,
    theme::{self, ACCENT, WARN},
    widgets,
};
use crate::update::{self, Release};

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading {
        release: Release,
        done: u64,
    },
    Installed(String),
    Failed(String),
}

/// The version card: checks GitHub for a newer release and installs it over the AppImage.
#[derive(Default)]
pub struct Updater {
    status: Arc<Mutex<Status>>,
}

impl Updater {
    /// Shows the card, with the login toggle when given; returns `true` when the user asked to
    /// restart into the new version.
    pub fn show(&self, ui: &mut egui::Ui, start_at_login: Option<&mut bool>) -> bool {
        let mut restart = false;
        let mut install = None;
        let mut next = None;
        theme::card(ui, |ui| {
            ui.label(widgets::title("Soundcore Control"));
            ui.add_space(4.0);
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            let busy = matches!(
                *status,
                Status::Checking | Status::Downloading { .. } | Status::Installed(_)
            );
            settings::row(ui, &format!("Version {}", update::CURRENT), |ui| {
                if ui
                    .add_enabled(!busy, widgets::button("Check for updates"))
                    .clicked()
                {
                    *status = Status::Checking;
                    self.check(ui.ctx());
                }
            });
            if let Some(on) = start_at_login {
                settings::row(ui, "Run in background at login", |ui| {
                    ui.add(widgets::toggle(on))
                });
                ui.add(widgets::caption(
                    "Keeps the battery in the top bar and call switching working after you log in.",
                ));
                ui.add_space(4.0);
            }
            match &*status {
                Status::Idle => {}
                Status::Checking => {
                    ui.add(widgets::caption("Checking…"));
                }
                Status::UpToDate => {
                    ui.add(widgets::caption("You have the latest version."));
                }
                Status::Available(release) => {
                    ui.add(widgets::label(format!(
                        "Version {} is available.",
                        release.version()
                    )));
                    ui.hyperlink_to("What's new", &release.html_url);
                    ui.add_space(6.0);
                    match (update::running_appimage(), release.appimage()) {
                        (Some(target), Some(_)) => {
                            if ui.add(widgets::primary_button("Update")).clicked() {
                                install = Some((release.clone(), target));
                            }
                        }
                        _ => {
                            ui.add(widgets::caption(
                                "Download it from the release page and replace this copy.",
                            ));
                        }
                    }
                }
                Status::Downloading { release, done } => {
                    let total = release.appimage().map_or(1, |asset| asset.size.max(1));
                    ui.add(widgets::caption(format!(
                        "Downloading version {}…",
                        release.version()
                    )));
                    #[expect(clippy::cast_precision_loss, reason = "a progress fraction")]
                    ui.add(egui::ProgressBar::new(*done as f32 / total as f32).fill(ACCENT));
                }
                Status::Installed(version) => {
                    ui.add(widgets::label(format!(
                        "Updated to version {version}. Restart to use it."
                    )));
                    ui.add_space(6.0);
                    if ui.add(widgets::primary_button("Restart")).clicked() {
                        match relaunch() {
                            Ok(()) => restart = true,
                            Err(error) => {
                                next = Some(Status::Failed(format!(
                                    "Could not restart: {error}. Close and open the app again."
                                )));
                            }
                        }
                    }
                }
                Status::Failed(message) => {
                    ui.label(RichText::new(message).small().color(WARN));
                }
            }
            if let Some(next) = next {
                *status = next;
            }
            if let Some((release, target)) = install {
                *status = Status::Downloading {
                    release: release.clone(),
                    done: 0,
                };
                self.install(ui.ctx(), release, target);
            }
        });
        restart
    }

    fn check(&self, context: &egui::Context) {
        let (status, context) = (Arc::clone(&self.status), context.clone());
        thread::spawn(move || {
            let next = match update::latest() {
                Ok(release) if release.is_newer() => Status::Available(release),
                Ok(_) => Status::UpToDate,
                Err(error) => Status::Failed(format!("Could not check for updates: {error:#}")),
            };
            *status.lock().unwrap_or_else(PoisonError::into_inner) = next;
            context.request_repaint();
        });
    }

    fn install(&self, context: &egui::Context, release: Release, target: PathBuf) {
        let (status, context) = (Arc::clone(&self.status), context.clone());
        thread::spawn(move || {
            let result = release.appimage().map_or_else(
                || {
                    Err(anyhow::anyhow!(
                        "this release has no AppImage for this computer"
                    ))
                },
                |asset| {
                    update::install(asset, &target, |done| {
                        if let Status::Downloading { done: shown, .. } =
                            &mut *status.lock().unwrap_or_else(PoisonError::into_inner)
                        {
                            *shown = done;
                        }
                        context.request_repaint();
                    })
                },
            );
            *status.lock().unwrap_or_else(PoisonError::into_inner) = match result {
                Ok(()) => Status::Installed(release.version().to_owned()),
                Err(error) => Status::Failed(format!("Update failed: {error:#}")),
            };
            context.request_repaint();
        });
    }
}

/// Starts the updated AppImage as soon as this window has closed (at most 10 s from now), so the new
/// window can take over the single-instance name.
fn relaunch() -> std::io::Result<()> {
    let appimage = update::running_appimage()
        .ok_or_else(|| std::io::Error::other("the AppImage file is gone"))?;
    Command::new("sh")
        .arg("-c")
        .arg(
            "i=0; while kill -0 \"$1\" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; \
             exec \"$0\"",
        )
        .arg(appimage)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}
