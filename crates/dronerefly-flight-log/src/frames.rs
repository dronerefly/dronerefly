//! The values of a flight for a program that reads them: rows at a rate, or those of a stream as
//! recorded, and a channel alone.

use std::ops::Range;

use dronerefly_model::table::{reduce, Cell, Rows, Table};
use dronerefly_model::{Channel, ChannelKind, FlightLog, Timeline};

use crate::{Error, ErrorCode};

/// The rows to read of a flight
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FramesOptions {
    /// Rows a second: 10 with none, 0.1 for one every ten seconds. Never more than the fastest
    /// stream of the log records
    pub rate: Option<f64>,
    /// The records of this stream as they are, in place of rows at a rate
    pub stream: Option<String>,
    /// The channels, in order: all those with values when none are given
    pub channels: Option<Vec<Channel>>,
    /// Seconds of the flight, both included
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// The values to read of a channel
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeriesOptions {
    /// Values a second: those of the log as they are with none
    pub rate: Option<f64>,
    /// Seconds of the flight, both included
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// At most this many values, the lowest and the highest kept: for a chart
    pub points: Option<usize>,
}

/// The times and the values of a channel
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    /// Seconds since the start of the flight
    pub t: Vec<f64>,
    /// NaN when missing
    pub values: Vec<f64>,
}

/// The values of several channels at the same times
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeriesSet {
    /// Seconds since the start of the flight
    pub t: Vec<f64>,
    /// The values of each channel, in the order asked: NaN when missing
    pub values: Vec<(Channel, Vec<f64>)>,
}

/// Rows of a flight, kept by column
#[derive(Debug, Clone, PartialEq)]
pub struct Frames {
    /// Seconds since the start of the flight
    pub t: Vec<f64>,
    /// The values of each channel, one per row
    pub columns: Vec<(Channel, Column)>,
}

/// The values of a channel, one per row
#[derive(Debug, Clone, PartialEq)]
pub enum Column {
    /// NaN when missing
    Numbers(Vec<f64>),
    /// The labels of a state, and the one of each row: none before its first
    States {
        labels: Vec<String>,
        rows: Vec<Option<usize>>,
    },
}

/// A row: the values of the channels at a time
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    frames: &'a Frames,
    row: usize,
}

impl Frames {
    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    pub fn get(&self, row: usize) -> Option<Frame<'_>> {
        (row < self.len()).then_some(Frame { frames: self, row })
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Frame<'_>> {
        (0..self.len()).map(|row| Frame { frames: self, row })
    }

    pub fn column(&self, channel: Channel) -> Option<&Column> {
        let mut columns = self.columns.iter();
        columns.find(|(c, _)| *c == channel).map(|(_, c)| c)
    }
}

impl<'a> Frame<'a> {
    /// Seconds since the start of the flight
    pub fn t(&self) -> f64 {
        self.frames.t[self.row]
    }

    /// The value of a channel of numbers: none when the log has none then
    pub fn number(&self, channel: Channel) -> Option<f64> {
        match self.frames.column(channel)? {
            Column::Numbers(values) => Some(values[self.row]).filter(|value| !value.is_nan()),
            Column::States { .. } => None,
        }
    }

    /// The state of a channel of states: none when the log has none then
    pub fn state(&self, channel: Channel) -> Option<&'a str> {
        match self.frames.column(channel)? {
            Column::States { labels, rows } => rows[self.row].map(|label| labels[label].as_str()),
            Column::Numbers(_) => None,
        }
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::InvalidOptions, message)
}

impl FramesOptions {
    /// The rows asked for, as those of a CSV: an error tells the streams of the flight
    pub fn rows(&self, flight: &FlightLog) -> Result<Rows, Error> {
        match (&self.stream, self.rate) {
            (Some(_), Some(_)) => Err(invalid("give `rate` or `stream`, not both")),
            (Some(stream), None) => {
                let streams = Table::streams(flight);
                match streams.contains(&stream.as_str()) {
                    true => Ok(Rows::Stream(stream.clone())),
                    false => Err(invalid(format!(
                        "no stream `{stream}`: this flight has {}",
                        streams.join(", ")
                    ))),
                }
            }
            (None, Some(rate)) if !(rate.is_finite() && rate > 0.0) => {
                Err(invalid(format!("`rate` must be above 0, not {rate}")))
            }
            (None, Some(rate)) => Ok(Rows::Rate(rate)),
            (None, None) => Ok(Rows::default()),
        }
    }
}

