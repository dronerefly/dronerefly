use dronerefly_model::{LogMeta, Summary};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A flight of the list. What isn't known is none, never zero.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlightRow {
    /// SHA-256 of the log in our libraries, the service's own id in another
    pub id: String,
    pub sha256: Option<String>,
    pub state: FlightState,
    /// Why it waits or failed, for people
    pub error: Option<String>,

    pub start: Option<Timestamp>,
    /// The user wrote its start, its log telling none: they may change it
    pub own_start: bool,
    /// Seconds the local time of the flight is ahead of UTC
    pub utc_offset: Option<i32>,
    /// Seconds: the length of the log
    pub duration: Option<f64>,
    /// Seconds in the air
    pub air_time: Option<f64>,
    /// Meters
    pub distance: Option<f64>,
    /// Meters, from home or the takeoff
    pub max_distance: Option<f64>,
    /// Meters above the takeoff
    pub max_height: Option<f64>,
    /// Meters per second
    pub max_speed: Option<f64>,
    pub photos: Option<u32>,
    pub videos: Option<u32>,
    pub warnings: Option<u32>,
    /// Latitude and longitude
    pub takeoff: Option<[f64; 2]>,
    /// The shape of the flight, an encoded polyline: see [`crate::track`]
    pub track: Option<String>,
    pub place: Option<String>,
    pub aircraft: AircraftRef,
    pub batteries: Vec<BatteryRef>,

    pub name: Option<String>,
    pub notes: Option<String>,
    /// "#7dd3fc"
    pub color: Option<String>,
    pub tags: Vec<String>,

    pub added_at: Option<Timestamp>,
    pub added_by: Option<String>,
    /// The user added it: `edit_own` and `delete_own` are about it
    pub own: bool,
    pub deleted_at: Option<Timestamp>,
    pub files: Vec<FlightFile>,
}

impl FlightRow {
    /// What the flight is called: its name, else where it was, else its file.
    /// [`crate::Sort::Name`] is by it.
    pub fn title(&self) -> Option<&str> {
        let file = || self.files.first()?.name.as_deref().and_then(stem);
        let known = self.name.as_deref().or(self.place.as_deref());
        known.or_else(file)
    }
}

/// The name of a file without its extension
pub fn stem(file: &str) -> Option<&str> {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    (!stem.is_empty()).then_some(stem)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlightState {
    #[default]
    Ready,
    /// Encrypted: its keychains are missing
    Waiting,
    /// Kept, for a later importer
    Failed,
}

/// Its name is in [`crate::Equipment`], once for all its flights
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AircraftRef {
    pub model: Option<String>,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatteryRef {
    pub serial: Option<String>,
    pub cycles: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlightFile {
    pub form: Form,
    pub name: Option<String>,
    /// Bytes
    pub size: Option<u64>,
    /// Where a service gives it: none in a local library
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// The original file
    Log,
    /// Our flight file
    Refly,
}

/// The panel of a flight. Of one that isn't ready, only the row tells something.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightDetail {
    pub row: FlightRow,
    pub meta: LogMeta,
    pub summary: Summary,
}
