//! The flight as a table, for what shows or writes it in rows: every channel at a rate chosen, or
//! one stream as it was recorded. Records channels stay out: several at a time don't fit in a row.

use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{Channel, Flight, StateValue, StreamData, Timeline};

/// The rates offered for a table, in rows a second: those up to the flight's fastest stream, see
/// [`Table::rates`]. A table takes any other
pub const RATES: [u16; 3] = [1, 10, 50];

/// What the rows of a table are
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rows {
    /// A row per step of time from time 0, every channel's value then: computed where its stream
    /// has no record within the step. Any number of rows a second: 0.1 is one every ten seconds
    Rate(f64),
    /// A row per record of a sampled stream, by its name: its channels, nothing computed
    Stream(String),
}

impl Default for Rows {
    fn default() -> Self {
        Rows::Rate(10.0)
    }
}

/// A value of a table's cell
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell<'a> {
    Number(f64),
    State(&'a StateValue),
}

/// The rows of a flight, worked out once; the cells as they are asked for
#[derive(Debug, Clone)]
pub struct Table<'a> {
    flight: &'a Flight,
    rows: Rows,
    /// The time of each row
    t: Arc<[f64]>,
    /// The stream of the rows, for rows of a stream
    stream: Option<&'a Timeline>,
}

/// The rows of a table without its flight, to keep them and make the table again at no cost
#[derive(Debug, Clone, PartialEq)]
pub struct KeptRows {
    rows: Rows,
    t: Arc<[f64]>,
}

impl KeptRows {
    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    /// The time of each row
    pub fn times(&self) -> &[f64] {
        &self.t
    }

    /// The row a time is in: the last that starts at or before it
    pub fn row_at(&self, t: f64) -> Option<usize> {
        self.t.partition_point(|&row| row <= t).checked_sub(1)
    }
}

impl<'a> Table<'a> {
    /// The records a second of the fastest sampled stream, in whole ones, 1 at least: a rate above it
    /// would only repeat values worked out between its records
    fn fastest(flight: &Flight) -> f64 {
        let fastest = flight
            .streams()
            .iter()
            .filter_map(|stream| stream.timeline())
            .filter_map(|timeline| crate::budget::usual_rate(&timeline.t))
            .fold(0.0, f64::max);
        fastest.round().max(1.0)
    }

    /// The rates offered for a flight: those of [`RATES`] its fastest sampled stream records, and
    /// its own when it is under the highest of them
    pub fn rates(flight: &Flight) -> Vec<u16> {
        let fastest = Self::fastest(flight);
        let offered = RATES.iter().copied();
        let mut rates: Vec<u16> = offered.filter(|&hz| f64::from(hz) < fastest).collect();
        rates.push(fastest.min(f64::from(RATES[RATES.len() - 1])) as u16);
        rates.dedup();
        rates
    }

    /// The table of a flight; a stream it doesn't have, or a rate that isn't above 0, gives
    /// the default rate, and a rate past the fastest stream's that one
    pub fn new(flight: &'a Flight, rows: &Rows) -> Self {
        if let Rows::Stream(name) = rows {
            let stream = flight.streams().iter().find(|s| s.name == *name);
            if let Some(timeline) = stream.and_then(|stream| stream.timeline()) {
                return Table {
                    flight,
                    rows: rows.clone(),
                    t: timeline.t.as_slice().into(),
                    stream: Some(timeline),
                };
            }
        }
        let asked = match rows {
            Rows::Rate(hz) if hz.is_finite() && *hz > 0.0 => *hz,
            _ => match Rows::default() {
                Rows::Rate(hz) => hz,
                Rows::Stream(_) => unreachable!(),
            },
        };
        let hz = asked.min(Self::fastest(flight));
        let has_records = flight.streams().iter().any(|s| !s.t().is_empty());
        let count = if has_records {
            (flight.end() * hz).floor() as usize + 1
        } else {
            0
        };
        Table {
            flight,
            rows: Rows::Rate(hz),
            t: (0..count).map(|i| i as f64 / hz).collect(),
            stream: None,
        }
    }

    /// Its rows, for [`Table::again`]
    pub fn keep(&self) -> KeptRows {
        KeptRows {
            rows: self.rows.clone(),
            t: self.t.clone(),
        }
    }

    /// The table whose rows were kept, of the same flight
    pub fn again(flight: &'a Flight, kept: &KeptRows) -> Self {
        let stream = match &kept.rows {
            Rows::Stream(name) => flight.streams().iter().find(|s| s.name == *name),
            Rows::Rate(_) => None,
        };
        Table {
            flight,
            rows: kept.rows.clone(),
            t: kept.t.clone(),
            stream: stream.and_then(|stream| stream.timeline()),
        }
    }

