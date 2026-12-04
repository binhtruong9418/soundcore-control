use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::{
    client::{Client, Request, Update},
    devices::{self, ModelPicks},
    header,
    hearing::Hearing,
    images::Photos,
    pages::{self, Tab},
    settings::Drafts,
    theme::{self, BAD, MUTED, TEXT},
    update::Updater,
    widgets,
};
use crate::{
    state::{Connection, DaemonState},
    window,
};

const TOAST_DURATION: Duration = Duration::from_secs(5);
/// Longest wait for the tray service to quit before the window closes for a restart.
const RESTART_DELAY: Duration = Duration::from_secs(3);
/// Right-hand strip kept free for the floating scroll bar; every section shares it so widths match.
const SCROLL_GUTTER: i8 = 10;

fn gutter<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            right: SCROLL_GUTTER,
            ..Default::default()
        })
        .show(ui, content)
        .inner
}

pub struct App {
    client: Client,
    state: DaemonState,
    service_running: bool,
    tab: Tab,
    drafts: Drafts,
    picks: ModelPicks,
    history: pages::History,
    hearing: Hearing,
    updater: Updater,
    /// When restarting into an update began; the window closes shortly after.
    restarting: Option<Instant>,
    photos: Photos,
    toast: Option<(String, Instant)>,
}

impl App {
    pub fn new(context: &egui::Context, client: Client) -> Self {
        theme::apply(context);
        Self {
            client,
            state: DaemonState::default(),
            service_running: true,
            tab: Tab::Sound,
            drafts: Drafts::default(),
            picks: ModelPicks::default(),
            history: pages::History::default(),
            hearing: Hearing::default(),
            updater: Updater::default(),
            restarting: None,
            photos: Photos::default(),
            toast: None,
        }
    }

    fn handle_updates(&mut self, context: &egui::Context) {
        let updates: Vec<Update> = self.client.poll().collect();
        for update in updates {
            match update {
                Update::State(state) => {
                    if let Some(error) = &state.last_error
                        && self.state.last_error.as_ref() != Some(error)
                    {
                        self.show_toast(error.clone());
                    }
                    if state.device.as_ref().map(|device| device.model)
                        != self.state.device.as_ref().map(|device| device.model)
                    {
                        self.drafts = Drafts::default();
                        self.tab = Tab::Sound;
                    }
                    self.state = state;
                    self.service_running = true;
                }
                Update::ServiceRunning(running) => {
                    self.service_running = running;
                    if !running {
                        self.state = DaemonState::default();
                    }
                }
                Update::Error(message) => self.show_toast(message),
                Update::Present => {
                    context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    context.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
    }

    fn show_toast(&mut self, message: String) {
        self.toast = Some((message, Instant::now()));
    }

    fn send(&self, request: Option<Request>) {
        if let Some(request) = request {
            self.client.send(request);
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, tabs: &[Tab]) -> Tab {
        let active = if tabs.contains(&self.tab) {
            self.tab
        } else {
            tabs[0]
        };
        let labels: Vec<&str> = tabs.iter().map(|tab| tab.label()).collect();
        let selected = tabs.iter().position(|tab| *tab == active);
        if let Some(index) = widgets::segmented(ui, &labels, selected) {
            self.tab = tabs[index];
        }
        active
    }

    fn empty(&self, ui: &mut egui::Ui) {
        let (title, body) = match self.state.connection {
            Connection::Connecting => ("Connecting…", "Reading settings from the device."),
            Connection::Failed { .. } => (
                "Could not connect",
                "The device is connected to Bluetooth but did not answer. Retrying automatically.",
            ),
            _ => (
                "No Soundcore device connected",
                "Turn on your earbuds or headphones and connect them in Bluetooth settings. \
                 Controls appear here as soon as they are connected.",
            ),
        };
        theme::card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new(title).size(18.0).color(TEXT));
                ui.label(RichText::new(body).color(MUTED));
                ui.add_space(12.0);
            });
        });
    }

    fn toast(&mut self, context: &egui::Context) {
        let Some((message, shown)) = &self.toast else {
            return;
        };
        let remaining = TOAST_DURATION.saturating_sub(shown.elapsed());
        if remaining.is_zero() {
            self.toast = None;
            return;
        }
        context.request_repaint_after(remaining);
        egui::TopBottomPanel::bottom("toast")
            .frame(
                egui::Frame::new()
                    .fill(BAD.linear_multiply(0.25))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(context, |ui| {
                ui.label(RichText::new(message).color(TEXT));
            });
    }

    fn content(&mut self, ui: &mut egui::Ui) {
        let photo = self
            .state
            .device
            .as_ref()
            .and_then(|device| self.photos.get(ui.ctx(), device.model))
            .cloned();
        let tabs = pages::available(&self.state);
        let tab = gutter(ui, |ui| {
            let request = header::show(ui, &self.state, self.service_running, photo.as_ref());
            self.send(request);
            ui.add_space(8.0);
            let request = devices::switcher(ui, &self.state);
            self.send(request);
            (!tabs.is_empty()).then(|| self.tab_bar(ui, &tabs))
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| gutter(ui, |ui| self.page(ui, tab)));
    }

    fn page(&mut self, ui: &mut egui::Ui, tab: Option<Tab>) {
        if tab != Some(Tab::Equalizer) {
            self.hearing.stop();
        }
        let request = devices::unrecognized(ui, &self.state, &mut self.picks);
        self.send(request);
        let Some(tab) = tab else {
            if self
                .state
                .candidates
                .iter()
                .all(|candidate| candidate.model.is_some())
            {
                self.empty(ui);
                ui.add_space(8.0);
                self.update_card(ui);
            }
            return;
        };
        let output = pages::show(
            ui,
            tab,
            &self.state,
            &mut self.drafts,
            &mut self.picks,
            &mut self.history,
            &mut self.hearing,
        );
        if !output.changes.is_empty() {
            self.client.send(Request::Set(output.changes));
        }
        self.send(output.request);
        if tab == Tab::About {
            self.update_card(ui);
        }
    }

    fn update_card(&mut self, ui: &mut egui::Ui) {
        let current = &self.state.automation.config;
        let mut config = current.clone();
        let toggle = (self.service_running && window::appimage().is_some())
            .then_some(&mut config.start_at_login);
        let restart = self.updater.show(ui, toggle);
        if config != *current {
            self.client.send(Request::SetConfig(config));
        }
        if restart && self.restarting.is_none() {
            self.client.send(Request::Quit);
            self.restarting = Some(Instant::now());
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_updates(context);
        if let Some(at) = self.restarting {
            if !self.service_running || at.elapsed() >= RESTART_DELAY {
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                context.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.toast(context);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 16 - SCROLL_GUTTER,
                        top: 16,
                        bottom: 16,
                    }),
            )
            .show(context, |ui| self.content(ui));
    }
}
