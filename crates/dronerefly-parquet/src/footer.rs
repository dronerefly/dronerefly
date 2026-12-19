//! What the footer says, and the names shared by the writer and the reader.

use std::collections::BTreeMap;

use dronerefly_model::StateValue;
use serde::{Deserialize, Serialize};

/// The keys of the footer
pub const FORMAT: &str = "dronerefly.format";
/// Date and time of time 0, to the nanosecond, left out of a flight without a date. The column
/// `time` is in microseconds, for other tools.
pub const START: &str = "dronerefly.start";
pub const META: &str = "dronerefly.meta";
pub const STREAMS: &str = "dronerefly.streams";
pub const COLUMNS: &str = "dronerefly.columns";
pub const SUMMARY: &str = "dronerefly.summary";

/// The columns that aren't channels
pub const STREAM: &str = "stream";
pub const T: &str = "t";
pub const TIME: &str = "time";

pub const SAMPLED: &str = "sampled";
pub const STATE: &str = "state";
pub const RECORDS: &str = "records";

/// What each channel's column is, by its name
pub type Columns = BTreeMap<String, ColumnInfo>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnInfo {
    /// `sampled`, `state` or `records`: a column of a kind of a later version is skipped
    pub kind: String,
    /// The stream of a sampled channel; that of a state or a records channel is its own name
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stream: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// Worked out from the other channels
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    /// The values of a state, which the column tells by their labels
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<StateValue>,
    /// The fields of the records of a records channel, by name
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, FieldInfo>,
}

/// What a field of records is
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldInfo {
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
}

/// What isn't in the rows of a stream, written only for those that have something to say
pub type Streams = BTreeMap<String, StreamInfo>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamInfo {
    /// To show in a list of streams
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The records a second of the log, for a stream thinned to fit in memory
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_rate: Option<f64>,
}

/// The fields of the records of the channels of the specification, with their labels and units
#[cfg(feature = "write")]
pub fn known_field(channel: dronerefly_model::Channel, name: &str) -> FieldInfo {
    use dronerefly_model::Channel;

    let (label, unit) = match (channel, name) {
        (Channel::Traffic, "id") => ("Identifier", ""),
        (Channel::Traffic, "id_type") => ("Kind of identifier", ""),
        (Channel::Traffic, "source") => ("Source", ""),
        (Channel::Traffic, "latitude") => ("Latitude", "°"),
        (Channel::Traffic, "longitude") => ("Longitude", "°"),
        (Channel::Traffic, "height_above_drone") => ("Height above the aircraft", "m"),
        (Channel::Traffic, "altitude_msl") => ("Altitude above sea level", "m"),
        (Channel::Traffic, "heading") => ("Heading", "°"),
        (Channel::Traffic, "horizontal_speed") => ("Horizontal speed", "m/s"),
        (Channel::Traffic, "distance") => ("Distance", "m"),
        (Channel::Traffic, "severity") => ("Severity", ""),
        (Channel::Events, "kind") => ("Kind", ""),
        (Channel::Events, "severity") => ("Severity", ""),
        (Channel::Events, "message") => ("Message", ""),
        // Its unit is in the field `unit`, as it changes from event to event
        (Channel::Events, "value") => ("Value", ""),
        (Channel::Events, "unit") => ("Unit of the value", ""),
        (Channel::Events, "count") => ("Count", ""),
        (Channel::Events, "origin") => ("Origin", ""),
        _ => (name, ""),
    };
    FieldInfo {
        label: label.to_owned(),
        unit: unit.to_owned(),
    }
}
