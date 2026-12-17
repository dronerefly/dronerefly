//! What the footer says, and the names shared by the writer and the reader.

use std::collections::BTreeMap;

use dronerefly_model::StateValue;
use serde::{Deserialize, Serialize};

/// The keys of the footer
pub const FORMAT: &str = "dronerefly.format";
/// Date and time of the first frame, left out of a flight without a date. The column `time` is
/// rounded to the millisecond, for other tools.
pub const START: &str = "dronerefly.start";
pub const META: &str = "dronerefly.meta";
pub const COLUMNS: &str = "dronerefly.columns";
pub const SUMMARY: &str = "dronerefly.summary";

/// The columns that aren't channels
pub const T: &str = "t";
pub const TIME: &str = "time";
pub const EVENTS: &str = "events";
pub const TRAFFIC: &str = "traffic";

pub const SAMPLED: &str = "sampled";
pub const STATE: &str = "state";

/// What each channel's column is, by its name
pub type Columns = BTreeMap<String, ColumnInfo>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnInfo {
    /// `sampled` or `state`: a column of a kind of a later version is ignored
    pub kind: String,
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
}

/// The column with the index of a state in `values`, written only when several share a label
pub fn value_column(id: &str) -> String {
    format!("{id}_value")
}

/// Whether a label doesn't tell which of the values it is
pub fn ambiguous(values: &[StateValue]) -> bool {
    let labels: std::collections::BTreeSet<_> = values.iter().map(|v| &v.label).collect();
    labels.len() < values.len()
}