/// The rows of a flight
pub(crate) fn frames(flight: &FlightLog, options: &FramesOptions) -> Result<Frames, Error> {
    let rows = options.rows(flight)?;
    let table = Table::new(flight, &rows);
    let channels = match &options.channels {
        Some(channels) => {
            for &channel in channels {
                let id = channel.id();
                if channel.info().kind == ChannelKind::Records {
                    return Err(invalid(format!(
                        "`{id}` has several records at a time, which don't fit in a row"
                    )));
                }
                // Of another stream, whose records are at other times
                if let Rows::Stream(stream) = &rows {
                    if flight.has(channel) && !table.has(channel) {
                        return Err(invalid(format!("`{id}` isn't in the stream `{stream}`")));
                    }
                }
            }
            channels.clone()
        }
        None => {
            let known = |&c: &Channel| flight.series(c).is_none_or(|series| series.has_values());
            table.channels().into_iter().filter(known).collect()
        }
    };
    let within = table.within(options.from, options.to);
    let times = &table.times()[within.clone()];
    let columns = channels.into_iter().map(|channel| {
        let column = match channel.info().kind {
            ChannelKind::State => states(flight, channel, times),
            _ => {
                let value = |row| match table.cell(channel, row) {
                    Some(Cell::Number(value)) => value,
                    _ => f64::NAN,
                };
                Column::Numbers(within.clone().map(value).collect())
            }
        };
        (channel, column)
    });
    Ok(Frames {
        columns: columns.collect(),
        t: times.to_vec(),
    })
}

fn states(flight: &FlightLog, channel: Channel, times: &[f64]) -> Column {
    let Some(states) = flight.states(channel) else {
        return Column::States {
            labels: Vec::new(),
            rows: vec![None; times.len()],
        };
    };
    let at = |t: &f64| {
        let started = states.t.partition_point(|start| start <= t);
        let change = started.checked_sub(1)?;
        Some(usize::from(states.changes[change]))
    };
    Column::States {
        labels: states.values.iter().map(|v| v.label.clone()).collect(),
        rows: times.iter().map(at).collect(),
    }
}

/// A channel of numbers alone: empty when the flight doesn't have it
pub(crate) fn series(
    flight: &FlightLog,
    channel: Channel,
    options: &SeriesOptions,
) -> Result<Series, Error> {
    if channel.info().kind != ChannelKind::Sampled {
        let id = channel.id();
        return Err(invalid(format!("`{id}` isn't a channel of numbers")));
    }
    if let Some(points) = options.points.filter(|&points| points < 2) {
        return Err(invalid(format!("`points` must be 2 or more, not {points}")));
    }
    let Some((timeline, recorded)) = flight.sampled(channel) else {
        return Ok(Series::default());
    };
    let whole = match options.rate {
        Some(_) => {
            let rows = FramesOptions {
                rate: options.rate,
                channels: Some(vec![channel]),
                from: options.from,
                to: options.to,
                stream: None,
            };
            let mut frames = frames(flight, &rows)?;
            match frames.columns.pop() {
                Some((_, Column::Numbers(values))) => Series {
                    t: frames.t,
                    values,
                },
                _ => Series::default(),
            }
        }
        None => {
            let records = within(timeline, options.from, options.to);
            Series {
                values: records.clone().map(|i| recorded.get(i)).collect(),
                t: timeline.t[records].to_vec(),
            }
        }
    };
    let Some(points) = options.points else {
        return Ok(whole);
    };
    let all: Vec<usize> = (0..whole.t.len()).collect();
    let kept = reduce(&all, points, |i| whole.values[i]);
    Ok(Series {
        t: kept.iter().map(|&i| whole.t[i]).collect(),
        values: kept.iter().map(|&i| whole.values[i]).collect(),
    })
}

