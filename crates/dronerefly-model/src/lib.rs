//! The flight model of the log viewer: what every panel, exporter and report reads, filled by the
//! importers of `dronerefly-import` and knowing no log format.
//!
//! Its structure follows the telemetry store of [Sam](https://github.com/tudsat-rocket/sam), the
//! ground station of TUDSaT (channels with typed access, sampled series and states), adapted to
//! logs that are complete when loaded: one time axis for all the frame channels, states stored as
//! their changes, and phases and a summary computed once.
//!
//! The README of the crate is its specification, for any language: every channel, the conventions,
//! the rules of what is computed.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::Serialize;

pub mod alerts;
pub mod analysis;
pub mod cells;
mod channel;
mod data;
mod error;
mod generated;
mod meta;
pub mod performance;
mod phases;
mod rates;
pub mod rotation;
mod summary;
mod timeline;
mod traffic;
mod traveled;
pub mod typed;

pub use channel::*;
pub use data::*;
pub use error::FlightError;
pub use meta::*;
pub use phases::Phase;
pub use summary::{Area, Summary};
pub use timeline::Timeline;

/// A video the camera recorded, over a span of the log's time
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub span: Range<f64>,
    /// Whether the log saw it start, and stop: else it ran from before the log, or past it
    pub started: bool,
    pub stopped: bool,
}
pub use traffic::{Report, Traffic, TrafficId, TrafficReport, TrafficSource, TRAFFIC_HOLD};

/// The examples of the README, run as tests
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// One log file: one flight, which may have no takeoff or several
#[derive(Debug, Clone, Serialize)]
pub struct FlightLog {
    pub meta: LogMeta,
    pub timeline: Timeline,
    /// Sampled channels, one value per frame
    pub series: BTreeMap<Channel, Series>,
    /// Those of `series` the log doesn't have, worked out from the others
    pub computed: BTreeSet<Channel>,
    /// State channels, as their changes
    pub states: BTreeMap<Channel, States>,
    /// Sorted by time
    pub events: Vec<Event>,
    /// The records of [`Channel::Traffic`]: the aircraft around, as the drone received them,
    /// sorted by time
    pub traffic: Vec<TrafficReport>,
    /// Over the whole log, in seconds
    pub phases: Vec<(Range<f64>, Phase)>,
    pub summary: Summary,
}

/// What an importer gives to build a flight
#[derive(Debug, Clone, Default)]
pub struct FlightData {
    pub meta: LogMeta,
    pub timeline: Timeline,
    pub series: BTreeMap<Channel, Series>,
    pub states: BTreeMap<Channel, States>,
    pub events: Vec<Event>,
    pub traffic: Vec<TrafficReport>,
}

/// A position of the flight
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TrackPoint {
    /// Index of the frame
    pub frame: usize,
    /// Seconds since the first frame
    pub t: f64,
    pub latitude: f64,
    pub longitude: f64,
    /// Meters above sea level, when known
    pub altitude: Option<f64>,
}

/// Which events to look for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    Any,
    Kind(EventKind),
    /// This severity or higher
    Severity(Severity),
}

impl EventFilter {
    fn matches(self, event: &Event) -> bool {
        match self {
            EventFilter::Any => true,
            EventFilter::Kind(kind) => event.kind == kind,
            EventFilter::Severity(severity) => event.severity >= severity,
        }
    }
}

impl FlightLog {
    /// Builds a flight: adds the derived channels, the phases with their takeoff and landing
    /// events, and the summary.
    ///
    /// Panics when the data doesn't hold together: see [`FlightLog::try_new`], for what comes from
    /// a file.
    pub fn new(data: FlightData) -> Self {
        Self::try_new(data).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Builds a flight, as [`FlightLog::new`], or tells what is wrong with its data. The derived
    /// events given are left out, found again as on the first time.
    pub fn try_new(data: FlightData) -> Result<Self, FlightError> {
        error::check(&data)?;
        let FlightData {
            meta,
            timeline,
            mut series,
            states,
            mut events,
            mut traffic,
        } = data;
        traffic.sort_by(|a, b| a.t.total_cmp(&b.t));
        events.retain(|event| event.origin == EventOrigin::Recorded);
        let mut computed = derive(&timeline, &mut series);
        if let Some(counts) = traffic::counts(&traffic, &timeline.t) {
            series.insert(Channel::TrafficCount, Series::F32(counts));
            computed.insert(Channel::TrafficCount);
        }

        // Those worked out from the positions and the height tremble on the ground too: they don't
        // tell whether the aircraft moves
        let from_positions = computed.contains(&Channel::Velocity(Axis::North));
        let told = |channel| {
            let trembles = channel == Channel::VerticalSpeed || from_positions;
            let speed = series.get(&channel);
            speed.filter(|_| !(trembles && computed.contains(&channel)))
        };
        let airborne = phases::airborne_segments(
            &timeline,
            phases::Sources {
                motors_on: states.get(&Channel::MotorsOn),
                on_ground: states.get(&Channel::OnGround),
                height: series.get(&Channel::HeightAboveTakeoff),
                horizontal_speed: told(Channel::HorizontalSpeed),
                vertical_speed: told(Channel::VerticalSpeed),
            },
        );
        if let Some(distance) = distance_to_takeoff(timeline.len(), &series, airborne.as_deref()) {
            let channel = Channel::Derived(Derived::DistanceToTakeoff);
            series.insert(channel, distance);
            computed.insert(channel);
        }
        let phases = phases::phases(
            &timeline,
            airborne.as_deref().unwrap_or_default(),
            states.get(&Channel::FlightMode),
        );
        let found = generated::events(&generated::Sources {
            timeline: &timeline,
            series: &series,
            states: &states,
            airborne: airborne.as_deref(),
            events: &events,
        });
        events.extend(found);
        for segment in airborne.iter().flatten() {
            events.push(Event {
                t: timeline.t[segment.start],
                kind: EventKind::Takeoff,
                severity: Severity::Info,
                message: None,
                value: None,
                count: 1,
                origin: EventOrigin::Derived,
            });
            // A log that ends in the air has no landing
            if segment.end < timeline.len() {
                events.push(Event {
                    t: timeline.t[segment.end],
                    kind: EventKind::Landing,
                    severity: Severity::Info,
                    message: None,
                    value: None,
                    count: 1,
                    origin: EventOrigin::Derived,
                });
            }
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t));

        let mut log = FlightLog {
            meta,
            timeline,
            series,
            computed,
            states,
            events,
            traffic,
            phases,
            summary: Summary::default(),
        };
        log.summary = summary::summary(&log, airborne.as_deref());
        Ok(log)
    }

