//! How channels are stored: sampled series, states and events.

use serde::{Deserialize, Serialize};

use crate::Quantity;

/// The values of a sampled channel, one per record of its stream. Missing values are NaN.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Values {
    F32(Vec<f32>),
    /// For latitudes and longitudes, whose precision needs more than a `f32`
    F64(Vec<f64>),
}

impl Values {
    pub fn len(&self) -> usize {
        match self {
            Values::F32(values) => values.len(),
            Values::F64(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The value of a record, NaN when missing or out of range
    pub fn get(&self, i: usize) -> f64 {
        match self {
            Values::F32(values) => values.get(i).map_or(f64::NAN, |v| f64::from(*v)),
            Values::F64(values) => values.get(i).copied().unwrap_or(f64::NAN),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }

    pub fn as_f32(&self) -> Option<&[f32]> {
        match self {
            Values::F32(values) => Some(values),
            Values::F64(_) => None,
        }
    }

    pub fn as_f64(&self) -> Option<&[f64]> {
        match self {
            Values::F64(values) => Some(values),
            Values::F32(_) => None,
        }
    }

    /// Whether at least one value isn't missing
    /// One value in two, from the first
    pub fn every_other(&self) -> Values {
        match self {
            Values::F32(values) => Values::F32(values.iter().copied().step_by(2).collect()),
            Values::F64(values) => Values::F64(values.iter().copied().step_by(2).collect()),
        }
    }

    pub fn has_values(&self) -> bool {
        self.iter().any(|v| !v.is_nan())
    }
}

/// A value of a state channel
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StateValue {
    /// Text shown to people, the format's own name when there's no better one
    pub label: String,
    pub category: StateCategory,
    /// The format's own code, when it has one
    pub code: Option<i64>,
}

impl StateValue {
    pub fn new(label: impl Into<String>, category: StateCategory) -> Self {
        StateValue {
            label: label.into(),
            category,
            code: None,
        }
    }

    pub fn with_code(mut self, code: i64) -> Self {
        self.code = Some(code);
        self
    }

    pub fn bool(on: bool) -> Self {
        if on {
            StateValue::new("On", StateCategory::On)
        } else {
            StateValue::new("Off", StateCategory::Off)
        }
    }
}

/// A generic category of a state value, that applies to any drone: colors and phases depend on
/// it, not on the format's own values
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateCategory {
    On,
    Off,
    /// Flight modes
    Manual,
    Attitude,
    Positioning,
    /// Faster than positioning, with less protection
    Sport,
    Automatic,
    Takeoff,
    Landing,
    ReturnHome,
    /// Anything else, or a category of a later version
    #[serde(other)]
    Other,
}

/// The changes of a state channel, at their times
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct States {
    /// Time each value starts, in seconds since the flight's time 0, in order
    pub t: Vec<f64>,
    /// The index in `values` of the value that starts at each time
    pub changes: Vec<u16>,
    pub values: Vec<StateValue>,
}

impl States {
    /// The changes of one value per frame, at the times of the frames
    pub fn from_frames(t: &[f64], values: impl IntoIterator<Item = StateValue>) -> Self {
        let mut states = States::default();
        let mut last: Option<u16> = None;
        for (&time, value) in t.iter().zip(values) {
            let index = match states.values.iter().position(|v| *v == value) {
                Some(index) => index as u16,
                None => {
                    states.values.push(value);
                    (states.values.len() - 1) as u16
                }
            };
            if last != Some(index) {
                states.t.push(time);
                states.changes.push(index);
                last = Some(index);
            }
        }
        states
    }

    /// The value at a time: the last change at or before it, none before the first
    pub fn at(&self, t: f64) -> Option<&StateValue> {
        let i = self.t.partition_point(|&start| start <= t).checked_sub(1)?;
        self.values.get(usize::from(self.changes[i]))
    }

    /// The runs of the same value, the last one to `end`: start, end and value
    pub fn runs(&self, end: f64) -> impl Iterator<Item = (f64, f64, &StateValue)> {
        (0..self.t.len()).map(move |i| {
            let until = self.t.get(i + 1).copied().unwrap_or(end.max(self.t[i]));
            (self.t[i], until, &self.values[usize::from(self.changes[i])])
        })
    }

    /// Whether the value is ever something else than the first one
    pub fn varies(&self) -> bool {
        self.t.len() > 1
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
}

/// An instant of the flight
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "EventFields", into = "EventFields")]
pub struct Event {
    /// Seconds since the flight's time 0
    pub t: f64,
    pub kind: EventKind,
    pub severity: Severity,
    /// The app's text, for a message; what the aircraft did, for an automatic action; what
    /// happened, for an event found in the channels. A value is written in place of `{}`
    pub message: Option<String>,
    /// A measure the message tells, stored in its SI unit, for the reader to show in theirs:
    /// written as `value` and `unit`
    pub value: Option<(Quantity, f64)>,
    /// How many it stands for: the photos of a series, a burst or an exposure bracket, which
    /// starts at `t`; 1 for the others
    pub count: u32,
    pub origin: EventOrigin,
}

/// An event as written in a file
#[derive(Serialize, Deserialize)]
struct EventFields {
    t: f64,
    #[serde(default = "unknown")]
    kind: EventKind,
    #[serde(default = "info")]
    severity: Severity,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    value: Option<f64>,
    /// The unit of `value`, one of those of the channels
    #[serde(default)]
    unit: Option<String>,
    #[serde(default = "one")]
    count: u32,
    #[serde(default)]
    origin: EventOrigin,
}

impl From<EventFields> for Event {
    fn from(fields: EventFields) -> Self {
        let unit = fields.unit.as_deref().unwrap_or_default();
        Event {
            t: fields.t,
            kind: fields.kind,
            severity: fields.severity,
            message: fields.message,
            value: fields.value.map(|value| (Quantity::from_unit(unit), value)),
            count: fields.count,
            origin: fields.origin,
        }
    }
}

impl From<Event> for EventFields {
    fn from(event: Event) -> Self {
        EventFields {
            t: event.t,
            kind: event.kind,
            severity: event.severity,
            message: event.message,
            value: event.value.map(|(_, value)| value),
            unit: event.value.map(|(quantity, _)| quantity.unit().to_owned()),
            count: event.count,
            origin: event.origin,
        }
    }
}

fn one() -> u32 {
    1
}

fn unknown() -> EventKind {
    EventKind::Unknown
}

/// That of an event which tells none, or one of a later version
fn info() -> Severity {
    Severity::Info
}

/// Where an event comes from
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventOrigin {
    /// Given by the importer
    #[default]
    Recorded,
    /// Found in the channels when the flight is built, and again each time it is
    Derived,
}

impl Event {
    /// The message, its value written by `format` in place of `{}`; none without a message
    pub fn text(&self, format: impl Fn(Quantity, f64) -> String) -> Option<String> {
        let message = self.message.as_deref()?;
        Some(match self.value {
            Some((quantity, value)) => message.replacen("{}", &format(quantity, value), 1),
            None => message.to_owned(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A text of the app for the pilot: its severity tells a tip from a warning
    Message,
    Photo,
    /// An image the log holds, taken then
    Snapshot,
    VideoStart,
    VideoStop,
    Takeoff,
    Landing,
    LowBattery,
    CriticalBattery,
    /// A change of flight mode
    FlightMode,
    /// A step of a return home
    ReturnHome,
    /// The home point recorded or moved
    HomePoint,
    /// A setting changed in flight: return home height, height limit
    Setting,
    /// The charge going under a ten percent mark
    BatteryLevel,
    /// The farthest point from home
    Farthest,
    /// The aircraft flying without its GNSS position
    GnssUnused,
    /// Nothing recorded in the air, in a log an app recorded: it lost the aircraft's signal
    SignalLost,
    /// What the aircraft did by itself: return home or land on a low battery, a lost signal, a
    /// failure; the message tells which
    AutomaticAction,
    /// A kind of a later version
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Caution,
    Warning,
    Critical,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(label: &str) -> StateValue {
        StateValue::new(label, StateCategory::Other)
    }

    #[test]
    fn states_keep_only_the_changes() {
        let t = [0.0, 1.0, 2.0, 3.0, 4.0];
        let states = States::from_frames(&t, ["A", "A", "B", "B", "A"].map(mode));

        assert_eq!(
            (states.t.as_slice(), states.changes.as_slice()),
            (&[0.0, 2.0, 4.0][..], &[0, 1, 0][..])
        );
        assert_eq!(states.values.len(), 2);
        assert_eq!(states.at(-1.0), None);
        assert_eq!(states.at(3.5).unwrap().label, "B");
        assert_eq!(states.at(9.0).unwrap().label, "A");
        let runs: Vec<_> = states
            .runs(5.0)
            .map(|(a, b, v)| (a, b, v.label.clone()))
            .collect();
        assert_eq!(
            runs,
            [
                (0.0, 2.0, "A".into()),
                (2.0, 4.0, "B".into()),
                (4.0, 5.0, "A".into())
            ]
        );
    }

    #[test]
    fn missing_values_read_as_nan() {
        let series = Values::F32(vec![1.0, f32::NAN]);
        assert_eq!(series.get(0), 1.0);
        assert!(series.get(1).is_nan() && series.get(5).is_nan());
        assert!(series.has_values() && !Values::F32(vec![f32::NAN]).has_values());
    }
}