/// Several channels of numbers at the same times: those of the log when one stream recorded them
/// all, else rows at a rate, as those of [`frames`]
pub(crate) fn series_of(
    flight: &FlightLog,
    channels: &[Channel],
    options: &SeriesOptions,
) -> Result<SeriesSet, Error> {
    for channel in channels {
        if channel.info().kind != ChannelKind::Sampled {
            let id = channel.id();
            return Err(invalid(format!("`{id}` isn't a channel of numbers")));
        }
    }
    // The lowest and the highest of each
    let least = 2 * channels.len();
    if let Some(points) = options.points.filter(|&points| points < least) {
        return Err(invalid(format!(
            "`points` must be {least} or more for {} channels, not {points}",
            channels.len()
        )));
    }
    let mut timelines = channels.iter().filter_map(|&c| flight.sampled(c));
    let Some((timeline, _)) = timelines.next() else {
        let values = channels.iter().map(|&channel| (channel, Vec::new()));
        return Ok(SeriesSet {
            t: Vec::new(),
            values: values.collect(),
        });
    };
    let together = timelines.all(|(other, _)| other.t == timeline.t);
    let whole = if together && options.rate.is_none() {
        let records = within(timeline, options.from, options.to);
        let values = channels.iter().map(|&channel| {
            let values = match flight.sampled(channel) {
                Some((_, series)) => records.clone().map(|i| series.get(i)).collect(),
                None => vec![f64::NAN; records.len()],
            };
            (channel, values)
        });
        SeriesSet {
            values: values.collect(),
            t: timeline.t[records.clone()].to_vec(),
        }
    } else {
        let rows = FramesOptions {
            rate: options.rate,
            channels: Some(channels.to_vec()),
            from: options.from,
            to: options.to,
            stream: None,
        };
        let frames = frames(flight, &rows)?;
        let values = frames.columns.into_iter().filter_map(|(channel, column)| {
            let Column::Numbers(values) = column else {
                return None;
            };
            Some((channel, values))
        });
        SeriesSet {
            values: values.collect(),
            t: frames.t,
        }
    };
    let Some(points) = options.points.filter(|&points| whole.t.len() > points) else {
        return Ok(whole);
    };
    // In each bucket, the lowest and the highest of every channel, whose times all of them get
    let all: Vec<usize> = (0..whole.t.len()).collect();
    let size = all.len().div_ceil(points / least);
    let mut kept = Vec::with_capacity(points);
    for bucket in all.chunks(size) {
        let start = kept.len();
        for (_, values) in &whole.values {
            kept.extend(reduce(bucket, 2, |i| values[i]));
        }
        kept[start..].sort_unstable();
    }
    kept.dedup();
    let pick = |values: &[f64]| kept.iter().map(|&i| values[i]).collect();
    Ok(SeriesSet {
        t: pick(&whole.t),
        values: whole.values.iter().map(|(c, v)| (*c, pick(v))).collect(),
    })
}