    /// What the log recorded, without what the model adds: the data to build the flight again,
    /// or to write it
    pub fn data(&self) -> FlightData {
        let recorded = |(channel, _): &(&Channel, &Series)| !self.computed.contains(channel);
        let series = self.series.iter().filter(recorded);
        let events = self.events.iter();
        FlightData {
            meta: self.meta.clone(),
            timeline: self.timeline.clone(),
            series: series.map(|(c, s)| (*c, s.clone())).collect(),
            states: self.states.clone(),
            events: events
                .filter(|event| event.origin == EventOrigin::Recorded)
                .cloned()
                .collect(),
            traffic: self.traffic.clone(),
        }
    }

    /// The channels the flight has
    pub fn channels(&self) -> impl Iterator<Item = Channel> + '_ {
        let traffic = (!self.traffic.is_empty()).then_some(Channel::Traffic);
        let channels = self.series.keys().chain(self.states.keys());
        channels.copied().chain(traffic)
    }

    pub fn has(&self, channel: Channel) -> bool {
        match channel.info().kind {
            ChannelKind::Sampled => self.series.contains_key(&channel),
            ChannelKind::State => self.states.contains_key(&channel),
            ChannelKind::Records => channel == Channel::Traffic && !self.traffic.is_empty(),
        }
    }

    /// Whether a channel was worked out from the others, as the log doesn't have it
    pub fn is_computed(&self, channel: Channel) -> bool {
        self.computed.contains(&channel)
    }

    pub fn series(&self, channel: Channel) -> Option<&Series> {
        self.series.get(&channel)
    }

    /// The last report of the aircraft around at or before `t`, while it holds ([`TRAFFIC_HOLD`])
    pub fn traffic_at(&self, t: f64) -> Option<&TrafficReport> {
        traffic::report_at(&self.traffic, t)
    }

    pub fn states(&self, channel: Channel) -> Option<&States> {
        self.states.get(&channel)
    }

    /// The value of a sampled channel at a time, interpolated between the frames around it,
    /// except across a gap. None for a state channel or out of the log.
    pub fn value_at(&self, channel: Channel, t: f64) -> Option<f64> {
        self.interpolated(channel, t, false)
    }

    /// The value of a frame channel at a time, interpolated across the gaps of the log too: a
    /// guess there, for what is drawn where the log lost the aircraft
    pub fn value_guessed_at(&self, channel: Channel, t: f64) -> Option<f64> {
        self.interpolated(channel, t, true)
    }

    fn interpolated(&self, channel: Channel, t: f64, across_gaps: bool) -> Option<f64> {
        let series = self.series.get(&channel)?;
        let timeline = &self.timeline;
        let i = timeline.frame_at(t)?;
        let a = series.get(i);
        if i + 1 >= timeline.len() || (timeline.is_gap(i) && !across_gaps) {
            return (i + 1 < timeline.len() || t <= timeline.t[i]).then_some(a);
        }
        let b = series.get(i + 1);
        let span = timeline.t[i + 1] - timeline.t[i];
        if a.is_nan() || b.is_nan() || span <= 0.0 {
            return Some(a);
        }
        let f = (t - timeline.t[i]) / span;
        let value = if channel.info().wraps {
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

    /// The roll, pitch and yaw of the aircraft at a time, in degrees: between the frames around
    /// it, the shortest turn from one to the other, as through a flip, except across a gap.
    /// Each angle on its own where the log lacks one of them
    pub fn attitude_at(&self, t: f64) -> [Option<f64>; 3] {
        self.attitude(t, false)
    }

    /// The attitude at a time as [`FlightLog::attitude_at`], across the gaps of the log too
    pub fn attitude_guessed_at(&self, t: f64) -> [Option<f64>; 3] {
        self.attitude(t, true)
    }

    fn attitude(&self, t: f64, across_gaps: bool) -> [Option<f64>; 3] {
        let channels = [Angle::Roll, Angle::Pitch, Angle::Yaw].map(Channel::Attitude);
        let each = channels.map(|channel| self.interpolated(channel, t, across_gaps));
        let timeline = &self.timeline;
        let Some(i) = timeline.frame_at(t) else {
            return each;
        };
        if i + 1 >= timeline.len() || (timeline.is_gap(i) && !across_gaps) {
            return each;
        }
        let at = |frame: usize| -> Option<[f64; 3]> {
            let angles = channels.map(|channel| self.series.get(&channel).map(|s| s.get(frame)));
            match angles {
                [Some(roll), Some(pitch), Some(yaw)] => {
                    Some([roll, pitch, yaw]).filter(|a| a.iter().all(|v| v.is_finite()))
                }
                _ => None,
            }
        };
        let span = timeline.t[i + 1] - timeline.t[i];
        match (at(i), at(i + 1)) {
            (Some(a), Some(b)) if span > 0.0 => {
                let ratio = ((t - timeline.t[i]) / span).clamp(0.0, 1.0);
                rotation::between(a, b, ratio).map(Some)
            }
            _ => each,
        }
    }

    /// The value of a state channel at a time: the last change at or before it
    pub fn state_at(&self, channel: Channel, t: f64) -> Option<&StateValue> {
        self.states
            .get(&channel)?
            .at_frame(self.timeline.frame_at(t)?)
    }

    /// The first event after a time
    pub fn next_event_after(&self, t: f64, filter: EventFilter) -> Option<&Event> {
        let start = self.events.partition_point(|e| e.t <= t);
        self.events[start..].iter().find(|e| filter.matches(e))
    }

    /// The last event before a time
    pub fn previous_event_before(&self, t: f64, filter: EventFilter) -> Option<&Event> {
        let end = self.events.partition_point(|e| e.t < t);
        self.events[..end].iter().rev().find(|e| filter.matches(e))
    }

    /// The changes of a state channel after its first value: the time of each and the new value
    pub fn state_changes(&self, channel: Channel) -> impl Iterator<Item = (f64, &StateValue)> + '_ {
        let states = self.states.get(&channel);
        states
            .into_iter()
            .flat_map(|states| states.transitions.iter().skip(1))
            .filter_map(move |&(frame, value)| {
                let t = *self.timeline.t.get(frame as usize)?;
                Some((t, states?.values.get(value as usize)?))
            })
    }

    /// The first change of a state channel after a time
    pub fn next_state_change_after(&self, channel: Channel, t: f64) -> Option<(f64, &StateValue)> {
        self.state_changes(channel).find(|(at, _)| *at > t)
    }

    /// The last change of a state channel before a time
    pub fn previous_state_change_before(
        &self,
        channel: Channel,
        t: f64,
    ) -> Option<(f64, &StateValue)> {
        self.state_changes(channel)
            .take_while(|(at, _)| *at < t)
            .last()
    }

    /// The positions of the flight: the frames without position are left out
    pub fn track(&self) -> Vec<TrackPoint> {
        let (Some(latitude), Some(longitude)) = (
            self.series(Channel::Latitude),
            self.series(Channel::Longitude),
        ) else {
            return Vec::new();
        };
        let altitude = self.series(Channel::AltitudeMsl);
        (0..self.timeline.len())
            .filter_map(|frame| {
                let (lat, lon) = (latitude.get(frame), longitude.get(frame));
                (!lat.is_nan() && !lon.is_nan()).then(|| TrackPoint {
                    frame,
                    t: self.timeline.t[frame],
                    latitude: lat,
                    longitude: lon,
                    altitude: altitude.map(|a| a.get(frame)).filter(|a| !a.is_nan()),
                })
            })
            .collect()
    }

    /// The videos the camera recorded, from its recording state: one recording from before the
    /// log from its start, one not stopped to its end
    pub fn recordings(&self) -> Vec<Recording> {
        let t = &self.timeline.t;
        let Some(states) = self.states(Channel::CameraRecording) else {
            return Vec::new();
        };
        states
            .runs(t.len())
            .filter(|(_, _, value)| value.category == StateCategory::On)
            .filter_map(|(start, end, _)| {
                Some(Recording {
                    span: *t.get(start)?..*t.get(end).or(t.last())?,
                    started: start > 0,
                    stopped: end < t.len(),
                })
            })
            .collect()
    }

    /// Whether the camera records at a time
    pub fn recording_at(&self, t: f64) -> Option<Recording> {
        self.recordings()
            .into_iter()
            .find(|recording| recording.span.contains(&t))
    }

    /// The phase at a time
    pub fn phase_at(&self, t: f64) -> Option<Phase> {
        self.phases
            .iter()
            .find(|(range, _)| range.contains(&t))
            .or(self.phases.last().filter(|(range, _)| range.end == t))
            .map(|(_, phase)| *phase)
    }
}

