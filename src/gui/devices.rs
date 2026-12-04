use std::collections::HashMap;

use eframe::egui::{self, RichText};
use openscq30_lib::DeviceModel;

use super::{
    client::Request,
    theme::{self, ACCENT, MUTED, TEXT, WARN},
};
use crate::{
    catalog,
    state::{Candidate, DaemonState},
};

#[derive(Default)]
pub struct ModelPicks(HashMap<String, DeviceModel>);

pub fn switcher(ui: &mut egui::Ui, state: &DaemonState) -> Option<Request> {
    if state.candidates.len() < 2 {
        return None;
    }
    let current = state
        .device
        .as_ref()
        .map(|device| device.mac_address.as_str());
    let selected = state
        .candidates
        .iter()
        .find(|candidate| Some(candidate.mac_address.as_str()) == current)
        .map_or_else(|| "Choose a device".to_owned(), describe);
    let mut request = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Device").color(MUTED));
        egui::ComboBox::from_id_salt("device-switcher")
            .selected_text(selected)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for candidate in &state.candidates {
                    let active = Some(candidate.mac_address.as_str()) == current;
                    if ui.selectable_label(active, describe(candidate)).clicked() && !active {
                        request = Some(Request::SelectDevice(candidate.mac_address.clone()));
                    }
                }
            });
    });
    request
}

pub fn unrecognized(
    ui: &mut egui::Ui,
    state: &DaemonState,
    picks: &mut ModelPicks,
) -> Option<Request> {
    let mut request = None;
    for candidate in state
        .candidates
        .iter()
        .filter(|candidate| candidate.model.is_none())
    {
        theme::card(ui, |ui| {
            ui.label(
                RichText::new(display(candidate))
                    .size(17.0)
                    .color(TEXT)
                    .strong(),
            );
            ui.label(
                RichText::new(
                    "This looks like a Soundcore device, but its Bluetooth name does not match a \
                     known model. Pick the model printed on the box or in the Soundcore app.",
                )
                .color(MUTED),
            );
            let pick = picks
                .0
                .entry(candidate.mac_address.clone())
                .or_insert(catalog::MODELS[0].model);
            model_combo(ui, &candidate.mac_address, pick);
            if ui.button("Use this model").clicked() {
                request = Some(Request::SetModel(candidate.mac_address.clone(), *pick));
            }
        });
        ui.add_space(8.0);
    }
    request
}

pub fn model_override(
    ui: &mut egui::Ui,
    state: &DaemonState,
    picks: &mut ModelPicks,
) -> Option<Request> {
    let device = state.device.as_ref()?;
    let mut request = None;
    theme::card(ui, |ui| {
        ui.label(RichText::new("Device").size(16.0).color(ACCENT).strong());
        row(ui, "Bluetooth name", &device.name);
        row(ui, "Address", &device.mac_address);
        row(ui, "Model", &model_label(device.model));
        ui.add_space(4.0);
        ui.label(
            RichText::new("Wrong model? Choose another one and reconnect.")
                .small()
                .color(MUTED),
        );
        let pick = picks
            .0
            .entry(device.mac_address.clone())
            .or_insert(device.model);
        ui.horizontal(|ui| {
            model_combo(ui, "model-override", pick);
        });
        let changed = *pick != device.model;
        if ui
            .add_enabled(changed, egui::Button::new("Apply model"))
            .clicked()
        {
            request = Some(Request::SetModel(device.mac_address.clone(), *pick));
        }
        if changed {
            ui.label(
                RichText::new("Settings for the wrong model may not work.")
                    .small()
                    .color(WARN),
            );
        }
    });
    request
}

fn model_combo(ui: &mut egui::Ui, salt: &str, pick: &mut DeviceModel) {
    egui::ComboBox::from_id_salt(("model", salt))
        .selected_text(model_label(*pick))
        .width(ui.available_width())
        .height(320.0)
        .show_ui(ui, |ui| {
            for entry in catalog::MODELS {
                ui.selectable_value(pick, entry.model, entry.label());
            }
        });
}

fn model_label(model: DeviceModel) -> String {
    catalog::entry(model).map_or_else(|| catalog::code(model).to_owned(), catalog::Entry::label)
}

fn display(candidate: &Candidate) -> String {
    if candidate.name.trim().is_empty() {
        candidate.mac_address.clone()
    } else {
        candidate.name.clone()
    }
}

fn describe(candidate: &Candidate) -> String {
    match candidate.model {
        Some(model) => format!("{} · {}", display(candidate), catalog::code(model)),
        None => format!("{} · unknown model", display(candidate)),
    }
}

fn row(ui: &mut egui::Ui, name: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).color(MUTED));
        });
    });
}