fn within(timeline: &Timeline, from: Option<f64>, to: Option<f64>) -> Range<usize> {
    let start = from.map_or(0, |from| timeline.t.partition_point(|&t| t < from));
    let end = to.map_or(timeline.t.len(), |to| {
        timeline.t.partition_point(|&t| t <= to)
    });
    start..end.max(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::spark;

    fn message(result: Result<Frames, Error>) -> String {
        let error = result.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidOptions);
        error.message
    }

    #[test]
    fn rows_are_at_any_rate_on_the_times_of_the_flight() {
        let flight = spark();
        let end = flight.summary.duration;
        let (height, mode, wind) = (
            Channel::HeightAboveTakeoff,
            Channel::FlightMode,
            Channel::WindSpeed,
        );
        for rate in [0.1, 1.0, 5.0] {
            let options = FramesOptions {
                rate: Some(rate),
                channels: Some(vec![height, mode, wind]),
                ..FramesOptions::default()
            };
            let frames = flight.frames(&options).unwrap();
            assert_eq!(frames.len(), (end * rate).floor() as usize + 1);
            // The very values of the flight then
            for frame in frames.iter() {
                let value = flight.value_at(height, frame.t());
                assert_eq!(frame.number(height), value.filter(|v| !v.is_nan()));
                let state = flight.state_at(mode, frame.t());
                assert_eq!(frame.state(mode), state.map(|state| state.label.as_str()));
                // One the log doesn't have is there, without values
                assert_eq!(frame.number(wind), None);
            }
            assert!(frames.column(wind).is_some());
        }
    }

    #[test]
    fn a_part_of_the_flight_and_its_records_as_they_are() {
        let flight = spark();
        let part = FramesOptions {
            rate: Some(2.0),
            from: Some(10.2),
            to: Some(12.0),
            ..FramesOptions::default()
        };
        assert_eq!(flight.frames(&part).unwrap().t, [10.5, 11.0, 11.5, 12.0]);
        let stream = flight.stream(Channel::HeightAboveTakeoff).unwrap();
        let options = FramesOptions {
            stream: Some(stream.name.clone()),
            ..FramesOptions::default()
        };
        assert_eq!(flight.frames(&options).unwrap().t, stream.t());
    }

    #[test]
    fn a_thinned_series_keeps_its_peak() {
        let flight = spark();
        let read = |points| {
            let options = SeriesOptions {
                points,
                ..SeriesOptions::default()
            };
            flight.series(Channel::HeightAboveTakeoff, &options)
        };
        let highest = |values: &[f64]| values.iter().copied().fold(f64::MIN, f64::max);
        let whole = read(None).unwrap();
        let thinned = read(Some(50)).unwrap();
        assert!(whole.t.len() > 1000 && thinned.t.len() <= 50);
        assert_eq!(highest(&whole.values), highest(&thinned.values));
        assert!(read(Some(1)).is_err());
    }

    #[test]
    fn several_series_share_their_times_and_keep_each_peak() {
        let flight = spark();
        let (height, speed, battery, wind) = (
            Channel::HeightAboveTakeoff,
            flight.channel("velocity_north").unwrap(),
            flight.channel("battery_voltage").unwrap(),
            Channel::WindSpeed,
        );
        let read = |channels: &[Channel], options: SeriesOptions| {
            let set = flight.series_of(channels, &options).unwrap();
            assert!(set.values.iter().all(|(_, v)| v.len() == set.t.len()));
            assert!(set.t.is_sorted_by(|a, b| a < b));
            set
        };
        // Of one stream: its records, as the series alone
        let alone = flight.series(height, &SeriesOptions::default()).unwrap();
        let whole = read(&[height, speed, wind], SeriesOptions::default());
        assert_eq!((&whole.t, &whole.values[0].1), (&alone.t, &alone.values));
        assert!(whole.values[2].1.iter().all(|value| value.is_nan()));

        let extremes = |values: &[f64]| {
            let known = values.iter().copied().filter(|value| !value.is_nan());
            known.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)))
        };
        let points = |points| SeriesOptions {
            points: Some(points),
            ..SeriesOptions::default()
        };
        for most in [6, 7, 100] {
            let thinned = read(&[height, speed, wind], points(most));
            assert!(thinned.t.len() <= most);
            for (all, kept) in whole.values.iter().zip(&thinned.values) {
                assert_eq!(extremes(&all.1), extremes(&kept.1));
            }
        }
        // At a rate, on the times of the frames
        let slow = SeriesOptions {
            rate: Some(1.0),
            ..SeriesOptions::default()
        };
        let set = read(&[height, battery], slow);
        assert_eq!(set.t[..3], [0.0, 1.0, 2.0]);
        assert!(set.values[1].1.iter().any(|value| *value > 5.0));

        assert!(read(&[], SeriesOptions::default()).t.is_empty());
        assert!(read(&[wind], points(10)).t.is_empty());
        assert!(flight.series_of(&[height, speed], &points(3)).is_err());
        let mode = flight.series_of(&[height, Channel::FlightMode], &SeriesOptions::default());
        assert!(mode.is_err());
    }

    #[test]
    fn series_recorded_apart_are_put_on_the_same_times() {
        use dronerefly_model::{FlightData, Series, Stream};
        let mut data = FlightData::default();
        let mut add = |name: &str, step: f64, channel| {
            let t: Vec<f64> = (0..)
                .map(|i| f64::from(i) * step)
                .take_while(|t| *t <= 10.0)
                .collect();
            let values = Series::F32(t.iter().map(|&t| t as f32).collect());
            data.streams
                .push(Stream::sampled(name, t, [(channel, values)].into()));
        };
        add("position", 0.05, Channel::HeightAboveTakeoff);
        add("wind", 1.0, Channel::WindSpeed);
        let flight = crate::Flight::from(FlightLog::new(data));
        let both = [Channel::HeightAboveTakeoff, Channel::WindSpeed];
        let set = flight.series_of(&both, &SeriesOptions::default()).unwrap();
        // Ten a second, as the frames
        assert_eq!(set.t.len(), 101);
        assert_eq!((set.values[0].1[20], set.values[1].1[20]), (2.0, 2.0));
    }

    #[test]
    fn what_cannot_be_read_is_told() {
        let flight = spark();
        let rate = |rate| {
            message(flight.frames(&FramesOptions {
                rate: Some(rate),
                ..FramesOptions::default()
            }))
        };
        assert!(rate(0.0).contains("above 0"));
        assert!(rate(f64::NAN).contains("above 0"));
        let events = flight.channel("events").unwrap();
        assert!(message(flight.frames(&FramesOptions {
            channels: Some(vec![events]),
            ..FramesOptions::default()
        }))
        .contains("several records"));
        assert!(message(flight.frames(&FramesOptions {
            stream: Some("nope".into()),
            ..FramesOptions::default()
        }))
        .contains("this flight has"));
        let series = flight.series(Channel::FlightMode, &SeriesOptions::default());
        assert!(series.is_err());
        assert_eq!(flight.channel("altitude"), None);
    }
}
