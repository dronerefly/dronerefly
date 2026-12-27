//! The flight model of the log viewer: what every panel, exporter and report reads, filled by the
//! importers of `dronerefly-import` and knowing no log format.
//!
//! Its structure follows the telemetry store of [Sam](https://github.com/tudsat-rocket/sam), the
//! ground station of TUDSaT (channels with typed access, sampled series and states), adapted to
//! logs that are complete when loaded: streams of records at their own times, states stored as
//! their changes, and phases and a summary computed once.
//!
//! It implements the Refly format, a flight for any language, which the site documents in
//! `website/src/content/docs/format`: every channel, the conventions, the rules of what is computed,
//! and its file.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

mod airframe;
pub mod alerts;
pub mod analyser;
pub mod analysis;
pub mod budget;
mod build;
pub mod cells;
mod channel;
mod data;
mod error;
mod frames;
mod generated;
pub mod json;
pub mod lenient;
mod log_kind;
mod media;
mod meta;
pub mod performance;
mod phases;
mod rates;
pub mod rotation;
mod rounding;
mod stream;
mod summary;
pub mod table;
mod timeline;
mod traffic;
mod traveled;
pub mod tuning;
pub mod typed;

pub use airframe::{Airframe, Elevon, Elevons, Rotor};
use build::Streams;
pub use channel::*;
pub use data::*;
pub use error::FlightError;
pub use frames::{
    Column, Frame, Frames, FramesOptions, OptionsError, Series, SeriesOptions, SeriesSet,
};
pub use log_kind::LogKind;
pub use media::{Media, MediaKind, MediaTime};
pub use meta::*;
pub use phases::Phase;
pub use stream::{Field, Records, Stream, StreamData};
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
#[derive(Debug, Clone)]
pub struct Flight {
    pub meta: LogMeta,
    /// Date and time of the flight's time 0, its first record; none in the logs without any date
    pub start: Option<Timestamp>,
    streams: Streams,
    /// The channels the log doesn't have, worked out from the others
    computed: BTreeSet<Channel>,
    /// Those of the stream `events`, sorted by time
    events: Vec<Event>,
    /// Those of the stream `traffic`, sorted by time
    traffic: Vec<TrafficReport>,
    /// Those of the stream `media`, sorted by time
    media: Vec<Media>,
    /// Seconds from time 0 to the last record
    end: f64,
    pub summary: Summary,
    /// The servos of a wing's elevons, found from how they move
    elevons: Option<Elevons>,
}

/// What an importer gives to build a flight
#[derive(Debug, Clone, Default)]
pub struct FlightData {
    pub meta: LogMeta,
    /// Date and time of the time 0 of the streams
    pub start: Option<Timestamp>,
    pub streams: Vec<Stream>,
}

/// A log whose channels share the times of its frames, as the logs of apps: a sampled stream
/// `frames`, a stream per state, and the streams of its events and traffic
#[derive(Debug, Clone, Default)]
pub struct FrameData {
    pub start: Option<Timestamp>,
    /// Seconds of each frame
    pub t: Vec<f64>,
    /// One value per frame each
    pub series: BTreeMap<Channel, Values>,
    pub states: BTreeMap<Channel, States>,
    pub events: Vec<Event>,
    pub traffic: Vec<TrafficReport>,
}

impl FlightData {
    /// The data of a log recorded as frames
    pub fn from_frames(meta: LogMeta, frames: FrameData) -> Self {
        let mut data = FlightData {
            meta,
            start: frames.start,
            streams: Vec::new(),
        };
        if !frames.t.is_empty() || !frames.series.is_empty() {
            data.streams
                .push(Stream::sampled("frames", frames.t, frames.series));
        }
        for (channel, states) in frames.states {
            data.push_state(channel, states);
        }
        data.push_events(frames.events);
        data.push_traffic(frames.traffic);
        data
    }

    /// Adds a state, unless it has no value
    pub fn push_state(&mut self, channel: Channel, states: States) {
        if !states.is_empty() {
            self.streams.push(Stream::state(channel, states));
        }
    }

    /// Adds the events, sorted by time, unless there are none
    pub fn push_events(&mut self, mut events: Vec<Event>) {
        if !events.is_empty() {
            events.sort_by(|a, b| a.t.total_cmp(&b.t));
            let records = Records::from_events(&events);
            self.streams.push(Stream::records(Channel::Events, records));
        }
    }

    /// Adds the traffic reports, sorted by time, unless there are none
    pub fn push_traffic(&mut self, mut reports: Vec<TrafficReport>) {
        if !reports.is_empty() {
            reports.sort_by(|a, b| a.t.total_cmp(&b.t));
            let records = Records::from_reports(&reports);
            self.streams
                .push(Stream::records(Channel::Traffic, records));
        }
    }

    /// Adds the images, sorted by time, unless there are none
    pub fn push_media(&mut self, mut media: Vec<Media>) {
        if !media.is_empty() {
            media.sort_by(|a, b| a.t.total_cmp(&b.t));
            let records = Records::from_media(&media);
            self.streams.push(Stream::records(Channel::Media, records));
        }
    }

