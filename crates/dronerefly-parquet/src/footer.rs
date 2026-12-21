//! What the footer says, and the names shared by the writer and the reader.

use std::collections::BTreeMap;

use dronerefly_model::StateValue;
use serde::{Deserialize, Serialize};

/// The keys of the footer
pub const FORMAT: &str = "dronerefly.format";
/// Date and time of time 0, to the nanosecond, left out of a flight without a date
pub const START: &str = "dronerefly.start";
pub const META: &str = "dronerefly.meta";
pub const STREAMS: &str = "dronerefly.streams";
pub const COLUMNS: &str = "dronerefly.columns";
pub const SUMMARY: &str = "dronerefly.summary";

/// The columns that aren't channels
pub const STREAM: &str = "stream";
/// Microseconds since time 0
pub const T: &str = "t";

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
    /// The label and the unit of a channel that isn't in the specification
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// Worked out from the other channels: never written here, set aside when read
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    /// The values of a state, which the column tells by their labels
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<StateValue>,
    /// The fields of the records of a records channel that isn't in the specification, by name
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, FieldInfo>,
}

/// What a field of records is
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldInfo {
    #[serde(default, skip_serializing_if = "String::is_empty")]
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
