use std::{
    os::unix::process::CommandExt,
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
use crate::{
    autostart,
    update::{self, Release},
    window,
};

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

/// The version card: checks GitHub for a newer release and installs its package.
pub struct Updater {
    status: Arc<Mutex<Status>>,
    /// `None` when not installed from the package.
    start_at_login: Option<bool>,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            status: Arc::default(),
            start_at_login: autostart::available().then(autostart::enabled),
        }
    }
}

impl Updater {
    /// Shows the card; returns `true` when the user asked to restart into the new version.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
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
            if let Some(on) = &mut self.start_at_login {
                let changed =
                    settings::row(ui, "Start at login", |ui| ui.add(widgets::toggle(on))).changed();
                if changed && let Err(error) = autostart::set(*on) {
                    *on = !*on;
                    next = Some(Status::Failed(format!(
                        "Could not change start at login: {error}"
                    )));
                }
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
                    if update::can_install() && release.package().is_some() {
                        if ui.add(widgets::primary_button("Update")).clicked() {
                            install = Some(release.clone());
                        }
                        ui.add(widgets::caption("Installing asks for your password."));
                    } else {
                        ui.add(widgets::caption(
                            "Download the .deb from the release page and install it.",
                        ));
                    }
                }
                Status::Downloading { release, done } => {
                    let total = release.package().map_or(1, |asset| asset.size.max(1));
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
            if let Some(release) = install {
                *status = Status::Downloading {
                    release: release.clone(),
                    done: 0,
                };
                self.install(ui.ctx(), release);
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

    fn install(&self, context: &egui::Context, release: Release) {
        let (status, context) = (Arc::clone(&self.status), context.clone());
        thread::spawn(move || {
            let result = release.package().map_or_else(
                || {
                    Err(anyhow::anyhow!(
                        "this release has no package for this computer"
                    ))
                },
                |asset| {
                    update::install(asset, |done| {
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

/// Starts the updated program as soon as this window has closed (at most 10 s from now), so the new
/// window can take over the single-instance name.
fn relaunch() -> std::io::Result<()> {
    let program = window::executable()?;
    Command::new("sh")
        .arg("-c")
        .arg(
            "i=0; while kill -0 \"$1\" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; \
             exec \"$0\"",
        )
        .arg(program)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}
