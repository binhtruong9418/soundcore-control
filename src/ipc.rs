use openscq30_lib::settings::{SettingId, Value};

pub const BUS_NAME: &str = "io.github.binhtruong9418.SoundcoreControl";
pub const OBJECT_PATH: &str = "/io/github/binhtruong9418/SoundcoreControl";

pub type SettingChanges = Vec<(SettingId, Value)>;

#[zbus::proxy(
    interface = "io.github.binhtruong9418.SoundcoreControl1",
    default_service = "io.github.binhtruong9418.SoundcoreControl",
    default_path = "/io/github/binhtruong9418/SoundcoreControl"
)]
pub trait Daemon {
    fn state(&self) -> zbus::Result<String>;
    fn set_settings(&self, changes: &str) -> zbus::Result<()>;
    fn set_config(&self, config: &str) -> zbus::Result<()>;
    fn set_translating(&self, on: bool) -> zbus::Result<()>;
    fn reconnect(&self) -> zbus::Result<()>;
    fn disconnect(&self) -> zbus::Result<()>;
    fn select_device(&self, mac_address: &str) -> zbus::Result<()>;
    fn set_model(&self, mac_address: &str, model: &str) -> zbus::Result<()>;
    fn open_window(&self) -> zbus::Result<()>;
    fn quit(&self) -> zbus::Result<()>;

    #[zbus(signal)]
    fn state_changed(&self, state: &str) -> zbus::Result<()>;
}
