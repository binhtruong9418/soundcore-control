use eframe::egui::{self, RichText};

use crate::{
    gui::{client::Request, settings, theme::WARN, widgets},
    state::DaemonState,
    translation::{self, LANGUAGES},
};

const VOLUMES: [u8; 4] = [0, 10, 20, 40];
const KEY_PAGE: &str = "https://aistudio.google.com/apikey";

#[derive(Clone, Default)]
struct Form {
    key: String,
    saved: Option<bool>,
    error: Option<String>,
}

pub fn show(ui: &mut egui::Ui, state: &DaemonState) -> Option<Request> {
    let id = ui.id().with("translation-form");
    let mut form: Form = ui.data_mut(|data| data.get_temp(id)).unwrap_or_default();
    let saved = *form
        .saved
        .get_or_insert_with(|| translation::load_key().is_some());
    let mut request = None;
    let config = &state.automation.config;
    let language = translation::language_name(&config.translation.language);

    let mut on = state.translation.active;
    if settings::row(ui, &format!("Translate into {language}"), |ui| {
        ui.add_enabled(saved || on, widgets::toggle(&mut on))
    })
    .changed()
    {
        request = Some(Request::SetTranslating(on));
    }
    let status = &state.translation.status;
    if status.is_empty() {
        ui.add(widgets::caption(
            "Speech from apps playing on this computer is translated by Google Gemini and read \
             in your ear, while the original plays quieter.",
        ));
    } else if state.translation.active {
        ui.add(widgets::caption(status));
    } else {
        ui.label(RichText::new(status).small().color(WARN));
    }
    ui.add_space(6.0);

    let mut next = config.clone();
    settings::row(ui, "Language", |ui| {
        widgets::dropdown(ui, "translation-language", language, |ui| {
            for (code, name) in LANGUAGES {
                if ui
                    .selectable_label(next.translation.language == *code, *name)
                    .clicked()
                {
                    (*code).clone_into(&mut next.translation.language);
                }
            }
        });
    });
    ui.add(widgets::label("Original audio while translating"));
    let labels: Vec<String> = VOLUMES.iter().map(|volume| format!("{volume} %")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let current = VOLUMES
        .iter()
        .position(|volume| *volume == next.translation.original_volume);
    if let Some(index) = widgets::segmented(ui, &labels, current) {
        next.translation.original_volume = VOLUMES[index];
    }
    if next != *config {
        request = Some(Request::SetConfig(next));
    }
    ui.add_space(6.0);

    if saved {
        settings::row(ui, "Gemini API key saved", |ui| {
            if ui.add(widgets::button("Remove")).clicked() {
                form.error = translation::save_key("")
                    .err()
                    .map(|error| error.to_string());
                form.saved = None;
            }
        });
    } else {
        ui.add(widgets::label("Gemini API key"));
        ui.horizontal(|ui| {
            let width = ui.available_width() - 80.0;
            ui.add(widgets::input(&mut form.key, "Paste the key", width).password(true));
            if ui
                .add_enabled(!form.key.trim().is_empty(), widgets::button("Save"))
                .clicked()
            {
                form.error = translation::save_key(&form.key)
                    .err()
                    .map(|error| format!("Could not save the key: {error}"));
                form.key.clear();
                form.saved = None;
            }
        });
        ui.horizontal(|ui| {
            ui.add(widgets::caption("Free key:"));
            ui.hyperlink_to(
                RichText::new("aistudio.google.com/apikey").small(),
                KEY_PAGE,
            );
        });
    }
    ui.add(widgets::caption(
        "With a free key, Google may use the audio to improve its products. Stored only on this \
         computer.",
    ));
    if let Some(error) = &form.error {
        ui.label(RichText::new(error).small().color(WARN));
    }
    ui.data_mut(|data| data.insert_temp(id, form));
    request
}
