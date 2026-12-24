//! The streams of a flight while it is built, and the channels worked out from them: each
//! computed channel goes in the stream of its fastest input, the slower ones read at its times.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    rates, summary, traveled, Angle, Axis, BatteryChannel, BatteryId, Channel, Derived, Records,
    States, Stream, StreamData, Term, Timeline, Values,
};

/// The streams of a flight, and the stream of each channel
#[derive(Debug, Clone, Default)]
pub(crate) struct Streams {
    pub streams: Vec<Stream>,
    pub index: BTreeMap<Channel, usize>,
}

impl Streams {
    pub fn new(streams: Vec<Stream>) -> Self {
        let mut streams = Streams {
            streams,
            index: BTreeMap::new(),
        };
        streams.reindex();
        streams
    }

    fn reindex(&mut self) {
        self.index = self
            .streams
            .iter()
            .enumerate()
            .flat_map(|(i, stream)| stream.channels().into_iter().map(move |c| (c, i)))
            .collect();
    }

    pub fn stream(&self, channel: Channel) -> Option<&Stream> {
        self.streams.get(*self.index.get(&channel)?)
    }

    pub fn has(&self, channel: Channel) -> bool {
        self.index.contains_key(&channel)
    }

    /// The times and the values of a sampled channel
    pub fn sampled(&self, channel: Channel) -> Option<(&Timeline, &Values)> {
        match &self.stream(channel)?.data {
            StreamData::Sampled { timeline, series } => Some((timeline, series.get(&channel)?)),
            _ => None,
        }
    }

    pub fn values(&self, channel: Channel) -> Option<&Values> {
        self.sampled(channel).map(|(_, series)| series)
    }

    pub fn states(&self, channel: Channel) -> Option<&States> {
        match &self.stream(channel)?.data {
            StreamData::State { states, .. } => Some(states),
            _ => None,
        }
    }

    pub fn records(&self, channel: Channel) -> Option<&Records> {
        match &self.stream(channel)?.data {
            StreamData::Records { records, .. } => Some(records),
            _ => None,
        }
    }

    /// The index of the sampled stream of a channel
    pub fn stream_of(&self, channel: Channel) -> Option<usize> {
        let i = *self.index.get(&channel)?;
        self.streams[i].timeline().map(|_| i)
    }

    /// The sampled stream with the most records among those of the channels the flight has
    pub fn fastest(&self, channels: &[Channel]) -> Option<usize> {
        channels
            .iter()
            .filter_map(|&channel| self.stream_of(channel))
            .max_by_key(|&i| (self.streams[i].len(), std::cmp::Reverse(i)))
    }

    pub fn timeline(&self, stream: usize) -> &Timeline {
        self.streams[stream]
            .timeline()
            .expect("the index of a sampled stream")
    }

    /// The values of a sampled channel at the records of a sampled stream: its own, or read
    /// between its records, never across a gap
    pub fn on(&self, stream: usize, channel: Channel) -> Option<Cow<'_, Values>> {
        let (timeline, series) = self.sampled(channel)?;
        if self.stream_of(channel) == Some(stream) {
            return Some(Cow::Borrowed(series));
        }
        let wraps = channel.info().wraps;
        let values = self
            .timeline(stream)
            .t
            .iter()
            .map(|&t| interpolate(timeline, series, wraps, t, false).unwrap_or(f64::NAN));
        Some(Cow::Owned(Values::F64(values.collect())))
    }

    /// Adds a sampled channel to a sampled stream
    pub fn insert(&mut self, stream: usize, channel: Channel, values: Values) {
        if let StreamData::Sampled { series, .. } = &mut self.streams[stream].data {
            series.insert(channel, values);
            self.index.insert(channel, stream);
        }
    }

    /// Adds a stream, or puts it in place of the one of the same name
    pub fn push(&mut self, stream: Stream) {
        match self.streams.iter().position(|s| s.name == stream.name) {
            Some(i) => self.streams[i] = stream,
            None => self.streams.push(stream),
        }
        self.reindex();
    }

    /// Takes out a channel, and its stream when it holds nothing else
    pub fn remove(&mut self, channel: Channel) {
        let Some(&i) = self.index.get(&channel) else {
            return;
        };
        let empty = match &mut self.streams[i].data {
            StreamData::Sampled { series, .. } => {
                series.remove(&channel);
                series.is_empty()
            }
            _ => true,
        };
        if empty {
            self.streams.remove(i);
        }
        self.reindex();
    }

    /// The sampled stream that frames the flight: that of the height, else the position's, else
    /// the one with the most records
    pub fn main(&self) -> Option<usize> {
        self.stream_of(Channel::HeightAboveTakeoff)
            .or_else(|| self.stream_of(Channel::Latitude))
            .or_else(|| {
                let sampled = self.streams.iter().enumerate();
                sampled
                    .filter(|(_, stream)| stream.timeline().is_some_and(|t| !t.is_empty()))
                    .max_by_key(|(i, stream)| (stream.len(), std::cmp::Reverse(*i)))
                    .map(|(i, _)| i)
            })
    }

    /// Seconds from time 0 to the last record of any stream
    pub fn end(&self) -> f64 {
        let last = self.streams.iter().filter_map(|s| s.t().last().copied());
        last.fold(0.0, f64::max)
    }
}