    /// The stream of a channel
    pub fn stream(&self, channel: Channel) -> Option<&Stream> {
        self.streams
            .iter()
            .find(|stream| stream.channels().contains(&channel))
    }
}

/// A position of the flight
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TrackPoint {
    /// Index of the record in the stream of the position
    pub frame: usize,
    /// Seconds since the flight's time 0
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

impl Flight {
    /// Builds a flight: adds the derived channels, the phases with their takeoff and landing
    /// events, and the summary.
    ///
    /// Panics when the data doesn't hold together: see [`Flight::try_new`], for what comes from
    /// a file.
    pub fn new(data: FlightData) -> Self {
        Self::try_new(data).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Builds a flight, as [`Flight::new`], or tells what is wrong with its data. What is
    /// computed is left out of what is given, and found again as on the first time: the phase
    /// and the derived events.
    pub fn try_new(data: FlightData) -> Result<Self, FlightError> {
        error::check(&data)?;
        let FlightData {
            meta,
            mut start,
            mut streams,
        } = data;
        for stream in &mut streams {
            match &mut stream.data {
                StreamData::State { states, .. } => unique_labels(states),
                StreamData::Sampled { series, .. } => north_at_zero(series),
                StreamData::Records { .. } => {}
            }
        }
        // Time 0 is the first record
        let first = streams.iter().filter_map(|s| s.t().first().copied());
        let first = first.fold(f64::INFINITY, f64::min);
        let first = if first.is_finite() { first } else { 0.0 };
        if first != 0.0 {
            start = start.map(|start| start + seconds(first));
        }
        shift(&mut streams, -first);
        budget::thin(&mut streams, budget::BUDGET);
        let mut streams = Streams::new(streams);
        streams.remove(Channel::Phase);
        let mut events = streams
            .records(Channel::Events)
            .map(Records::events)
            .unwrap_or_default();
        events.retain(|event| event.origin == EventOrigin::Recorded);
        let traffic: Vec<TrafficReport> = streams
            .records(Channel::Traffic)
            .map(Records::reports)
            .unwrap_or_default();
        let media = streams
            .records(Channel::Media)
            .map(Records::media)
            .unwrap_or_default();

        let mut computed = build::derive(&mut streams);

        // Those worked out from the positions and the height tremble on the ground too: they don't
        // tell whether the aircraft moves
        let main = streams.main();
        let from_positions = computed.contains(&Channel::Velocity(Axis::North));
        let airborne = main.and_then(|s| {
            let told = |channel| {
                let trembles = channel == Channel::VerticalSpeed || from_positions;
                let speed = streams.on(s, channel);
                speed.filter(|_| !(trembles && computed.contains(&channel)))
            };
            let height = streams.on(s, Channel::HeightAboveTakeoff);
            let (horizontal, vertical) =
                (told(Channel::HorizontalSpeed), told(Channel::VerticalSpeed));
            let timeline = streams.timeline(s);
            let segments = phases::airborne_segments(
                timeline,
                phases::Sources {
                    motors_on: streams.states(Channel::MotorsOn),
                    on_ground: streams.states(Channel::OnGround),
                    height: height.as_deref(),
                    horizontal_speed: horizontal.as_deref(),
                    vertical_speed: vertical.as_deref(),
                },
            )?;
            Some((phases::spans(timeline, &segments), segments))
        });
        if let Some(main) = main {
            let segments = airborne.as_ref().map(|(_, segments)| segments.as_slice());
            let phases = phases::phases(
                streams.timeline(main),
                segments.unwrap_or_default(),
                streams.states(Channel::FlightMode),
            );
            streams.push(Stream::state(Channel::Phase, phases));
            computed.insert(Channel::Phase);
        }
        let airborne = airborne.map(|(spans, _)| spans);
        if let Some(s) = distance_to_takeoff(&streams, airborne.as_deref()) {
            let (stream, distance) = s;
            let channel = Channel::Derived(Derived::DistanceToTakeoff);
            streams.insert(stream, channel, distance);
            computed.insert(channel);
        }
        let end = streams.end();
        let found = generated::events(&generated::Sources {
            streams: &streams,
            airborne: airborne.as_deref(),
            events: &events,
            media: &media,
            end,
            app: meta.source.recorded_by == Some(RecordedBy::App),
        });
        events.extend(found);
        for segment in airborne.iter().flatten() {
            let mut push = |t, kind| {
                events.push(Event {
                    t,
                    kind,
                    severity: Severity::Info,
                    message: None,
                    value: None,
                    count: 1,
                    origin: EventOrigin::Derived,
                })
            };
            push(segment.span.start, EventKind::Takeoff);
            // A log that ends in the air has no landing
            if segment.landed {
                push(segment.span.end, EventKind::Landing);
            }
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t));
        streams.remove(Channel::Events);
        if !events.is_empty() {
            let records = Records::from_events(&events);
            streams.push(Stream::records(Channel::Events, records));
        }

        let mut log = Flight {
            meta,
            start,
            streams,
            computed,
            events,
            traffic,
            media,
            end,
            summary: Summary::default(),
            elevons: None,
        };
        log.summary = summary::summary(&log, airborne.as_deref());
        log.elevons = airframe::elevons(&log);
        Ok(log)
    }

    /// What the log recorded, without what the model adds: the data to build the flight again,
    /// or to write it
    pub fn data(&self) -> FlightData {
        let mut streams = self.streams.clone();
        for &channel in &self.computed {
            streams.remove(channel);
        }
        streams.remove(Channel::Events);
        let mut data = FlightData {
            meta: self.meta.clone(),
            start: self.start,
            streams: streams.streams,
        };
        let recorded = self
            .events
            .iter()
            .filter(|e| e.origin == EventOrigin::Recorded);
        data.push_events(recorded.cloned().collect());
        data
    }

    /// The streams of the flight, those of what is computed included
    pub fn streams(&self) -> &[Stream] {
        &self.streams.streams
    }

    /// The stream of a channel
    pub fn stream(&self, channel: Channel) -> Option<&Stream> {
        self.streams.stream(channel)
    }

    /// The channels the flight has, those computed included
    pub fn channels(&self) -> impl Iterator<Item = Channel> + '_ {
        self.streams.index.keys().copied()
    }

    /// A channel by its id, as in a flight file: one of the flight, its own ones included, or one
    /// of the format it doesn't have
    pub fn channel(&self, id: &str) -> Option<Channel> {
        let own = self.channels().find(|channel| channel.id() == id);
        own.or_else(|| Channel::from_id(id))
    }

    pub fn has(&self, channel: Channel) -> bool {
        self.streams.has(channel)
    }

    /// Whether a channel was worked out from the others, as the log doesn't have it
    pub fn is_computed(&self, channel: Channel) -> bool {
        self.computed.contains(&channel)
    }

    /// The channels worked out from the others
    pub fn computed(&self) -> &BTreeSet<Channel> {
        &self.computed
    }

    /// The values of a sampled channel, one per record of its stream
    pub fn values(&self, channel: Channel) -> Option<&Values> {
        self.streams.values(channel)
    }

    /// The times and the values of a sampled channel
    pub fn sampled(&self, channel: Channel) -> Option<(&Timeline, &Values)> {
        self.streams.sampled(channel)
    }

    /// The times and the gaps of the stream of a sampled channel
    pub fn timeline(&self, channel: Channel) -> Option<&Timeline> {
        self.sampled(channel).map(|(timeline, _)| timeline)
    }

    /// The times of the sampled stream that frames the flight: that of the height, else the
    /// position's, else the one with the most records
    pub fn main_timeline(&self) -> Option<&Timeline> {
        Some(self.streams.timeline(self.streams.main()?))
    }

    pub fn states(&self, channel: Channel) -> Option<&States> {
        self.streams.states(channel)
    }

    /// The records of a records channel
    pub fn records(&self, channel: Channel) -> Option<&Records> {
        self.streams.records(channel)
    }

    /// What happened at instants, sorted by time: the events of the log and those found in it
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The records of [`Channel::Traffic`]: the aircraft around, as the drone received them,
    /// sorted by time
    pub fn traffic(&self) -> &[TrafficReport] {
        &self.traffic
    }

    /// The records of [`Channel::Media`]: the images the log holds, sorted by time
    pub fn media(&self) -> &[Media] {
        &self.media
    }

    /// Takes the images out, and their events, as a log without any
    pub fn leave_out_media(&mut self) {
        self.media.clear();
        self.streams.remove(Channel::Media);
        self.events.retain(|e| e.kind != EventKind::Snapshot);
        self.streams.remove(Channel::Events);
        if !self.events.is_empty() {
            let records = Records::from_events(&self.events);
            self.streams.push(Stream::records(Channel::Events, records));
        }
    }

    /// Seconds from time 0, the first record, to the last
    pub fn end(&self) -> f64 {
        self.end
    }

    /// Date and time of a time of the flight
    pub fn date_time(&self, t: f64) -> Option<Timestamp> {
        self.start?.checked_add(seconds(t)).ok()
    }

    /// The last report of the aircraft around at or before `t`, while it holds ([`TRAFFIC_HOLD`])
    pub fn traffic_at(&self, t: f64) -> Option<&TrafficReport> {
        traffic::report_at(&self.traffic, t)
    }

    /// The value of a sampled channel at a time, interpolated between the records around it,
    /// except across a gap. None for a state channel or out of its stream.
    pub fn value_at(&self, channel: Channel, t: f64) -> Option<f64> {
        let (timeline, series) = self.sampled(channel)?;
        build::interpolate(timeline, series, channel.info().wraps, t, false)
    }

    /// The value of a sampled channel at a time, interpolated across the gaps of its stream too: a
    /// guess there, for what is drawn where the log lost the aircraft
    pub fn value_guessed_at(&self, channel: Channel, t: f64) -> Option<f64> {
        let (timeline, series) = self.sampled(channel)?;
        build::interpolate(timeline, series, channel.info().wraps, t, true)
    }

    /// The roll, pitch and yaw of the aircraft at a time, in degrees: between the records around
    /// it, the shortest turn from one to the other, as through a flip, except across a gap.
    /// Each angle on its own where the log lacks one of them. Before the first record of an angle,
    /// often a moment after the start of the log, its first value: [`Flight::value_at`] tells
    /// what the log has
    pub fn attitude_at(&self, t: f64) -> [Option<f64>; 3] {
        self.attitude(t, false)
    }

    /// The attitude at a time as [`Flight::attitude_at`], across the gaps of the log too
    pub fn attitude_guessed_at(&self, t: f64) -> [Option<f64>; 3] {
        self.attitude(t, true)
    }

    fn attitude(&self, t: f64, across_gaps: bool) -> [Option<f64>; 3] {
        let channels = [Angle::Roll, Angle::Pitch, Angle::Yaw].map(Channel::Attitude);
        let each = channels.map(|channel| {
            let (timeline, values) = self.sampled(channel)?;
            let first = (0..timeline.len()).find(|&i| values.get(i).is_finite())?;
            let t = t.max(timeline.t[first]);
            match across_gaps {
                false => self.value_at(channel, t),
                true => self.value_guessed_at(channel, t),
            }
        });
        // The three turn together, in one stream
        let Some(timeline) = self.timeline(channels[0]) else {
            return each;
        };
        let Some(i) = timeline.frame_at(t) else {
            return each;
        };
        if i + 1 >= timeline.len() || (timeline.is_gap(i) && !across_gaps) {
            return each;
        }
        let at = |frame: usize| -> Option<[f64; 3]> {
            let angles = channels.map(|channel| self.values(channel).map(|s| s.get(frame)));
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

    /// The values of a sampled channel at the records of the stream of another: its own, or
    /// interpolated at those times, except across a gap
    pub fn values_on(&self, channel: Channel, beside: Channel) -> Option<Cow<'_, Values>> {
        self.streams.on(self.streams.stream_of(beside)?, channel)
    }

    /// Adds a sampled channel worked out from the others out of the model, such as the ground
    /// under the aircraft, at the records of the stream of `beside`. False, and nothing added,
    /// when the flight has it, when `beside` isn't sampled or the values aren't one per record
    pub fn add_computed(&mut self, beside: Channel, channel: Channel, values: Values) -> bool {
        let Some(stream) = self.streams.stream_of(beside) else {
            return false;
        };
        let fits = values.len() == self.streams.timeline(stream).len();
        if self.has(channel) || !fits || channel.info().kind != ChannelKind::Sampled {
            return false;
        }
        self.streams.insert(stream, channel, values);
        self.computed.insert(channel);
        true
    }

    /// The value of a state channel at a time: the last change at or before it
    pub fn state_at(&self, channel: Channel, t: f64) -> Option<&StateValue> {
        self.states(channel)?.at(t)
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
        let states = self.states(channel);
        states.into_iter().flat_map(|states| {
            let changes = states.t.iter().zip(&states.changes).skip(1);
            changes.filter_map(|(&t, &value)| Some((t, states.values.get(usize::from(value))?)))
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

    /// The positions of the flight: the records of the position's stream, those without position
    /// left out
    pub fn track(&self) -> Vec<TrackPoint> {
        let Some(s) = self.streams.stream_of(Channel::Latitude) else {
            return Vec::new();
        };
        let (Some(latitude), Some(longitude)) = (
            self.streams.on(s, Channel::Latitude),
            self.streams.on(s, Channel::Longitude),
        ) else {
            return Vec::new();
        };
        let altitude = self.streams.on(s, Channel::AltitudeMsl);
        let t = &self.streams.timeline(s).t;
        (0..t.len())
            .filter_map(|frame| {
                let (lat, lon) = (latitude.get(frame), longitude.get(frame));
                (!lat.is_nan() && !lon.is_nan()).then(|| TrackPoint {
                    frame,
                    t: t[frame],
                    latitude: lat,
                    longitude: lon,
                    altitude: altitude
                        .as_ref()
                        .map(|a| a.get(frame))
                        .filter(|a| !a.is_nan()),
                })
            })
            .collect()
    }

    /// The videos the camera recorded, from its recording state: one recording from before the
    /// log from its start, one not stopped to its end
    pub fn recordings(&self) -> Vec<Recording> {
        let Some(states) = self.states(Channel::CameraRecording) else {
            return Vec::new();
        };
        let runs = states.runs(self.end).enumerate();
        runs.filter(|(_, (_, _, value))| value.category == StateCategory::On)
            .map(|(i, (start, end, _))| Recording {
                span: start..end,
                started: start > 0.0,
                stopped: i + 1 < states.len(),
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
        self.state_at(Channel::Phase, t).map(Phase::of)
    }
}

fn seconds(t: f64) -> SignedDuration {
    SignedDuration::from_micros((t * 1e6).round() as i64)
}

/// Moves the times of all the streams
/// Shifts the times, and keeps them to the microsecond, as the flight file does: a flight read
/// from its file is the one written
fn shift(streams: &mut [Stream], by: f64) {
    let time = |t: f64| ((t + by) * 1e6).round() / 1e6;
    for stream in streams {
        let t = match &mut stream.data {
            StreamData::Sampled { timeline, .. } => {
                *timeline = Timeline::new(timeline.t.iter().map(|&t| time(t)).collect());
                continue;
            }
            StreamData::State { states, .. } => &mut states.t,
            StreamData::Records { records, .. } => &mut records.t,
        };
        t.iter_mut().for_each(|t| *t = time(*t));
    }
}

/// North is 0°, never 360°: a heading just under it can reach it once kept in fewer digits
fn north_at_zero(series: &mut BTreeMap<Channel, Values>) {
    for (_, values) in series.iter_mut().filter(|(c, _)| c.info().wraps) {
        match values {
            Values::F32(values) => values
                .iter_mut()
                .filter(|v| **v == 360.0)
                .for_each(|v| *v = 0.0),
            Values::F64(values) => values
                .iter_mut()
                .filter(|v| **v == 360.0)
                .for_each(|v| *v = 0.0),
        }
    }
}

/// Labels told apart: two values of the same label take their code, or else their number
fn unique_labels(states: &mut States) {
    let labels: Vec<String> = states.values.iter().map(|v| v.label.clone()).collect();
    for (i, value) in states.values.iter_mut().enumerate() {
        if labels.iter().filter(|label| **label == labels[i]).count() > 1 {
            let mark = value.code.unwrap_or((i + 1) as i64);
            value.label = format!("{} ({mark})", labels[i]);
        }
    }
}

/// How far the aircraft is from where it took off, for the logs without the distance to home nor
/// what gives it: in the stream of the position
fn distance_to_takeoff(
    streams: &Streams,
    airborne: Option<&[phases::Airborne]>,
) -> Option<(usize, Values)> {
    let channel = Channel::Derived(Derived::DistanceToTakeoff);
    if streams.has(Channel::DistanceToHome) || streams.has(channel) {
        return None;
    }
    let takeoff = summary::takeoff_position(&summary::positions(streams), airborne)?;
    let s = streams.stream_of(Channel::Latitude)?;
    let latitude = streams.on(s, Channel::Latitude)?;
    let longitude = streams.on(s, Channel::Longitude)?;
    let distance = |i| summary::meters_apart(takeoff, [latitude.get(i), longitude.get(i)]) as f32;
    let frames = streams.timeline(s).len();
    Some((s, Values::F32((0..frames).map(distance).collect())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sampled channels a flight was given, as their text: a missing value isn't equal to
    /// itself
    fn recorded(data: &FlightData) -> String {
        let sampled = data.streams.iter().filter_map(|s| s.series());
        format!("{:?}", sampled.collect::<Vec<_>>())
    }

    fn frames(t: Vec<f64>) -> FrameData {
        FrameData {
            t,
            ..FrameData::default()
        }
    }

    fn build(frames: FrameData) -> Flight {
        Flight::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    /// A flight of 60 s at 10 Hz: on the ground 10 s, in the air 40 s, on the ground 10 s
    fn flight() -> Flight {
        let frames = 600;
        let t: Vec<f64> = (0..frames).map(|i| i as f64 / 10.0).collect();
        let airborne = |i: usize| (100..500).contains(&i);
        let mut series = BTreeMap::new();
        let height: Vec<f32> = (0..frames)
            .map(|i| if airborne(i) { 30.0 } else { 0.0 })
            .collect();
        series.insert(Channel::HeightAboveTakeoff, Values::F32(height));
        series.insert(
            Channel::Attitude(Angle::Yaw),
            Values::F32(
                (0..frames)
                    .map(|i| if i % 2 == 0 { 350.0 } else { 10.0 })
                    .collect(),
            ),
        );
        series.insert(
            Channel::Latitude,
            Values::F64(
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
        series.insert(Channel::Longitude, Values::F64(vec![2.0; frames]));
        let mut states = BTreeMap::new();
        states.insert(
            Channel::MotorsOn,
            States::from_frames(
                &t,
                (0..frames).map(|i| StateValue::bool((50..550).contains(&i))),
            ),
        );
        states.insert(
            Channel::OnGround,
            States::from_frames(&t, (0..frames).map(|i| StateValue::bool(!airborne(i)))),
        );
        states.insert(
            Channel::FlightMode,
            States::from_frames(
                &t,
                (0..frames).map(|i| match i {
                    ..300 => StateValue::new("GPS", StateCategory::Positioning),
                    300..400 => StateValue::new("Waypoints", StateCategory::Automatic),
                    _ => StateValue::new("GPS", StateCategory::Positioning),
                }),
            ),
        );
        build(FrameData {
            t,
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
            ..FrameData::default()
        })
    }

    #[test]
    fn a_flight_built_again_from_its_own_data_is_the_same() {
        let log = flight();
        assert!(log.events().iter().any(|e| e.kind == EventKind::Takeoff));
        let again = Flight::try_new(log.data()).unwrap();
        // Their text: a missing value isn't equal to itself
        assert_eq!(
            format!("{:?}", again.streams()),
            format!("{:?}", log.streams())
        );
        assert_eq!(again.computed, log.computed);
        assert_eq!(again.events, log.events);
        assert_eq!(again.summary, log.summary);
        // Not the phase, nor the derived events
        let data = log.data();
        assert!(data.stream(Channel::Phase).is_none());
        let events = data.stream(Channel::Events).unwrap();
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn the_phase_is_a_computed_state() {
        let log = flight();
        assert!(log.is_computed(Channel::Phase));
        let changes: Vec<(f64, &str)> = log
            .state_changes(Channel::Phase)
            .map(|(t, value)| (t, value.label.as_str()))
            .collect();
        assert_eq!(changes, [(10.0, "Flight"), (50.0, "Ground")]);
    }

    #[test]
    fn time_0_is_the_first_record_of_any_stream() {
        let start = "2026-12-19T10:00:00Z".parse().unwrap();
        let mut data = FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                start: Some(start),
                t: vec![2.0, 3.0],
                series: BTreeMap::from([(Channel::WindSpeed, Values::F32(vec![1.0, 2.0]))]),
                ..FrameData::default()
            },
        );
        let mode =
            States::from_frames(&[1.5], [StateValue::new("GPS", StateCategory::Positioning)]);
        data.push_state(Channel::FlightMode, mode);
        let log = Flight::new(data);
        assert_eq!(log.timeline(Channel::WindSpeed).unwrap().t, [0.5, 1.5]);
        assert_eq!(log.end(), 1.5);
        assert_eq!(log.summary.duration, 1.5);
        let start = log.start.unwrap().to_string();
        assert_eq!(start, "2026-12-19T10:00:01.5Z");
    }

    #[test]
    fn values_of_streams_at_their_own_rates_are_read_at_their_own_times() {
        // Heights 10 times a second, the battery once
        let mut data = FlightData::default();
        let height = Values::F32((0..=20).map(|i| i as f32).collect());
        let heights = (0..=20).map(|i| f64::from(i) / 10.0).collect();
        data.streams.push(Stream::sampled(
            "position",
            heights,
            BTreeMap::from([(Channel::HeightAboveTakeoff, height)]),
        ));
        let battery = |channel| Channel::Battery(BatteryId::Total, channel);
        data.streams.push(Stream::sampled(
            "battery",
            vec![0.0, 1.0, 2.0],
            BTreeMap::from([
                (
                    battery(BatteryChannel::Voltage),
                    Values::F32(vec![16.0, 15.0, 14.0]),
                ),
                (
                    battery(BatteryChannel::Current),
                    Values::F32(vec![10.0, 10.0, 10.0]),
                ),
            ]),
        ));
        let log = Flight::new(data);
        let height = log.value_at(Channel::HeightAboveTakeoff, 0.35).unwrap();
        assert!((height - 3.5).abs() < 1e-9);
        assert_eq!(
            log.value_at(battery(BatteryChannel::Voltage), 0.5),
            Some(15.5)
        );
        // Computed in the stream of its inputs
        let power = Channel::Derived(Derived::BatteryPower);
        assert_eq!(log.stream(power).unwrap().name, "battery");
        assert_eq!(log.values(power).unwrap().len(), 3);
        let speed = log.stream(Channel::VerticalSpeed).unwrap();
        assert_eq!(speed.name, "position");
    }

    #[test]
    fn labels_shared_by_values_are_told_apart() {
        let t = [0.0, 1.0];
        let sport = |code| StateValue::new("Sport", StateCategory::Sport).with_code(code);
        let mut data = FlightData::default();
        data.push_state(
            Channel::FlightMode,
            States::from_frames(&t, [sport(31), sport(5)]),
        );
        let log = Flight::new(data);
        let labels: Vec<&str> = log
            .states(Channel::FlightMode)
            .unwrap()
            .values
            .iter()
            .map(|v| v.label.as_str())
            .collect();
        assert_eq!(labels, ["Sport (31)", "Sport (5)"]);
    }

    #[test]
    fn a_gap_is_a_signal_lost_only_in_the_log_of_an_app() {
        // In the air all along, a gap of 10 s
        let t: Vec<f64> = (0..20)
            .map(f64::from)
            .chain((30..50).map(f64::from))
            .collect();
        let lost = |recorded_by| {
            let mut meta = LogMeta::default();
            meta.source.recorded_by = recorded_by;
            let on_ground = States::from_frames(&t, t.iter().map(|_| StateValue::bool(false)));
            let frames = FrameData {
                t: t.clone(),
                states: BTreeMap::from([(Channel::OnGround, on_ground)]),
                ..FrameData::default()
            };
            let log = Flight::new(FlightData::from_frames(meta, frames));
            let events = log.events().iter();
            events.filter(|e| e.kind == EventKind::SignalLost).count()
        };
        assert_eq!(lost(Some(RecordedBy::App)), 1);
        assert_eq!(lost(Some(RecordedBy::Aircraft)), 0);
        assert_eq!(lost(None), 0);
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
        let series = |values: [f32; 4]| Values::F32(values.to_vec());
        let cell = |cell| Channel::Battery(BatteryId::Pack(2), BatteryChannel::CellVoltage(cell));
        let mut data = frames(vec![0.0, 1.0, 2.0, 3.0]);
        data.series.extend([
            (Channel::Velocity(Axis::North), series([0.0, 3.0, 0.0, 0.0])),
            (Channel::Velocity(Axis::East), series([0.0, 4.0, 2.0, 0.05])),
            (cell(1), series([3.91, 3.90, 3.90, f32::NAN])),
            (cell(2), series([3.95, f32::NAN, f32::NAN, f32::NAN])),
            (cell(3), series([3.88, 3.86, f32::NAN, f32::NAN])),
        ]);
        let flight = build(data.clone());
        let values = |channel| flight.values(channel).unwrap().iter().collect::<Vec<f64>>();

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
        assert_eq!(recorded(&flight.data()), format!("{:?}", [&data.series]));

        // A log with its own speed keeps it
        let own = series([9.0; 4]);
        data.series.insert(Channel::HorizontalSpeed, own.clone());
        let flight = build(data);
        assert_eq!(flight.values(Channel::HorizontalSpeed), Some(&own));
        assert!(!flight.is_computed(Channel::HorizontalSpeed));
    }

    #[test]
    fn a_video_and_a_battery_warning_are_found_in_the_states() {
        let t = vec![0.0, 1.0, 2.0, 3.0, 4.0];
        let frames = |on: [bool; 5]| States::from_frames(&t, on.map(StateValue::bool));
        let mut data = super::tests::frames(t.clone());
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
        let flight = build(data);
        let found: Vec<(f64, EventKind)> = flight.events().iter().map(|e| (e.t, e.kind)).collect();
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
        assert!(flight.data().stream(Channel::Events).is_none());
    }

    #[test]
    fn the_aircraft_around_are_a_channel_of_records() {
        let mut data = frames(vec![0.0, 1.0]);
        let without = build(data.clone());
        assert!(!without.has(Channel::Traffic));
        assert_eq!(without.channels().collect::<Vec<_>>(), [Channel::Phase]);

        data.traffic.push(TrafficReport {
            t: 0.5,
            records: Vec::new(),
        });
        let with = build(data.clone());
        assert!(with.has(Channel::Traffic));
        assert_eq!(with.stream(Channel::Traffic).unwrap().name, "traffic");
        assert_eq!(with.traffic().len(), 1);

        // Its records aren't values
        data.series
            .insert(Channel::Traffic, Values::F32(vec![0.0; 2]));
        let error = Flight::try_new(FlightData::from_frames(LogMeta::default(), data));
        assert_eq!(error.unwrap_err(), FlightError::Kind("traffic".into()));
    }

    #[test]
    fn the_json_of_the_format_is_read_and_written_the_same() {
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
        check::<Event>(
            r#"{
  "t": 412.3,
  "kind": "farthest",
  "severity": "info",
  "message": "Farthest from home: {}, battery at 54%",
  "value": 1830.5,
  "unit": "m",
  "count": 1,
  "origin": "derived"
}"#,
        );
        check::<StateValue>(r#"{ "label": "Sport", "category": "sport", "code": 31 }"#);
        check::<TrafficReport>(
            r#"{
  "t": 95.0,
  "records": [
    {
      "id": "3944ef",
      "id_type": "icao",
      "source": "adsb",
      "latitude": 48.8566,
      "longitude": 2.3522,
      "height_above_drone": 420.0,
      "altitude_msl": 610.0,
      "heading": 274.0,
      "horizontal_speed": 71.5,
      "distance": 5200.0,
      "severity": "info"
    }
  ]
}"#,
        );
        check::<LogMeta>(
            r#"{
  "source": { "format": "ACME flight log", "format_version": "3", "importer": "acme-import 1.2.0" },
  "aircraft": { "name": "Blue one", "manufacturer": "ACME", "model": "Falcon 2", "serial": "AC20419", "firmware": "1.0.4" },
  "remote": { "model": "RC 2", "serial": "R7731", "firmware": "1.1" },
  "cameras": [{ "model": "Wide", "firmware": "2.1" }],
  "gimbals": [{ "firmware": "2.1" }],
  "batteries": [
    { "pack": 1, "serial": "B0417", "cell_count": 6, "cycle_count": 38, "full_capacity": 5870, "health": 97 }
  ],
  "app": { "name": "ACME Pilot", "platform": "Android", "version": "5.2" },
  "address": "Annecy, France",
  "utc_offset": 7200,
  "reported": { "duration": 1260.0, "photos": 12 }
}"#,
        );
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
            let mut data = FrameData {
                events: flight().events,
                ..frames(vec![0.0, 1.0])
            };
            data.events.retain(|e| e.kind == EventKind::Photo);
            let meta = LogMeta {
                reported: Some(Reported {
                    photos: reported,
                    ..Reported::default()
                }),
                ..LogMeta::default()
            };
            Flight::new(FlightData::from_frames(meta, data))
                .summary
                .photos
        };
        assert_eq!(photos(None), 1);
        assert_eq!(photos(Some(0)), 1);
        assert_eq!(photos(Some(488)), 488);
    }

    #[test]
    fn an_image_is_an_event_when_its_time_is_known() {
        let image = |t: f64, time: MediaTime| Media {
            t,
            time,
            kind: MediaKind::Snapshot,
            mime: "image/jpeg".into(),
            width: None,
            height: None,
            latitude: None,
            longitude: None,
            data: [1].into(),
        };
        let mut data = FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 100.0],
                series: [(Channel::HorizontalSpeed, Values::F32(vec![0.0; 2]))].into(),
                ..FrameData::default()
            },
        );
        data.push_media(vec![
            image(10.0, MediaTime::Taken),
            image(100.0, MediaTime::Written),
        ]);
        let snapshots = |log: &Flight| -> Vec<f64> {
            let events = log.events().iter();
            let snapshots = events.filter(|e| e.kind == EventKind::Snapshot);
            snapshots.map(|e| e.t).collect()
        };
        let mut log = Flight::new(data);
        assert_eq!(snapshots(&log), [10.0]);
        // No photo of the camera, and found again rather than twice
        assert_eq!(log.summary.photos, 0);
        assert_eq!(snapshots(&Flight::new(log.data())), [10.0]);
        log.leave_out_media();
        assert!(snapshots(&log).is_empty());
        assert!(log.data().stream(Channel::Media).is_none());
    }

    #[test]
    fn takeoff_and_landing_are_events() {
        let log = flight();
        let kinds: Vec<EventKind> = log.events().iter().map(|e| e.kind).collect();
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
        let mut data = frames((0..41).map(f64::from).collect());
        let mut add = |channel, value: &dyn Fn(usize) -> f64| {
            let values = Values::F64((0..41).map(value).collect());
            data.series.insert(channel, values);
        };
        add(Channel::Latitude, &|i| moved(i) * -3.0 / degree);
        add(Channel::Longitude, &|i| moved(i) * 4.0 / degree);
        add(Channel::HeightAboveTakeoff, &|i| moved(i) * 2.0);

        let flight = build(data);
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
        let mut messages = flight.events().iter().filter_map(|e| e.message.as_deref());
        assert!(messages.any(|message| message == "Farthest from takeoff: {}"));
        assert_eq!(
            flight
                .data()
                .stream(Channel::Latitude)
                .unwrap()
                .channels()
                .len(),
            3
        );
    }

    #[test]
    fn the_distance_to_takeoff_is_left_out_with_the_one_to_home() {
        let mut data = flight().data();
        let frames = data
            .streams
            .iter_mut()
            .find(|s| s.name == "frames")
            .unwrap();
        let distance = Values::F32(vec![1.0; frames.len()]);
        if let StreamData::Sampled { series, .. } = &mut frames.data {
            series.insert(Channel::DistanceToHome, distance);
        }

        let flight = Flight::new(data);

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
    fn the_attitude_before_its_first_record_is_the_first() {
        let series = [
            (Angle::Roll, vec![f32::NAN, 5.0, 7.0, 7.0]),
            (Angle::Pitch, vec![f32::NAN, 2.0, 2.0, 2.0]),
            // The heading comes later than the rest
            (Angle::Yaw, vec![f32::NAN, f32::NAN, 90.0, 90.0]),
        ]
        .map(|(angle, values)| (Channel::Attitude(angle), Values::F32(values)))
        .into();
        let log = build(FrameData {
            series,
            ..frames(vec![0.0, 0.1, 0.2, 0.3])
        });
        let first = [Some(5.0), Some(2.0), Some(90.0)];
        for t in [-0.5, 0.0, 0.05] {
            assert_eq!(log.attitude_at(t), first, "at {t}");
            assert_eq!(log.attitude_guessed_at(t), first, "at {t}");
        }
        // The values of the log stay as they are, for the charts and the exports
        for angle in [Angle::Roll, Angle::Pitch, Angle::Yaw] {
            assert!(log
                .values(Channel::Attitude(angle))
                .unwrap()
                .get(0)
                .is_nan());
        }
    }

    #[test]
    fn a_value_is_held_across_a_gap_and_guessed_on_demand() {
        // Four frames, a gap of ten seconds between the second and the third
        let mut series = BTreeMap::new();
        series.insert(
            Channel::HeightAboveTakeoff,
            Values::F32(vec![10.0, 10.0, 30.0, 30.0]),
        );
        series.insert(
            Channel::Attitude(Angle::Yaw),
            Values::F32(vec![350.0, 350.0, 30.0, 30.0]),
        );
        let log = build(FrameData {
            series,
            ..frames(vec![0.0, 0.1, 10.1, 10.2])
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
        let t: Vec<f64> = (0..=100).map(f64::from).collect();
        let log = build(FrameData {
            states: BTreeMap::from([(
                Channel::CameraRecording,
                States::from_frames(&t, (0..=100).map(|i| StateValue::bool(recording(i)))),
            )]),
            ..frames(t.clone())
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
