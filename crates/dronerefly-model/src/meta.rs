use chrono::{DateTime, FixedOffset, Offset, Utc};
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
    /// How the flight controller was set, for its tuning
    pub tuning: Option<Tuning>,
}

impl LogMeta {
    /// A date in the local time of the flight, in UTC when it isn't known: see
    /// [`LogMeta::zone`] for what to write after it
    pub fn local_time(&self, at: DateTime<Utc>) -> DateTime<FixedOffset> {
        let offset = self.utc_offset.and_then(FixedOffset::east_opt);
        at.with_timezone(&offset.unwrap_or(Utc.fix()))
    }

    /// What the dates of [`LogMeta::local_time`] are told in: "UTC+2", "UTC−3:30", "UTC"
    pub fn zone(&self) -> String {
        let offset = self.utc_offset.and_then(FixedOffset::east_opt);
        let seconds = offset.map_or(0, |offset| offset.local_minus_utc());
        let sign = if seconds < 0 { '−' } else { '+' };
        let minutes = seconds.abs() / 60;
        match (minutes / 60, minutes % 60) {
            (0, 0) => "UTC".to_owned(),
            (hours, 0) => format!("UTC{sign}{hours}"),
            (hours, minutes) => format!("UTC{sign}{hours}:{minutes:02}"),
        }
    }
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
    /// Where the log was recorded, when its format tells: a gap in the log of an app is a signal
    /// lost, one in the log of an aircraft only the recording that skipped
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded_by: Option<RecordedBy>,
}

/// What recorded a log
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedBy {
    /// The app of the pilot's device, from what the aircraft sent it
    App,
    /// The aircraft, on board
    Aircraft,
    /// A value of a later version
    #[serde(other)]
    Other,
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

/// How the flight controller was set, for its tuning
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// Percent of the full output the sum of the PID terms of the roll and the pitch is held
    /// within, each way
    pub pid_sum_limit: Option<f64>,
    /// Likewise, of the yaw
    pub pid_sum_limit_yaw: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_told_in_the_local_time_and_its_zone() {
        let at = "2026-06-26T22:30:00Z".parse().unwrap();
        let told = |utc_offset| {
            let meta = LogMeta {
                utc_offset,
                ..LogMeta::default()
            };
            let time = meta.local_time(at).format("%Y-%m-%d %H:%M");
            format!("{time} {}", meta.zone())
        };
        assert_eq!(told(None), "2026-06-26 22:30 UTC");
        assert_eq!(told(Some(0)), "2026-06-26 22:30 UTC");
        assert_eq!(told(Some(7200)), "2026-06-27 00:30 UTC+2");
        assert_eq!(told(Some(20_700)), "2026-06-27 04:15 UTC+5:45");
        assert_eq!(told(Some(-12_600)), "2026-06-26 19:00 UTC−3:30");
        // No zone is that far: left out
        assert_eq!(told(Some(1_000_000)), "2026-06-26 22:30 UTC");
    }
}
