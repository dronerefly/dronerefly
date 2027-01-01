use jiff::tz::Offset;
use jiff::{Timestamp, ZonedDateTime};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Airframe, BatteryId};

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
    /// The id of the flight: the SHA-256 of the log it comes from, which its flight file keeps
    pub fn id(&self) -> Option<&str> {
        self.source.sha256.as_deref()
    }

    /// A date in the local time of the flight, in UTC when it isn't known: see
    /// [`LogMeta::zone`] for what to write after it
    pub fn local_time(&self, at: Timestamp) -> ZonedDateTime {
        at.to_zoned_datetime(self.offset().to_time_zone())
    }

    /// What the dates of [`LogMeta::local_time`] are told in: "UTC+2", "UTC−3:30", "UTC"
    pub fn zone(&self) -> String {
        let seconds = self.offset().seconds();
        let sign = if seconds < 0 { '−' } else { '+' };
        let minutes = seconds.abs() / 60;
        match (minutes / 60, minutes % 60) {
            (0, 0) => "UTC".to_owned(),
            (hours, 0) => format!("UTC{sign}{hours}"),
            (hours, minutes) => format!("UTC{sign}{hours}:{minutes:02}"),
        }
    }

    /// That of the local time, of UTC when it isn't known or is none that exists
    fn offset(&self) -> Offset {
        let known = self.utc_offset.map(Offset::from_seconds);
        known.and_then(Result::ok).unwrap_or(Offset::UTC)
    }
}

/// Where a flight comes from: an import is done again when its importer changes
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// The format of the log, by its id: `dji`, `litchi`… To compare, and to read another log alike
    pub format: String,
    /// Its name, as shown to people: "DJI flight record", "Litchi CSV"…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_name: Option<String>,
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
    /// Whether the values were rounded since the log: see [`crate::Flight::rounded`]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rounded: bool,
}

impl Source {
    /// The format for people: its name, its id without one
    pub fn format_label(&self) -> &str {
        self.format_name.as_deref().unwrap_or(&self.format)
    }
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
    /// Its shape, when its log names it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub airframe: Option<Airframe>,
}

impl Aircraft {
    /// Its name when the user chose it: until then, some apps call it by the account and the model,
    /// as "someone-Mavic Air"
    pub fn given_name(&self) -> Option<&str> {
        let plain = |text: &str| -> String {
            let text = text.chars().filter(|one| one.is_alphanumeric());
            text.flat_map(char::to_lowercase).collect()
        };
        let name = self.name.as_deref().map(str::trim);
        let name = name.filter(|name| !name.is_empty())?;
        let Some(model) = self.model.as_deref().map(plain) else {
            return Some(name);
        };
        let maker = self.manufacturer.as_deref().map(plain).unwrap_or_default();
        let is_model = |text: &str| {
            let text = plain(text);
            text == model || text.strip_prefix(&maker) == Some(&model)
        };
        let is_made_up = is_model(name)
            || name
                .match_indices('-')
                .any(|(at, _)| is_model(&name[at + 1..]));
        (!is_made_up).then_some(name)
    }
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
    pub distance_traveled: Option<f64>,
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
    /// The filters of the gyro and of the D term, in the order the signal goes through them
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Filter>,
}

/// A filter of the flight controller, as its settings set it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    /// What it filters
    pub input: FilterInput,
    pub kind: FilterKind,
    /// Hertz: the cutoff of a lowpass, the centre of a notch; with the throttle at none for a
    /// lowpass that follows it, the lowest a dynamic notch or one on the motors goes to
    pub hz: f64,
    /// Hertz: the cutoff at full throttle of a lowpass that follows it, the highest a dynamic
    /// notch goes to
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hz: Option<f64>,
    /// How far from straight the cutoff of a lowpass follows the throttle, from 0 straight to 10
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expo: Option<f64>,
    /// The harmonics of the motors' frequency a notch on the motors filters, the first one
    /// itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmonics: Option<u32>,
    /// Hertz: the low edge of a notch's band, which goes as far over its centre
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff_hz: Option<f64>,
    /// How a lowpass is made, where the settings tell
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<FilterShape>,
}

/// How a lowpass is made: its order and kind
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterShape {
    /// First order
    Pt1,
    /// Second order, two first orders in a row
    Pt2,
    /// Third order
    Pt3,
    /// Second order, sharper
    Biquad,
}

impl FilterShape {
    /// As the flight controllers' settings number them
    pub fn of_setting(value: f64) -> Option<FilterShape> {
        match value as i64 {
            0 => Some(FilterShape::Pt1),
            1 => Some(FilterShape::Biquad),
            2 => Some(FilterShape::Pt2),
            3 => Some(FilterShape::Pt3),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            FilterShape::Pt1 => "PT1",
            FilterShape::Pt2 => "PT2",
            FilterShape::Pt3 => "PT3",
            FilterShape::Biquad => "biquad",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterInput {
    Gyro,
    DTerm,
    /// The yaw's PID terms alone
    Yaw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    /// Passes what is under its cutoff
    Lowpass,
    /// Takes out a band around its centre
    Notch,
    /// Notches that move to the loudest peaks between its lowest and its highest
    DynamicNotch,
    /// Notches on the frequency of each motor and its harmonics
    MotorNotch,
}

impl Filter {
    /// Its cutoff at `throttle`, from 0 to 1: the same at every throttle but for a lowpass that
    /// follows it
    pub fn cutoff_at(&self, throttle: f64) -> f64 {
        match (self.kind, self.max_hz) {
            (FilterKind::Lowpass, Some(max)) => {
                let throttle = throttle.clamp(0.0, 1.0);
                let expo = self.expo.unwrap_or(0.0) / 10.0;
                let curve = throttle * (1.0 - throttle) * expo + throttle;
                self.hz + (max - self.hz) * curve
            }
            _ => self.hz,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_made_of_the_model_was_not_chosen() {
        let named = |name: &str| {
            let aircraft = Aircraft {
                name: Some(name.to_owned()),
                manufacturer: Some("DJI".to_owned()),
                model: Some("Mavic 2".to_owned()),
                ..Aircraft::default()
            };
            aircraft.given_name().map(str::to_owned)
        };
        for made_up in [
            "",
            " ",
            "Mavic 2",
            "DJI Mavic 2",
            "someone...-Mavic2",
            "a-b-Mavic 2",
        ] {
            assert_eq!(named(made_up), None, "{made_up}");
        }
        for chosen in ["Red Cat", "X-ray", "My Mavic 2", "DF-02"] {
            assert_eq!(named(chosen).as_deref(), Some(chosen));
        }
    }

    #[test]
    fn dates_are_told_in_the_local_time_and_its_zone() {
        let at = "2026-06-26T22:30:00Z".parse().unwrap();
        let told = |utc_offset| {
            let meta = LogMeta {
                utc_offset,
                ..LogMeta::default()
            };
            let time = meta.local_time(at).strftime("%Y-%m-%d %H:%M");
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
