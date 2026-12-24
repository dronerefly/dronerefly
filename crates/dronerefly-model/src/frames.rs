//! The values of a flight for a program that reads them: rows at a rate, or those of a stream as
//! recorded, and a channel alone.

use std::ops::Range;

use crate::table::{reduce, Cell, Rows, Table};
use crate::{Channel, ChannelKind, Flight, Timeline};

/// What was asked that can't be read: a rate, a stream or a channel, in words
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OptionsError(String);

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

fn invalid(message: impl Into<String>) -> OptionsError {
    OptionsError(message.into())
}

impl FramesOptions {
    /// The rows asked for, as those of a CSV: an error tells the streams of the flight
    pub fn rows(&self, flight: &Flight) -> Result<Rows, OptionsError> {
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

impl Flight {
    /// A row per step of time with the value of each channel then, or the records of a stream
    pub fn frames(&self, options: &FramesOptions) -> Result<Frames, OptionsError> {
        frames(self, options)
    }

    /// The times and the values of a channel of numbers, for a chart
    pub fn series(
        &self,
        channel: Channel,
        options: &SeriesOptions,
    ) -> Result<Series, OptionsError> {
        series(self, channel, options)
    }

    /// Several channels of numbers at the same times, for the curves of one chart. Without a rate,
    /// those of the log when one stream recorded them all, else 10 a second. `points` keeps the
    /// lowest and the highest value of each channel
    pub fn series_of(
        &self,
        channels: &[Channel],
        options: &SeriesOptions,
    ) -> Result<SeriesSet, OptionsError> {
        series_of(self, channels, options)
    }
}

/// The rows of a flight
fn frames(flight: &Flight, options: &FramesOptions) -> Result<Frames, OptionsError> {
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
            let known = |&c: &Channel| flight.values(c).is_none_or(|series| series.has_values());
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

fn states(flight: &Flight, channel: Channel, times: &[f64]) -> Column {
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
fn series(
    flight: &Flight,
    channel: Channel,
    options: &SeriesOptions,
) -> Result<Series, OptionsError> {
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
fn series_of(
    flight: &Flight,
    channels: &[Channel],
    options: &SeriesOptions,
) -> Result<SeriesSet, OptionsError> {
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
