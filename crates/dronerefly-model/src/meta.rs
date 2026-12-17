use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BatteryId;

/// What a log says once rather than over time
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogMeta {
    pub source: Source,
    pub aircraft: Aircraft,
    /// The remote controller
    pub remote: Option<Device>,
    pub cameras: Vec<Device>,
    pub gimbals: Vec<Device>,
    pub batteries: Vec<BatteryInfo>,
    /// The app that recorded the flight
    pub app: Option<App>,
    /// Address of the flight, as the app wrote it
    pub address: Option<String>,
    /// Seconds the local time is ahead of UTC, where and when the flight took place
    pub utc_offset: Option<i32>,
    /// Totals the app computed, to compare with ours: never used in their place
    pub reported: Option<Reported>,
}

/// Where a flight comes from: an import is done again when its importer changes
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// "DJI flight record", "Litchi CSV"…
    pub format: String,
    /// Version of the format, when the file says it
    pub format_version: Option<String>,
    /// Name and version of the importer, which change when it improves
    pub importer: String,
    /// SHA-256 of the file of the log, in hexadecimal: the same flight has the same wherever it
    /// was opened, and keeps it in a flight file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aircraft {
    /// The name the user gave it
    pub name: Option<String>,
    /// Who makes it: "DJI"
    pub manufacturer: Option<String>,
    /// Its commercial name without its maker's, "Mini 4 Pro": the same for all the flights of
    /// the model
    pub model: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
}

/// A remote controller, a camera or a gimbal
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
}

impl Device {
    /// The device, none when nothing is known of it
    pub fn known(self) -> Option<Device> {
        (self != Device::default()).then_some(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatteryInfo {
    /// Which pack of an aircraft with several, from 1: written `pack`, none for the only battery
    #[serde(rename = "pack", default)]
    pub id: BatteryId,
    pub serial: Option<String>,
    pub cell_count: Option<u8>,
    pub cycle_count: Option<u32>,
    /// Milliampere-hours
    pub full_capacity: Option<u32>,
    /// Percent of its capacity when new it still holds, as the battery reports it
    pub health: Option<u8>,
    pub firmware: Option<String>,
}

impl Serialize for BatteryId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            BatteryId::Total => serializer.serialize_none(),
            BatteryId::Pack(pack) => serializer.serialize_some(pack),
        }
    }
}

impl<'de> Deserialize<'de> for BatteryId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let pack = Option::<u8>::deserialize(deserializer)?;
        Ok(pack.map_or(BatteryId::Total, BatteryId::Pack))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    /// "DJI Fly", "Litchi"
    pub name: Option<String>,
    /// The system it ran on: "iOS", "Android"
    pub platform: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reported {
    /// Seconds
    pub duration: Option<f64>,
    /// Meters
    pub distance: Option<f64>,
    /// Meters
    pub max_height: Option<f64>,
    /// Meters per second
    pub max_horizontal_speed: Option<f64>,
    /// Meters per second
    pub max_vertical_speed: Option<f64>,
    pub photos: Option<u32>,
    /// Seconds
    pub video_time: Option<f64>,
}
