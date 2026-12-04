use std::collections::HashMap;

use anyhow::{Context, Result, anyhow};
use macaddr::MacAddr6;
use zbus::{
    Connection,
    fdo::ObjectManagerProxy,
    zvariant::{OwnedObjectPath, OwnedValue},
};

const VENDOR_UUID_PREFIX: &str = "0cf12d31-fac3-4553-bd80-d6832e7";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub mac_address: MacAddr6,
    pub name: String,
    pub has_soundcore_service: bool,
}

pub struct Bluez {
    connection: Connection,
}

impl Bluez {
    pub async fn new() -> Result<Self> {
        Ok(Self {
            connection: Connection::system().await.context("no system bus")?,
        })
    }

    pub async fn connected_devices(&self) -> Result<Vec<BluetoothDevice>> {
        let mut devices: Vec<_> = self
            .devices()
            .await?
            .into_iter()
            .filter_map(|(_, properties)| {
                if !get::<bool>(&properties, "Connected").unwrap_or(false) {
                    return None;
                }
                let mac_address = get::<String>(&properties, "Address")?.parse().ok()?;
                let name = get::<String>(&properties, "Alias")
                    .or_else(|| get::<String>(&properties, "Name"))
                    .unwrap_or_default();
                let has_soundcore_service = get::<Vec<String>>(&properties, "UUIDs")
                    .unwrap_or_default()
                    .iter()
                    .any(|uuid| uuid.to_ascii_lowercase().starts_with(VENDOR_UUID_PREFIX));
                Some(BluetoothDevice {
                    mac_address,
                    name,
                    has_soundcore_service,
                })
            })
            .collect();
        devices.sort_by_key(|device| device.mac_address.into_array());
        Ok(devices)
    }

    pub async fn disconnect(&self, mac_address: MacAddr6) -> Result<()> {
        let wanted = mac_address.to_string();
        let path = self
            .devices()
            .await?
            .into_iter()
            .find(|(_, properties)| {
                get::<String>(properties, "Address")
                    .is_some_and(|address| address.eq_ignore_ascii_case(&wanted))
            })
            .map(|(path, _)| path)
            .ok_or_else(|| anyhow!("{wanted} is not known to BlueZ"))?;
        self.connection
            .call_method(
                Some("org.bluez"),
                &path,
                Some("org.bluez.Device1"),
                "Disconnect",
                &(),
            )
            .await
            .context("BlueZ refused to disconnect")?;
        Ok(())
    }

    async fn devices(&self) -> Result<Vec<(OwnedObjectPath, HashMap<String, OwnedValue>)>> {
        let objects = ObjectManagerProxy::builder(&self.connection)
            .destination("org.bluez")?
            .path("/")?
            .build()
            .await?
            .get_managed_objects()
            .await
            .context("could not query BlueZ")?;
        Ok(objects
            .into_iter()
            .filter_map(|(path, mut interfaces)| {
                let properties = interfaces.remove("org.bluez.Device1")?;
                Some((
                    path,
                    properties
                        .into_iter()
                        .map(|(name, value)| (name.to_string(), value))
                        .collect(),
                ))
            })
            .collect())
    }
}

fn get<T: TryFrom<OwnedValue>>(properties: &HashMap<String, OwnedValue>, name: &str) -> Option<T> {
    properties
        .get(name)
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| T::try_from(value).ok())
}