    /// What the rows are: the rate or the stream asked for, else the default rate
    pub fn rows(&self) -> &Rows {
        &self.rows
    }

    /// The names of the sampled streams a table can show as recorded
    pub fn streams(flight: &Flight) -> Vec<&str> {
        let sampled = flight.streams().iter();
        sampled
            .filter(|s| matches!(s.data, StreamData::Sampled { .. }))
            .map(|s| s.name.as_str())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    /// The time of each row
    pub fn times(&self) -> &[f64] {
        &self.t
    }

    /// The row a time is in: the last that starts at or before it
    pub fn row_at(&self, t: f64) -> Option<usize> {
        self.t.partition_point(|&row| row <= t).checked_sub(1)
    }

    /// The rows from a time to another, both included: all of them without
    pub fn within(&self, from: Option<f64>, to: Option<f64>) -> Range<usize> {
        let start = from.map_or(0, |from| self.t.partition_point(|&t| t < from));
        let end = to.map_or(self.t.len(), |to| self.t.partition_point(|&t| t <= to));
        start..end.max(start)
    }

    /// The channels a table has a column for: the stream's own, or every sampled and state one
    pub fn channels(&self) -> Vec<Channel> {
        let flight = self.flight;
        if let Rows::Stream(name) = &self.rows {
            let stream = flight.streams().iter().find(|s| s.name == *name);
            return stream.map(|stream| stream.channels()).unwrap_or_default();
        }
        let sampled = flight.channels().filter(|&c| flight.values(c).is_some());
        let states = flight.channels().filter(|&c| flight.states(c).is_some());
        sampled.chain(states).collect()
    }

    /// Whether a channel has a column in this table
    pub fn has(&self, channel: Channel) -> bool {
        match &self.rows {
            Rows::Stream(_) => self.own(channel).is_some(),
            Rows::Rate(_) => self.flight.values(channel).is_some() || self.state(channel),
        }
    }

    fn state(&self, channel: Channel) -> bool {
        self.flight.states(channel).is_some()
    }

    /// The values of a channel of the table's stream
    fn own(&self, channel: Channel) -> Option<&'a crate::Values> {
        let (timeline, series) = self.flight.sampled(channel)?;
        let stream = self.stream?;
        std::ptr::eq(timeline, stream).then_some(series)
    }

    /// A channel's value at a row: of a sampled channel, a number, missing ones included; of a
    /// state, its value then. None out of the table, or before a state's first value
    pub fn cell(&self, channel: Channel, row: usize) -> Option<Cell<'a>> {
        let &t = self.t.get(row)?;
        if self.stream.is_some() {
            return self
                .own(channel)
                .map(|series| Cell::Number(series.get(row)));
        }
        if let Some(states) = self.flight.states(channel) {
            return states.at(t).map(Cell::State);
        }
        self.flight.values(channel)?;
        let value = self.flight.value_at(channel, t).unwrap_or(f64::NAN);
        Some(Cell::Number(value))
    }

    /// Whether a cell of a sampled channel is computed and not recorded: its stream has no record
    /// within the row's step, centered on the row's time, so that records on the rows' times
    /// written a hair off still count. Never in the rows of a stream, nor for a state
    pub fn computed(&self, channel: Channel, row: usize) -> bool {
        let Rows::Rate(hz) = self.rows else {
            return false;
        };
        let (Some(&t), Some(timeline)) = (self.t.get(row), self.flight.timeline(channel)) else {
            return false;
        };
        let half = 0.5 / hz;
        let first = timeline.t.partition_point(|&at| at < t - half);
        timeline.t.get(first).is_none_or(|&at| at >= t + half)
    }
}

