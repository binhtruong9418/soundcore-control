use std::collections::HashMap;

use eframe::egui;
use openscq30_lib::DeviceModel;

use crate::catalog;

macro_rules! photo {
    ($file:literal) => {
        Some((
            $file,
            include_bytes!(concat!("../../assets/devices/", $file)).as_slice(),
        ))
    };
}

fn photo(model: DeviceModel) -> Option<(&'static str, &'static [u8])> {
    match model {
        DeviceModel::SoundcoreA3954 => photo!("liberty4pro.png"),
        DeviceModel::SoundcoreA3028 => photo!("lifeq30.png"),
        DeviceModel::SoundcoreA3949 => photo!("p20i.png"),
        DeviceModel::SoundcoreA3959 => photo!("r50i-nc.png"),
        DeviceModel::SoundcoreD1202C => photo!("r60inc.png"),
        DeviceModel::SoundcoreA3062 => photo!("spaceonepro.png"),
        _ => None,
    }
}

#[derive(Default)]
pub struct Photos(HashMap<DeviceModel, Option<egui::TextureHandle>>);

impl Photos {
    pub fn get(
        &mut self,
        context: &egui::Context,
        model: DeviceModel,
    ) -> Option<&egui::TextureHandle> {
        self.0
            .entry(model)
            .or_insert_with(|| {
                let custom = user_photo(model);
                let (name, bytes) = match &custom {
                    Some(bytes) => ("user-photo", bytes.as_slice()),
                    None => photo(model)?,
                };
                let image = image::load_from_memory(bytes).ok()?.to_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                Some(context.load_texture(name, pixels, egui::TextureOptions::LINEAR))
            })
            .as_ref()
    }
}

/// `~/.config/soundcore-control/devices/<MODEL>.png`, e.g. `A3959.png`, overrides the bundled photo.
pub fn user_photo_path(model: DeviceModel) -> Option<std::path::PathBuf> {
    Some(
        dirs::config_dir()?
            .join("soundcore-control/devices")
            .join(format!("{}.png", catalog::code(model))),
    )
}

fn user_photo(model: DeviceModel) -> Option<Vec<u8>> {
    std::fs::read(user_photo_path(model)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_photos_decode() {
        for entry in catalog::MODELS {
            if let Some((name, bytes)) = photo(entry.model) {
                assert!(image::load_from_memory(bytes).is_ok(), "{name}");
            }
        }
    }
}