/// How far the aircraft is from where it took off, for the logs without the distance to home nor
/// what gives it
fn distance_to_takeoff(
    frames: usize,
    series: &BTreeMap<Channel, Series>,
    airborne: Option<&[Range<usize>]>,
) -> Option<Series> {
    let channel = Channel::Derived(Derived::DistanceToTakeoff);
    if series.contains_key(&Channel::DistanceToHome) || series.contains_key(&channel) {
        return None;
    }
    let takeoff = summary::takeoff_position(&summary::positions(frames, series), airborne)?;
    let latitude = series.get(&Channel::Latitude)?;
    let longitude = series.get(&Channel::Longitude)?;
    let distance = |i| summary::meters_apart(takeoff, [latitude.get(i), longitude.get(i)]) as f32;
    Some(Series::F32((0..frames).map(distance).collect()))
}

/// Adds the channels the log doesn't have and the others tell, and returns which: a log that
/// records one keeps its own
fn derive(timeline: &Timeline, series: &mut BTreeMap<Channel, Series>) -> BTreeSet<Channel> {
    /// Meters per second under which the aircraft doesn't move, and has no direction of travel
    const STILL: f64 = 0.1;

    let frames = timeline.len();
    let mut computed = BTreeSet::new();
    let mut add = |series: &mut BTreeMap<Channel, Series>, channel: Channel, values: Vec<f32>| {
        let missing = !series.contains_key(&channel);
        if missing && values.iter().any(|value| !value.is_nan()) {
            series.insert(channel, Series::F32(values));
            computed.insert(channel);
        }
    };
    let get = |series: &BTreeMap<Channel, Series>, channel| series.get(&channel).cloned();
    let per_frame = |value: &dyn Fn(usize) -> f64| (0..frames).map(|i| value(i) as f32).collect();
    // The sum over time of a rate, by trapezoids: nothing across a gap nor beside a missing value
    let integral = |rate: &Series, per: f64| {
        let mut total = 0.0f64;
        let sum = |i: usize| {
            if i > 0 && !timeline.is_gap(i - 1) {
                let (a, b) = (rate.get(i - 1), rate.get(i));
                if !a.is_nan() && !b.is_nan() {
                    total += (a + b) / 2.0 * (timeline.t[i] - timeline.t[i - 1]) / per;
                }
            }
            total as f32
        };
        (0..frames).map(sum).collect::<Vec<f32>>()
    };

    let velocity = [Axis::North, Axis::East].map(Channel::Velocity);
    if let (Some(lat), Some(lon), false) = (
        get(series, Channel::Latitude),
        get(series, Channel::Longitude),
        velocity.iter().any(|channel| series.contains_key(channel)),
    ) {
        let rates = rates::rates(timeline, |i| [lat.get(i), lon.get(i)]);
        let degree = summary::meters_apart([0.0, 0.0], [1.0, 0.0]);
        let north = per_frame(&|i| rates[i][0] * degree);
        let east = per_frame(&|i| rates[i][1] * degree * lat.get(i).to_radians().cos());
        add(series, velocity[0], north);
        add(series, velocity[1], east);
    }
    if let (Some(height), false) = (
        get(series, Channel::HeightAboveTakeoff),
        series.contains_key(&Channel::VerticalSpeed),
    ) {
        let rates = rates::rates(timeline, |i| [height.get(i)]);
        add(series, Channel::VerticalSpeed, per_frame(&|i| rates[i][0]));
    }
    if let (Some(north), Some(east)) = (
        get(series, Channel::Velocity(Axis::North)),
        get(series, Channel::Velocity(Axis::East)),
    ) {
        let speed = per_frame(&|i| north.get(i).hypot(east.get(i)));
        add(series, Channel::HorizontalSpeed, speed);
        let direction = per_frame(&|i| {
            let (north, east) = (north.get(i), east.get(i));
            if north.hypot(east) < STILL {
                f64::NAN
            } else {
                east.atan2(north).to_degrees().rem_euclid(360.0)
            }
        });
        add(series, Channel::DirectionOfTravel, direction);
    }
    if let Some(speed) = get(series, Channel::HorizontalSpeed) {
        let latitude = get(series, Channel::Latitude);
        let longitude = get(series, Channel::Longitude);
        let positions = latitude.as_ref().zip(longitude.as_ref());
        let traveled = traveled::distance_traveled(timeline, &speed, positions);
        add(series, Channel::DistanceTraveled, traveled);
    }
    if let (Some(h), Some(v)) = (
        get(series, Channel::HorizontalSpeed),
        get(series, Channel::VerticalSpeed),
    ) {
        let speed = per_frame(&|i| h.get(i).hypot(v.get(i)));
        add(series, Channel::Derived(Derived::Speed3d), speed);
    }

    // Each battery: the whole one, and the packs that have cells
    let batteries: BTreeSet<BatteryId> = series
        .keys()
        .filter_map(|channel| match channel {
            Channel::Battery(id, _) => Some(*id),
            _ => None,
        })
        .collect();
    for id in batteries {
        let cells: Vec<Series> = series
            .iter()
            .filter(|(channel, _)| {
                matches!(channel, Channel::Battery(of, BatteryChannel::CellVoltage(_)) if *of == id)
            })
            .map(|(_, cell)| cell.clone())
            .collect();
        if cells.len() > 1 {
            let imbalance = per_frame(&|i| {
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
            });
            let channel = Channel::Battery(id, BatteryChannel::CellImbalance);
            add(series, channel, imbalance);
        }
    }

    let battery = |channel| Channel::Battery(BatteryId::Total, channel);
    if let (Some(voltage), Some(current)) = (
        get(series, battery(BatteryChannel::Voltage)),
        get(series, battery(BatteryChannel::Current)),
    ) {
        let power = per_frame(&|i| voltage.get(i) * current.get(i));
        add(series, Channel::Derived(Derived::BatteryPower), power);
    }
    if let Some(power) = get(series, Channel::Derived(Derived::BatteryPower)) {
        let energy = integral(&power, 3600.0);
        add(series, Channel::Derived(Derived::EnergyUsed), energy);
    }

    let distance = |series: &BTreeMap<Channel, Series>, latitude, longitude| {
        let aircraft = (
            get(series, Channel::Latitude)?,
            get(series, Channel::Longitude)?,
        );
        let other = (get(series, latitude)?, get(series, longitude)?);
        // NaN where either position is missing
        Some(per_frame(&|i| {
            let aircraft = [aircraft.0.get(i), aircraft.1.get(i)];
            summary::meters_apart(aircraft, [other.0.get(i), other.1.get(i)])
        }))
    };
    if let Some(distance) = distance(series, Channel::HomeLatitude, Channel::HomeLongitude) {
        add(series, Channel::DistanceToHome, distance);
    }
    if let Some(distance) = distance(series, Channel::PilotLatitude, Channel::PilotLongitude) {
        add(series, Channel::Derived(Derived::DistanceToPilot), distance);
    }

    if let Some(heading) = get(series, Channel::Attitude(Angle::Yaw)) {
        // Between the frames around each, the shortest way round; none across a gap
        let rate = per_frame(&|i| {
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
        add(series, Channel::Derived(Derived::YawRate), rate);
    }
    computed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flight of 60 s at 10 Hz: on the ground 10 s, in the air 40 s, on the ground 10 s
    fn flight() -> FlightLog {
        let frames = 600;
        let t: Vec<f64> = (0..frames).map(|i| i as f64 / 10.0).collect();
        let airborne = |i: usize| (100..500).contains(&i);
        let mut series = BTreeMap::new();
        let height: Vec<f32> = (0..frames)
            .map(|i| if airborne(i) { 30.0 } else { 0.0 })
            .collect();
        series.insert(Channel::HeightAboveTakeoff, Series::F32(height));
        series.insert(
            Channel::Attitude(Angle::Yaw),
            Series::F32(
                (0..frames)
                    .map(|i| if i % 2 == 0 { 350.0 } else { 10.0 })
                    .collect(),
            ),
        );
        series.insert(
            Channel::Latitude,
            Series::F64(
                (0..frames)
                    .map(|i| {
                        if i < 5 {
                            f64::NAN
                        } else {
                            48.0 + i as f64 * 1e-6
                        }
                    })
                    .collect(),
            ),
        );
        series.insert(Channel::Longitude, Series::F64(vec![2.0; frames]));
        let mut states = BTreeMap::new();
        states.insert(
            Channel::MotorsOn,
            States::from_frames((0..frames).map(|i| StateValue::bool((50..550).contains(&i)))),
        );
        states.insert(
            Channel::OnGround,
            States::from_frames((0..frames).map(|i| StateValue::bool(!airborne(i)))),
        );
        states.insert(
            Channel::FlightMode,
            States::from_frames((0..frames).map(|i| match i {
                ..300 => StateValue::new("GPS", StateCategory::Positioning),
                300..400 => StateValue::new("Waypoints", StateCategory::Automatic),
                _ => StateValue::new("GPS", StateCategory::Positioning),
            })),
        );
        FlightLog::new(FlightData {
            timeline: Timeline::new(None, t),
            series,
            states,
            events: vec![Event {
                t: 20.0,
                kind: EventKind::Photo,
                severity: Severity::Info,
                message: None,
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            }],
            ..FlightData::default()
        })
    }

    #[test]
    fn a_flight_built_again_from_its_own_data_is_the_same() {
        let log = flight();
        assert!(log.events.iter().any(|e| e.kind == EventKind::Takeoff));
        let again = FlightLog::try_new(log.data()).unwrap();
        // Their text: a missing value isn't equal to itself
        assert_eq!(format!("{:?}", again.series), format!("{:?}", log.series));
        assert_eq!(again.computed, log.computed);
        assert_eq!(again.events, log.events);
        assert_eq!(again.summary, log.summary);
    }

    #[test]
    fn what_a_later_version_wrote_is_read_with_its_unknown_parts_set_aside() {
        let event: Event = serde_json::from_str(
            r#"{"t": 1.5, "kind": "eclipse", "severity": "info", "value": 3.0, "unit": "g/m3", "moon": 1}"#,
        )
        .unwrap();
        assert_eq!(event.kind, EventKind::Unknown);
        assert_eq!(event.value, Some((Quantity::Other, 3.0)));
        assert_eq!((event.count, event.origin), (1, EventOrigin::Recorded));
        let value: StateValue =
            serde_json::from_str(r#"{"label": "Hover", "category": "hovering", "code": 7}"#)
                .unwrap();
        assert_eq!(value.category, StateCategory::Other);
        let meta: LogMeta =
            serde_json::from_str(r#"{"aircraft": {"model": "Mini"}, "pilot": "someone"}"#).unwrap();
        assert_eq!(meta.aircraft.model.as_deref(), Some("Mini"));
        assert_eq!(meta.batteries, []);
    }

    #[test]
    fn what_the_log_lacks_is_worked_out_and_what_it_has_is_kept() {
        let series = |values: [f32; 4]| Series::F32(values.to_vec());
        let cell = |cell| Channel::Battery(BatteryId::Pack(2), BatteryChannel::CellVoltage(cell));
        let mut data = FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0, 2.0, 3.0]),
            ..FlightData::default()
        };
        data.series.extend([
            (Channel::Velocity(Axis::North), series([0.0, 3.0, 0.0, 0.0])),
            (Channel::Velocity(Axis::East), series([0.0, 4.0, 2.0, 0.05])),
            (cell(1), series([3.91, 3.90, 3.90, f32::NAN])),
            (cell(2), series([3.95, f32::NAN, f32::NAN, f32::NAN])),
            (cell(3), series([3.88, 3.86, f32::NAN, f32::NAN])),
        ]);
        let flight = FlightLog::new(data.clone());
        let values = |channel| flight.series(channel).unwrap().iter().collect::<Vec<f64>>();

        assert_eq!(values(Channel::HorizontalSpeed)[..3], [0.0, 5.0, 2.0]);
        let direction = values(Channel::DirectionOfTravel);
        // Still: no direction
        assert!(direction[0].is_nan() && direction[3].is_nan());
        assert!((direction[1] - 53.13).abs() < 0.01 && direction[2] == 90.0);
        let traveled = values(Channel::DistanceTraveled);
        assert_eq!(&traveled[..3], [0.0, 2.5, 6.0]);
        // The highest cell less the lowest, of those measured: none with a single one
        let imbalance = values(Channel::Battery(
            BatteryId::Pack(2),
            BatteryChannel::CellImbalance,
        ));
        assert!((imbalance[0] - 0.07).abs() < 1e-6 && (imbalance[1] - 0.04).abs() < 1e-6);
        assert!(imbalance[2].is_nan() && imbalance[3].is_nan());
        assert!(flight.is_computed(Channel::HorizontalSpeed));
        // Built again from what was recorded: the same
        let recorded = flight.data().series;
        assert_eq!(format!("{recorded:?}"), format!("{:?}", data.series));

        // A log with its own speed keeps it
        let own = series([9.0; 4]);
        data.series.insert(Channel::HorizontalSpeed, own.clone());
        let flight = FlightLog::new(data);
        assert_eq!(flight.series(Channel::HorizontalSpeed), Some(&own));
        assert!(!flight.is_computed(Channel::HorizontalSpeed));
    }

    #[test]
    fn a_video_and_a_battery_warning_are_found_in_the_states() {
        let frames = |on: [bool; 5]| States::from_frames(on.map(StateValue::bool));
        let mut data = FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0, 2.0, 3.0, 4.0]),
            ..FlightData::default()
        };
        data.states.extend([
            // Recording from before the log, then a second video
            (
                Channel::CameraRecording,
                frames([true, false, false, true, true]),
            ),
            (
                Channel::Flag(Flag::LowBattery),
                frames([false, false, true, true, true]),
            ),
        ]);
        let flight = FlightLog::new(data);
        let found: Vec<(f64, EventKind)> = flight.events.iter().map(|e| (e.t, e.kind)).collect();
        assert_eq!(
            found,
            [
                (0.0, EventKind::VideoStart),
                (1.0, EventKind::VideoStop),
                (2.0, EventKind::LowBattery),
                (3.0, EventKind::VideoStart),
            ]
        );
        assert_eq!(flight.summary.videos, 2);
        assert!(flight.data().events.is_empty());
    }

    #[test]
    fn the_aircraft_around_are_a_channel_of_records() {
        let mut data = FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0]),
            ..FlightData::default()
        };
        let without = FlightLog::new(data.clone());
        assert!(!without.has(Channel::Traffic));
        assert_eq!(without.channels().count(), 0);

        data.traffic.push(TrafficReport {
            t: 0.5,
            records: Vec::new(),
        });
        let with = FlightLog::new(data.clone());
        assert!(with.has(Channel::Traffic));
        let channels: Vec<Channel> = with.channels().collect();
        assert_eq!(channels, [Channel::TrafficCount, Channel::Traffic]);

        // Its records aren't values
        data.series
            .insert(Channel::Traffic, Series::F32(vec![0.0; 2]));
        let error = FlightLog::try_new(data).unwrap_err();
        assert_eq!(error, FlightError::Kind("traffic".into()));
    }

    #[test]
    fn the_json_of_the_readme_is_read_and_written_the_same() {
        /// Without its nulls, which mean the same as nothing
        fn bare(value: serde_json::Value) -> serde_json::Value {
            use serde_json::Value;
            match value {
                Value::Object(fields) => fields
                    .into_iter()
                    .filter(|(_, value)| !value.is_null())
                    .map(|(name, value)| (name, bare(value)))
                    .collect(),
                Value::Array(items) => items.into_iter().map(bare).collect(),
                value => value,
            }
        }
        fn check<T: serde::de::DeserializeOwned + Serialize>(json: &str) {
            let read: T = serde_json::from_str(json).unwrap();
            let written = serde_json::to_value(&read).unwrap();
            assert_eq!(
                bare(written),
                serde_json::from_str::<serde_json::Value>(json).unwrap()
            );
        }
        let readme = include_str!("../README.md");
        let json: Vec<&str> = readme
            .split("```json\n")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .collect();
        let [event, state, traffic, meta] = json[..] else {
            panic!("{} examples in JSON", json.len());
        };
        check::<Event>(event);
        check::<StateValue>(state);
        check::<TrafficReport>(traffic);
        check::<LogMeta>(meta);
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let mut meta = LogMeta::default();
        meta.aircraft.serial = Some("1581F5".into());
        meta.batteries.push(BatteryInfo {
            id: BatteryId::Pack(2),
            serial: None,
            cell_count: Some(4),
            cycle_count: None,
            full_capacity: None,
            health: None,
            firmware: None,
        });
        meta.reported = Some(Reported {
            photos: Some(3),
            ..Reported::default()
        });
        let json = serde_json::to_string(&meta).unwrap();
        assert_eq!(serde_json::from_str::<LogMeta>(&json).unwrap(), meta);
        let events = flight().events;
        let json = serde_json::to_string(&events).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Event>>(&json).unwrap(), events);
    }

    #[test]
    fn air_time_counts_only_the_airborne_phase() {
        let log = flight();
        assert_eq!(log.summary.duration, 59.9);
        assert_eq!(log.summary.air_time, Some(40.0));
        assert_eq!(log.summary.takeoffs, Some(1));
        assert_eq!(log.summary.max_height, Some(30.0));
        assert_eq!(log.summary.photos, 1);
    }

    #[test]
    fn the_photos_are_those_the_app_counted_when_the_log_misses_some() {
        let photos = |reported: Option<u32>| {
            let mut data = FlightData {
                timeline: Timeline::new(None, vec![0.0, 1.0]),
                events: flight().events,
                ..FlightData::default()
            };
            data.events.retain(|e| e.kind == EventKind::Photo);
            data.meta.reported = Some(Reported {
                photos: reported,
                ..Reported::default()
            });
            FlightLog::new(data).summary.photos
        };
        assert_eq!(photos(None), 1);
        assert_eq!(photos(Some(0)), 1);
        assert_eq!(photos(Some(488)), 488);
    }

    #[test]
    fn takeoff_and_landing_are_events() {
        let log = flight();
        let kinds: Vec<EventKind> = log.events.iter().map(|e| e.kind).collect();
        // The flight goes into waypoints and back: changes of mode
        assert_eq!(
            kinds,
            [
                EventKind::Takeoff,
                EventKind::Photo,
                EventKind::FlightMode,
                EventKind::FlightMode,
                EventKind::Landing,
                EventKind::Farthest
            ]
        );
        assert_eq!(log.phase_at(30.0), Some(Phase::Flight));
        assert_eq!(log.phase_at(55.0), Some(Phase::Ground));
    }

    #[test]
    fn a_log_with_only_positions_and_heights_has_the_rest_computed() {
        // Still for 10 s, then to the south east and up for 20 s, then still for 10 s
        let moved = |i: usize| i.saturating_sub(10).min(20) as f64;
        let degree = summary::meters_apart([0.0, 0.0], [1.0, 0.0]);
        let mut data = FlightData {
            timeline: Timeline::new(None, (0..41).map(f64::from).collect()),
            ..FlightData::default()
        };
        let mut add = |channel, value: &dyn Fn(usize) -> f64| {
            let values = Series::F64((0..41).map(value).collect());
            data.series.insert(channel, values);
        };
        add(Channel::Latitude, &|i| moved(i) * -3.0 / degree);
        add(Channel::Longitude, &|i| moved(i) * 4.0 / degree);
        add(Channel::HeightAboveTakeoff, &|i| moved(i) * 2.0);

        let flight = FlightLog::new(data);
        let close = |channel, expected: f64| {
            let value = flight.value_at(channel, 20.0).unwrap();
            assert!((value - expected).abs() < 0.01, "{channel:?}: {value}");
            assert!(flight.is_computed(channel));
        };

        close(Channel::Velocity(Axis::North), -3.0);
        close(Channel::Velocity(Axis::East), 4.0);
        close(Channel::HorizontalSpeed, 5.0);
        close(Channel::VerticalSpeed, 2.0);
        close(Channel::DirectionOfTravel, 126.87);
        close(Channel::Derived(Derived::DistanceToTakeoff), 45.0);
        let farthest = flight.summary.max_distance_to_takeoff.unwrap();
        assert!((farthest - 95.0).abs() < 0.1, "{farthest}");
        let flown = flight.summary.distance_traveled.unwrap();
        assert!((flown - 100.0).abs() < 0.5, "{flown}");
        let mut messages = flight.events.iter().filter_map(|e| e.message.as_deref());
        assert!(messages.any(|message| message == "Farthest from takeoff: {}"));
        assert_eq!(flight.data().series.len(), 3);
    }

    #[test]
    fn the_distance_to_takeoff_is_left_out_with_the_one_to_home() {
        let mut data = flight().data();
        let distance = Series::F32(vec![1.0; data.timeline.len()]);
        data.series.insert(Channel::DistanceToHome, distance);

        let flight = FlightLog::new(data);

        assert!(!flight.has(Channel::Derived(Derived::DistanceToTakeoff)));
        assert_eq!(flight.summary.max_distance_to_takeoff, None);
    }

    #[test]
    fn takeoff_position_is_the_first_position_in_the_air() {
        let log = flight();
        let [lat, _] = log.summary.takeoff_position.unwrap();
        assert!((lat - (48.0 + 100.0 * 1e-6)).abs() < 1e-9);
    }

    #[test]
    fn track_leaves_out_the_frames_without_position() {
        let log = flight();
        let track = log.track();
        assert_eq!(track.len(), 595);
        assert_eq!(track[0].frame, 5);
        assert_eq!(track[0].t, 0.5);
        assert_eq!(track[0].altitude, None);
    }

    #[test]
    fn yaw_is_interpolated_the_short_way_round() {
        let log = flight();
        let yaw = log.value_at(Channel::Attitude(Angle::Yaw), 0.05).unwrap();
        assert!(
            (yaw - 0.0).abs() < 1e-6 || (yaw - 360.0).abs() < 1e-6,
            "{yaw}"
        );
        let height = log.value_at(Channel::HeightAboveTakeoff, 9.95).unwrap();
        assert!((height - 15.0).abs() < 1e-3, "{height}");
        assert_eq!(log.value_at(Channel::HeightAboveTakeoff, -1.0), None);
        assert_eq!(log.value_at(Channel::HeightAboveTakeoff, 100.0), None);
    }

    #[test]
    fn a_value_is_held_across_a_gap_and_guessed_on_demand() {
        // Four frames, a gap of ten seconds between the second and the third
        let mut series = BTreeMap::new();
        series.insert(
            Channel::HeightAboveTakeoff,
            Series::F32(vec![10.0, 10.0, 30.0, 30.0]),
        );
        series.insert(
            Channel::Attitude(Angle::Yaw),
            Series::F32(vec![350.0, 350.0, 30.0, 30.0]),
        );
        let log = FlightLog::new(FlightData {
            timeline: Timeline::new(None, vec![0.0, 0.1, 10.1, 10.2]),
            series,
            ..FlightData::default()
        });
        assert_eq!(log.value_at(Channel::HeightAboveTakeoff, 5.1), Some(10.0));
        let guessed = log.value_guessed_at(Channel::HeightAboveTakeoff, 5.1);
        assert!((guessed.unwrap() - 20.0).abs() < 1e-6, "{guessed:?}");
        // The short way round, through the north
        let yaw = log
            .value_guessed_at(Channel::Attitude(Angle::Yaw), 5.1)
            .unwrap();
        assert!((yaw - 10.0).abs() < 1e-6, "{yaw}");
    }

    #[test]
    fn events_are_found_from_a_time() {
        let log = flight();
        let next = log.next_event_after(10.0, EventFilter::Any).unwrap();
        assert_eq!(next.kind, EventKind::Photo);
        let previous = log
            .previous_event_before(20.0, EventFilter::Kind(EventKind::Takeoff))
            .unwrap();
        assert_eq!(previous.t, 10.0);
        assert!(log
            .next_event_after(50.0, EventFilter::Severity(Severity::Warning))
            .is_none());
    }

    #[test]
    fn state_changes_leave_out_the_first_value() {
        let log = flight();
        let changes: Vec<(f64, &str)> = log
            .state_changes(Channel::FlightMode)
            .map(|(t, value)| (t, value.label.as_str()))
            .collect();
        assert_eq!(changes, [(30.0, "Waypoints"), (40.0, "GPS")]);
        let next = log.next_state_change_after(Channel::FlightMode, 30.0);
        assert_eq!(next.map(|(t, _)| t), Some(40.0));
        let previous = log.previous_state_change_before(Channel::FlightMode, 30.0);
        assert_eq!(previous, None);
        assert_eq!(log.state_changes(Channel::GimbalMode).count(), 0);
    }

    #[test]
    fn the_videos_run_from_their_start_to_their_stop_or_the_log_s_ends() {
        // Recording from before the log, one video in the middle, one never stopped
        let recording = |i: u32| i < 5 || (20..30).contains(&i) || i >= 90;
        let log = FlightLog::new(FlightData {
            timeline: Timeline {
                start: None,
                t: (0..=100).map(f64::from).collect(),
                gaps: Vec::new(),
            },
            states: BTreeMap::from([(
                Channel::CameraRecording,
                States::from_frames((0..=100).map(|i| StateValue::bool(recording(i)))),
            )]),
            ..FlightData::default()
        });
        let recording = |span: Range<f64>, started, stopped| Recording {
            span,
            started,
            stopped,
        };
        assert_eq!(
            log.recordings(),
            vec![
                recording(0.0..5.0, false, true),
                recording(20.0..30.0, true, true),
                recording(90.0..100.0, true, false),
            ]
        );
        assert_eq!(
            log.recording_at(25.0),
            Some(recording(20.0..30.0, true, true))
        );
        assert_eq!(log.recording_at(50.0), None);
    }
}