/// Picks at most `max` records for a curve, keeping the minimum and maximum of each bucket, in time order
pub fn reduce(frames: &[usize], max: usize, value: impl Fn(usize) -> f64) -> Vec<usize> {
    if frames.len() <= max {
        return frames.to_vec();
    }
    let buckets = (max / 2).max(1);
    let size = frames.len().div_ceil(buckets);
    let mut picked = Vec::with_capacity(buckets * 2);
    for chunk in frames.chunks(size) {
        let by_value = |a: &&usize, b: &&usize| value(**a).total_cmp(&value(**b));
        let values = chunk.iter().filter(|i| !value(**i).is_nan());
        match (values.clone().min_by(by_value), values.max_by(by_value)) {
            (Some(min), Some(max)) => {
                picked.push(*min.min(max));
                if min != max {
                    picked.push(*min.max(max));
                }
            }
            // All missing: keep one, so that lines break there
            _ => picked.push(chunk[0]),
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{FlightData, StateCategory, States, Stream, Values};

    /// The height ten times a second over 2 s, the battery once a second, and a flight mode
    fn flight() -> Flight {
        let mut data = FlightData::default();
        let heights: Vec<f64> = (0..=20).map(|i| f64::from(i) / 10.0).collect();
        let height = Values::F32((0..=20).map(|i| i as f32).collect());
        data.streams.push(Stream::sampled(
            "position",
            heights,
            BTreeMap::from([(Channel::HeightAboveTakeoff, height)]),
        ));
        data.streams.push(Stream::sampled(
            "battery",
            vec![0.0, 1.0, 2.0],
            BTreeMap::from([(Channel::WindSpeed, Values::F32(vec![1.0, 2.0, 3.0]))]),
        ));
        let mode = StateValue::new("GPS", StateCategory::Positioning);
        data.push_state(Channel::FlightMode, States::from_frames(&[0.5], [mode]));
        Flight::new(data)
    }

    #[test]
    fn a_rate_gives_every_channel_at_each_step() {
        let flight = flight();
        let table = Table::new(&flight, &Rows::Rate(10.0));
        assert_eq!(table.len(), 21);
        assert!(table.has(Channel::WindSpeed) && table.has(Channel::FlightMode));
        // Between the battery's records: worked out, and said so
        assert_eq!(table.cell(Channel::WindSpeed, 5), Some(Cell::Number(1.5)));
        assert!(table.computed(Channel::WindSpeed, 5));
        assert!(!table.computed(Channel::WindSpeed, 10));
        assert!(!table.computed(Channel::HeightAboveTakeoff, 5));
        assert_eq!(table.cell(Channel::FlightMode, 4), None);
        assert!(matches!(
            table.cell(Channel::FlightMode, 5),
            Some(Cell::State(_))
        ));
        // A second a row: each has a record of the battery
        let slow = Table::new(&flight, &Rows::Rate(1.0));
        assert_eq!(slow.len(), 3);
        assert!((0..3).all(|row| !slow.computed(Channel::WindSpeed, row)));
        assert_eq!(slow.row_at(1.7), Some(1));
        // Records a hair off the rows' times are theirs
        let mut data = FlightData::default();
        let t: Vec<f64> = (0..30)
            .map(|i| f64::from(i) * 0.1 - 1e-9)
            .map(|t| t.max(0.0))
            .collect();
        let n = t.len();
        data.streams.push(Stream::sampled(
            "frames",
            t,
            BTreeMap::from([(Channel::WindSpeed, Values::F32(vec![1.0; n]))]),
        ));
        let jittered = Flight::new(data);
        let table = Table::new(&jittered, &Rows::Rate(10.0));
        assert!((0..table.len()).all(|row| !table.computed(Channel::WindSpeed, row)));
    }

    #[test]
    fn a_stream_gives_its_records_and_only_its_channels() {
        let flight = flight();
        assert_eq!(Table::streams(&flight), ["position", "battery"]);
        let table = Table::new(&flight, &Rows::Stream("battery".into()));
        assert_eq!(table.times(), [0.0, 1.0, 2.0]);
        assert_eq!(table.channels(), [Channel::WindSpeed]);
        assert!(!table.has(Channel::HeightAboveTakeoff));
        assert_eq!(table.cell(Channel::WindSpeed, 2), Some(Cell::Number(3.0)));
        assert_eq!(table.cell(Channel::HeightAboveTakeoff, 2), None);
        // Recorded 10 times a second at most: no 50
        assert_eq!(Table::rates(&flight), [1, 10]);
        assert_eq!(
            Table::new(&flight, &Rows::Rate(50.0)).rows(),
            &Rows::Rate(10.0)
        );
        // Any other rate, and a part of the flight, on the same times
        let slow = Table::new(&flight, &Rows::Rate(0.5));
        assert_eq!(slow.times(), [0.0, 2.0]);
        let table = Table::new(&flight, &Rows::Rate(4.0));
        assert_eq!(table.within(Some(0.3), Some(1.0)), 2..5);
        assert_eq!(table.within(None, None), 0..table.len());
        assert_eq!(table.within(Some(2.0), Some(1.0)).len(), 0);
        // A stream the flight doesn't have: the default rate
        let other = Table::new(&flight, &Rows::Stream("gps".into()));
        assert_eq!(other.rows(), &Rows::Rate(10.0));
    }

    #[test]
    fn a_slow_flight_is_offered_its_own_rate() {
        let mut data = FlightData::default();
        let t: Vec<f64> = (0..20).map(|i| f64::from(i) / 5.0).collect();
        let speed = Values::F32(vec![1.0; t.len()]);
        let series = BTreeMap::from([(Channel::WindSpeed, speed)]);
        data.streams.push(Stream::sampled("frames", t, series));
        let flight = Flight::new(data);
        assert_eq!(Table::rates(&flight), [1, 5]);
        let table = Table::new(&flight, &Rows::default());
        assert_eq!(table.rows(), &Rows::Rate(5.0));
    }
}
