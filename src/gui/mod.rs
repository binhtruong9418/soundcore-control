mod app;
mod client;
mod devices;
mod header;
pub(crate) mod hearing;
mod images;
mod pages;
mod settings;
mod theme;
mod update;
mod widgets;

use anyhow::{Context, Result, anyhow};
use eframe::egui;

use crate::window;

pub fn run() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let Some(session) = runtime
        .block_on(client::connect())
        .context("could not connect to the session bus")?
    else {
        runtime.block_on(async {
            if let Ok(bus) = zbus::Connection::session().await {
                window::present(&bus).await;
            }
        });
        return Ok(());
    };
    runtime.block_on(client::ensure_daemon(&session.bus));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Soundcore Control")
            .with_app_id("soundcore-control")
            .with_inner_size([460.0, 780.0])
            .with_min_inner_size([380.0, 520.0]),
        ..Default::default()
    };
    let handle = runtime.handle().clone();
    eframe::run_native(
        "Soundcore Control",
        options,
        Box::new(move |creation| {
            let _guard = handle.enter();
            let client = handle.block_on(client::start(session, creation.egui_ctx.clone()))?;
            Ok(Box::new(app::App::new(&creation.egui_ctx, client)))
        }),
    )
    .map_err(|error| anyhow!("{error}"))
}