/// The value of a sampled channel at a time, interpolated between the records around it, across
/// a gap only when asked; the last value from the last record on, none before the first or past
/// the last
pub(crate) fn interpolate(
    timeline: &Timeline,
    series: &Values,
    wraps: bool,
    t: f64,
    across_gaps: bool,
) -> Option<f64> {
    let i = timeline.frame_at(t)?;
    let a = series.get(i);
    if i + 1 >= timeline.len() || (timeline.is_gap(i) && !across_gaps) {
        return (i + 1 < timeline.len() || timeline.reaches(t)).then_some(a);
    }
    let b = series.get(i + 1);
    let span = timeline.t[i + 1] - timeline.t[i];
    if a.is_nan() || b.is_nan() || span <= 0.0 {
        return Some(a);
    }
    let f = (t - timeline.t[i]) / span;
    let value = if wraps {
        let delta = (b - a + 540.0).rem_euclid(360.0) - 180.0;
        // In the range the log gives it: from 0 to 360, else within a half turn
        match a < 0.0 || b < 0.0 {
            true => (a + delta * f + 180.0).rem_euclid(360.0) - 180.0,
            false => (a + delta * f).rem_euclid(360.0),
        }
    } else {
        a + (b - a) * f
    };
    Some(value)
}

/// Adds the channels the log doesn't have and the others tell, and returns which: a log that
/// records one keeps its own
pub(crate) fn derive(streams: &mut Streams) -> BTreeSet<Channel> {
    /// Meters per second under which the aircraft doesn't move, and has no direction of travel
    const STILL: f64 = 0.1;

    let mut computed = BTreeSet::new();
    let mut add = |streams: &mut Streams, stream: usize, channel: Channel, values: Vec<f32>| {
        if !streams.has(channel) && values.iter().any(|value| !value.is_nan()) {
            streams.insert(stream, channel, Values::F32(values));
            computed.insert(channel);
        }
    };
    fn each(timeline: &Timeline, value: impl Fn(usize) -> f64) -> Vec<f32> {
        (0..timeline.len()).map(|i| value(i) as f32).collect()
    }
    /// The sum over time of a rate, by trapezoids: nothing across a gap nor beside a missing value
    fn integral(timeline: &Timeline, rate: &Values, per: f64) -> Vec<f32> {
        let mut total = 0.0f64;
        (0..timeline.len())
            .map(|i| {
                if i > 0 && !timeline.is_gap(i - 1) {
                    let (a, b) = (rate.get(i - 1), rate.get(i));
                    if !a.is_nan() && !b.is_nan() {
                        total += (a + b) / 2.0 * (timeline.t[i] - timeline.t[i - 1]) / per;
                    }
                }
                total as f32
            })
            .collect()
    }

    let velocity = [Axis::North, Axis::East].map(Channel::Velocity);
    if !velocity.iter().any(|&channel| streams.has(channel)) {
        if let Some(s) = streams.fastest(&[Channel::Latitude, Channel::Longitude]) {
            let found = (|| {
                let (lat, lon) = (
                    streams.on(s, Channel::Latitude)?,
                    streams.on(s, Channel::Longitude)?,
                );
                let timeline = streams.timeline(s);
                let rates = rates::rates(timeline, |i| [lat.get(i), lon.get(i)]);
                let degree = summary::meters_apart([0.0, 0.0], [1.0, 0.0]);
                let north = each(timeline, |i| rates[i][0] * degree);
                let east = each(timeline, |i| {
                    rates[i][1] * degree * lat.get(i).to_radians().cos()
                });
                Some((north, east))
            })();
            if let Some((north, east)) = found {
                add(streams, s, velocity[0], north);
                add(streams, s, velocity[1], east);
            }
        }
    }
    if !streams.has(Channel::VerticalSpeed) {
        if let Some(s) = streams.stream_of(Channel::HeightAboveTakeoff) {
            let height = streams.values(Channel::HeightAboveTakeoff).cloned();
            if let Some(height) = height {
                let timeline = streams.timeline(s);
                let rates = rates::rates(timeline, |i| [height.get(i)]);
                let speed = each(timeline, |i| rates[i][0]);
                add(streams, s, Channel::VerticalSpeed, speed);
            }
        }
    }
    if let Some(s) = streams.fastest(&velocity) {
        let found = (|| {
            let (north, east) = (streams.on(s, velocity[0])?, streams.on(s, velocity[1])?);
            let timeline = streams.timeline(s);
            let speed = each(timeline, |i| north.get(i).hypot(east.get(i)));
            let direction = each(timeline, |i| {
                let (north, east) = (north.get(i), east.get(i));
                if north.hypot(east) < STILL {
                    f64::NAN
                } else {
                    east.atan2(north).to_degrees().rem_euclid(360.0)
                }
            });
            Some((speed, direction))
        })();
        if let Some((speed, direction)) = found {
            add(streams, s, Channel::HorizontalSpeed, speed);
            add(streams, s, Channel::DirectionOfTravel, direction);
        }
    }
    if let Some(s) = streams.stream_of(Channel::HorizontalSpeed) {
        let traveled = {
            let speed = streams.on(s, Channel::HorizontalSpeed);
            let latitude = streams.on(s, Channel::Latitude);
            let longitude = streams.on(s, Channel::Longitude);
            let positions = latitude.as_deref().zip(longitude.as_deref());
            speed.map(|speed| traveled::distance_traveled(streams.timeline(s), &speed, positions))
        };
        if let Some(traveled) = traveled {
            add(streams, s, Channel::DistanceTraveled, traveled);
        }
    }
    let asked = [Axis::North, Axis::East].map(Channel::VelocitySetpoint);
    if let Some(s) = streams.fastest(&asked) {
        let speed = (|| {
            let (north, east) = (streams.on(s, asked[0])?, streams.on(s, asked[1])?);
            Some(each(streams.timeline(s), |i| {
                north.get(i).hypot(east.get(i))
            }))
        })();
        if let Some(speed) = speed {
            let channel = Channel::Derived(Derived::HorizontalSpeedSetpoint);
            add(streams, s, channel, speed);
        }
    }
    let both = [Channel::HorizontalSpeed, Channel::VerticalSpeed];
    if let Some(s) = streams.fastest(&both) {
        let speed = (|| {
            let (h, v) = (streams.on(s, both[0])?, streams.on(s, both[1])?);
            Some(each(streams.timeline(s), |i| h.get(i).hypot(v.get(i))))
        })();
        if let Some(speed) = speed {
            add(streams, s, Channel::Derived(Derived::Speed3d), speed);
        }
    }

    // Each battery: the whole one, and the packs that have cells
    let batteries: BTreeSet<BatteryId> = streams
        .index
        .keys()
        .filter_map(|channel| match channel {
            Channel::Battery(id, _) => Some(*id),
            _ => None,
        })
        .collect();
    for id in batteries {
        let cells: Vec<Channel> = streams
            .index
            .keys()
            .copied()
            .filter(|channel| {
                matches!(channel, Channel::Battery(of, BatteryChannel::CellVoltage(_)) if *of == id)
            })
            .collect();
        if cells.len() < 2 {
            continue;
        }
        let Some(s) = streams.fastest(&cells) else {
            continue;
        };
        let imbalance = {
            let cells: Vec<Cow<Values>> = cells.iter().filter_map(|&c| streams.on(s, c)).collect();
            each(streams.timeline(s), |i| {
                let measured = cells.iter().map(|cell| cell.get(i)).filter(|v| !v.is_nan());
                let (low, high, count) = measured.fold(
                    (f64::INFINITY, f64::NEG_INFINITY, 0),
                    |(low, high, count), v| (low.min(v), high.max(v), count + 1),
                );
                if count < 2 {
                    f64::NAN
                } else {
                    high - low
                }
            })
        };
        add(
            streams,
            s,
            Channel::Battery(id, BatteryChannel::CellImbalance),
            imbalance,
        );
    }

    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    let supply = [
        battery(BatteryChannel::Voltage),
        battery(BatteryChannel::Current),
    ];
    if let Some(s) = streams.fastest(&supply) {
        let power = (|| {
            let (voltage, current) = (streams.on(s, supply[0])?, streams.on(s, supply[1])?);
            Some(each(streams.timeline(s), |i| {
                voltage.get(i) * current.get(i)
            }))
        })();
        if let Some(power) = power {
            add(streams, s, Channel::Derived(Derived::BatteryPower), power);
        }
    }
    if let Some(s) = streams.stream_of(Channel::Derived(Derived::BatteryPower)) {
        let power = streams.values(Channel::Derived(Derived::BatteryPower));
        let energy = power.map(|power| integral(streams.timeline(s), power, 3600.0));
        if let Some(energy) = energy {
            add(
                streams,
                s,
                Channel::Derived(Derived::BatteryEnergyUsed),
                energy,
            );
        }
    }

    let distances = [
        (
            [Channel::HomeLatitude, Channel::HomeLongitude],
            Channel::DistanceToHome,
        ),
        (
            [Channel::PilotLatitude, Channel::PilotLongitude],
            Channel::Derived(Derived::DistanceToPilot),
        ),
        (
            [Channel::LatitudeSetpoint, Channel::LongitudeSetpoint],
            Channel::Derived(Derived::PositionError),
        ),
    ];
    for ([latitude, longitude], channel) in distances {
        let Some(s) = streams.fastest(&[Channel::Latitude, latitude]) else {
            continue;
        };
        let distance = (|| {
            let aircraft = (
                streams.on(s, Channel::Latitude)?,
                streams.on(s, Channel::Longitude)?,
            );
            let other = (streams.on(s, latitude)?, streams.on(s, longitude)?);
            // NaN where either position is missing
            Some(each(streams.timeline(s), |i| {
                let aircraft = [aircraft.0.get(i), aircraft.1.get(i)];
                summary::meters_apart(aircraft, [other.0.get(i), other.1.get(i)])
            }))
        })();
        if let Some(distance) = distance {
            add(streams, s, channel, distance);
        }
    }

    // The terms of each axis added up, where the log has one of them
    for axis in [Angle::Roll, Angle::Pitch, Angle::Yaw] {
        let terms = [Term::P, Term::I, Term::D, Term::F, Term::S].map(|t| Channel::Pid(t, axis));
        let Some(s) = streams.fastest(&terms) else {
            continue;
        };
        let values: Vec<Cow<'_, Values>> = terms.iter().filter_map(|&t| streams.on(s, t)).collect();
        let sum = each(streams.timeline(s), |i| {
            let terms = values.iter().map(|v| v.get(i)).filter(|v| !v.is_nan());
            terms.fold(f64::NAN, |sum, v| if sum.is_nan() { v } else { sum + v })
        });
        drop(values);
        add(streams, s, Channel::PidSum(axis), sum);
    }

    let yaw = Channel::Attitude(Angle::Yaw);
    let found = streams
        .stream_of(yaw)
        .zip(streams.values(yaw))
        .map(|(s, heading)| {
            let timeline = streams.timeline(s);
            let frames = timeline.len();
            // Between the records around each, the shortest way round; none across a gap
            let rate = each(timeline, |i| {
                let (before, after) = (i.saturating_sub(1), (i + 1).min(frames - 1));
                let dt = timeline.t[after] - timeline.t[before];
                let gap = (before..after).any(|j| timeline.is_gap(j));
                let turned =
                    (heading.get(after) - heading.get(before) + 180.0).rem_euclid(360.0) - 180.0;
                if gap || dt <= 0.0 {
                    f64::NAN
                } else {
                    turned / dt
                }
            });
            (s, rate)
        });
    if let Some((s, rate)) = found {
        add(streams, s, Channel::Rate(Angle::Yaw), rate);
    }
    computed
}
