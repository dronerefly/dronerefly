//! Events found in the channels of any log, as the apps would announce them: a video started or
//! stopped and the battery warnings, which the states tell, the changes of flight
//! mode and the steps of a return home, the home point recorded or moved, the limits changed in
//! flight (by the pilot, or by the aircraft without GNSS), every ten percent of charge, the farthest point from home, the GNSS left unused, the
//! signal lost and the images of the log. Each found in the stream of its channel, at its own times.

use std::ops::Range;

use crate::build::{interpolate, Streams};
use crate::phases::Airborne;
use crate::{
    BatteryChannel, BatteryId, Channel, Derived, Event, EventKind, EventOrigin, Flag, Media,
    MediaKind, MediaTime, Quantity, Severity, StateCategory, StateValue, States,
};

/// Seconds a flight mode holds before its change is an event: shorter, it is a flicker
const MODE_HOLDS: f64 = 2.0;
/// Seconds a setting holds before its change is an event: the pilot drags a slider through the
/// values between
const SETTING_HOLDS: f64 = 2.0;
/// Seconds the GNSS stays unused in the air before it is an event: the log has blips of half a
/// second
const GNSS_UNUSED_FOR: f64 = 2.0;
/// Seconds without records in the air before the signal counts as lost, then as a warning. The
/// corpus has 109 gaps of a second or more in the air, most of them in old logs.
const SIGNAL_LOST_FOR: f64 = 2.0;
const SIGNAL_LOST_LONG: f64 = 5.0;
/// Meters a home point moves before the move is an event: more than its noise
const HOME_MOVED: f64 = 10.0;
/// Seconds around a message of the app about the home point within which it says it already
const SAME_MESSAGE: f64 = 5.0;

/// What the events are found in
pub(crate) struct Sources<'a> {
    pub streams: &'a Streams,
    /// The stretches in the air, none when the log can't tell: then all of it counts
    pub airborne: Option<&'a [Airborne]>,
    /// The events of the log, which some of these would repeat
    pub events: &'a [Event],
    /// The images of the log
    pub media: &'a [Media],
    /// Seconds from time 0 to the last record
    pub end: f64,
    /// Whether the log was recorded by an app: then nothing recorded is the signal lost
    pub app: bool,
}

impl Sources<'_> {
    fn in_air(&self, t: f64) -> bool {
        self.airborne
            .is_none_or(|segments| segments.iter().any(|s| s.contains(t)))
    }

    fn states(&self, channel: Channel) -> Option<&States> {
        self.streams.states(channel)
    }
}

pub(crate) fn events(sources: &Sources) -> Vec<Event> {
    let mut events = Vec::new();
    flight_modes(sources, &mut events);
    return_home(sources, &mut events);
    home_point(sources, &mut events);
    setting(
        sources,
        Channel::ReturnHomeHeight,
        "Return home height: {}",
        &mut events,
    );
    setting(
        sources,
        Channel::HeightLimit,
        "Height limit: {}",
        &mut events,
    );
    charge_steps(sources, &mut events);
    farthest(sources, &mut events);
    gnss_unused(sources, &mut events);
    signal_lost(sources, &mut events);
    turned_on(sources, &mut events);
    snapshots(sources, &mut events);
    events
}

fn event(t: f64, kind: EventKind, severity: Severity, message: String) -> Event {
    Event {
        t,
        kind,
        severity,
        message: Some(message),
        value: None,
        count: 1,
        origin: EventOrigin::Derived,
    }
}

/// The images of the log, but those whose time isn't known: nothing happened when they were written
fn snapshots(sources: &Sources, events: &mut Vec<Event>) {
    let taken = sources
        .media
        .iter()
        .filter(|image| image.kind == MediaKind::Snapshot && image.time == MediaTime::Taken);
    events.extend(taken.map(|image| Event {
        message: None,
        ..event(image.t, EventKind::Snapshot, Severity::Info, String::new())
    }));
}

/// What a state tells by turning on: a video starts and stops with the camera's recording, a
/// battery warning rises with its flag. So that a log which only has the states has the events.
fn turned_on(sources: &Sources, events: &mut Vec<Event>) {
    let runs = |channel: Channel| {
        let states = sources.states(channel);
        states
            .into_iter()
            .flat_map(|s| s.runs(sources.end))
            .enumerate()
    };
    let mut push = |t: f64, kind, severity| {
        events.push(Event {
            message: None,
            ..event(t, kind, severity, String::new())
        });
    };
    for (index, (start, _, value)) in runs(Channel::CameraRecording) {
        match value.category {
            StateCategory::On => push(start, EventKind::VideoStart, Severity::Info),
            // Off from the first record is no video stopped
            StateCategory::Off if index > 0 => push(start, EventKind::VideoStop, Severity::Info),
            _ => {}
        }
    }
    let warnings = [
        (Flag::LowBattery, EventKind::LowBattery, Severity::Caution),
        (
            Flag::CriticalBattery,
            EventKind::CriticalBattery,
            Severity::Critical,
        ),
    ];
    for (flag, kind, severity) in warnings {
        for (_, (start, _, value)) in runs(Channel::Flag(flag)) {
            if value.category == StateCategory::On {
                push(start, kind, severity);
            }
        }
    }
}

/// The runs of a state that hold long enough, with their value
fn held<'a>(
    sources: &'a Sources,
    states: &'a States,
    seconds: f64,
) -> impl Iterator<Item = (f64, f64, &'a StateValue)> + 'a {
    states
        .runs(sources.end)
        .filter(move |(start, end, _)| end - start >= seconds)
}

/// Each change of flight mode after the first, but to the takeoff and the landing, which have
/// their own events; a return home however short, which no flicker is
fn flight_modes(sources: &Sources, events: &mut Vec<Event>) {
    let Some(states) = sources.states(Channel::FlightMode) else {
        return;
    };
    let mut last: Option<&str> = None;
    let runs = (states.runs(sources.end)).filter(|(start, end, value)| {
        end - start >= MODE_HOLDS || value.category == StateCategory::ReturnHome
    });
    for (start, _, value) in runs {
        let skipped = matches!(
            value.category,
            StateCategory::Takeoff | StateCategory::Landing
        );
        if skipped || last == Some(value.label.as_str()) {
            continue;
        }
        if last.is_some() {
            // The modes with less protection call for care
            let severity = match value.category {
                StateCategory::Attitude | StateCategory::Manual => Severity::Caution,
                _ => Severity::Info,
            };
            let message = format!("Flight mode: {}", value.label);
            events.push(event(start, EventKind::FlightMode, severity, message));
        }
        last = Some(&value.label);
    }
}

/// Each step of a return home: braking or going around an obstacle calls for care
fn return_home(sources: &Sources, events: &mut Vec<Event>) {
    let Some(states) = sources.states(Channel::ReturnHomeStatus) else {
        return;
    };
    for (start, _, value) in held(sources, states, 0.0) {
        if value.category != StateCategory::On {
            continue;
        }
        let severity = match value.label.as_str() {
            "Braking" | "Bypassing" => Severity::Caution,
            _ => Severity::Info,
        };
        let message = format!("Return home: {}", value.label.to_lowercase());
        events.push(event(start, EventKind::ReturnHome, severity, message));
    }
}

/// The home point once recorded, then each time it moves, unless the app says it at that time
fn home_point(sources: &Sources, events: &mut Vec<Event>) {
    let Some(s) = sources.streams.stream_of(Channel::HomeLatitude) else {
        return;
    };
    let timeline = sources.streams.timeline(s);
    let (Some(lat), Some(lon)) = (
        sources.streams.on(s, Channel::HomeLatitude),
        sources.streams.on(s, Channel::HomeLongitude),
    ) else {
        return;
    };
    let said = |t: f64| {
        sources.events.iter().any(|e| {
            (e.t - t).abs() <= SAME_MESSAGE
                && e.message
                    .as_deref()
                    .is_some_and(|m| m.to_lowercase().contains("home point"))
        })
    };
    let mut announced: Option<[f64; 2]> = None;
    for (frame, &t) in timeline.t.iter().enumerate() {
        let home = [lat.get(frame), lon.get(frame)];
        if home.iter().any(|v| v.is_nan()) {
            continue;
        }
        match announced {
            None => {
                if !said(t) {
                    let message = "Home point recorded".to_owned();
                    events.push(event(t, EventKind::HomePoint, Severity::Info, message));
                }
                announced = Some(home);
            }
            Some(before) => {
                let moved = crate::summary::meters_apart(before, home);
                if moved > HOME_MOVED {
                    if !said(t) {
                        events.push(Event {
                            value: Some((Quantity::Length, moved)),
                            ..event(
                                t,
                                EventKind::HomePoint,
                                Severity::Info,
                                "Home point moved by {}".to_owned(),
                            )
                        });
                    }
                    announced = Some(home);
                }
            }
        }
    }
}

/// Each change of a setting after its first value, once it holds: set by the pilot, or by the
/// aircraft, as the height limit of 5 m some keep until they have a GNSS fix
fn setting(sources: &Sources, channel: Channel, message: &str, events: &mut Vec<Event>) {
    let Some((timeline, series)) = sources.streams.sampled(channel) else {
        return;
    };
    let t = |frame: usize| timeline.t[frame];
    let mut announced: Option<f64> = None;
    // A new value, from the frame it was first seen
    let mut candidate: Option<(f64, usize)> = None;
    let push = |value: f64, frame: usize, events: &mut Vec<Event>| {
        events.push(Event {
            value: Some((Quantity::Length, value)),
            ..event(
                t(frame),
                EventKind::Setting,
                Severity::Info,
                message.to_owned(),
            )
        });
    };
    for frame in 0..timeline.len() {
        let value = series.get(frame);
        if value.is_nan() {
            continue;
        }
        let Some(before) = announced else {
            announced = Some(value);
            continue;
        };
        if (value - before).abs() < 0.5 {
            candidate = None;
            continue;
        }
        match candidate {
            Some((seen, since)) if (seen - value).abs() < 0.5 => {
                if t(frame) - t(since) >= SETTING_HOLDS {
                    push(value, since, events);
                    announced = Some(value);
                    candidate = None;
                }
            }
            _ => candidate = Some((value, frame)),
        }
    }
    // A change at the end of the log, which held to the end
    if let Some((value, since)) = candidate {
        push(value, since, events);
    }
}

/// Each ten percent of charge the battery goes under, as the charge drops
fn charge_steps(sources: &Sources, events: &mut Vec<Event>) {
    let Some((timeline, charge)) = sources.streams.sampled(Channel::Battery(
        BatteryId::Total,
        BatteryChannel::ChargeLevel,
    )) else {
        return;
    };
    let mut next: Option<f64> = None;
    for frame in 0..timeline.len() {
        let value = charge.get(frame);
        if value.is_nan() {
            continue;
        }
        let Some(mark) = next else {
            // The first mark under the charge at the start
            next = Some((value / 10.0).ceil() * 10.0 - 10.0);
            continue;
        };
        if mark > 0.0 && value <= mark {
            // The lowest mark reached, when the charge jumps over several
            let reached = mark.min((value / 10.0).ceil() * 10.0);
            let message = format!("Battery at {reached:.0}%");
            events.push(event(
                timeline.t[frame],
                EventKind::BatteryLevel,
                Severity::Info,
                message,
            ));
            next = Some(reached - 10.0);
        }
    }
}

/// The farthest point from home, or else from the takeoff, with the charge left there
fn farthest(sources: &Sources, events: &mut Vec<Event>) {
    let series = |channel| sources.streams.sampled(channel);
    let takeoff = Channel::Derived(Derived::DistanceToTakeoff);
    let ((timeline, distance), place) = match (series(Channel::DistanceToHome), series(takeoff)) {
        (Some(distance), _) => (distance, "home"),
        (None, Some(distance)) => (distance, "takeoff"),
        (None, None) => return,
    };
    let Some((frame, most)) = distance
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.is_nan())
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return;
    };
    if most <= 0.0 {
        return;
    }
    let t = timeline.t[frame];
    let charge = series(Channel::Battery(
        BatteryId::Total,
        BatteryChannel::ChargeLevel,
    ))
    .and_then(|(timeline, charge)| interpolate(timeline, charge, false, t, false))
    .filter(|c| !c.is_nan());
    let message = match charge {
        Some(charge) => format!("Farthest from {place}: {{}}, battery at {charge:.0}%"),
        None => format!("Farthest from {place}: {{}}"),
    };
    events.push(Event {
        value: Some((Quantity::Length, most)),
        ..event(t, EventKind::Farthest, Severity::Info, message)
    });
}

/// The aircraft flying without its GNSS position for a while: how long, and why if the log tells
fn gnss_unused(sources: &Sources, events: &mut Vec<Event>) {
    let Some(states) = sources.states(Channel::GnssUnused) else {
        return;
    };
    for (start, end, value) in held(sources, states, GNSS_UNUSED_FOR) {
        if value.category == StateCategory::On && sources.in_air(start) {
            let time = duration(end - start);
            let message = match value.label.as_str() {
                "On" => format!("GPS lost for {time}"),
                cause => format!("GPS not used for {time}: {}", cause.to_lowercase()),
            };
            events.push(event(
                start,
                EventKind::GnssUnused,
                Severity::Warning,
                message,
            ));
        }
    }
}

/// The stretches in the air where no sampled stream records anything, in a log an app recorded:
/// it received nothing from the aircraft. In a log the aircraft recorded, the recording skipped
fn signal_lost(sources: &Sources, events: &mut Vec<Event>) {
    if !sources.app {
        return;
    }
    for gap in silences(sources.streams) {
        let seconds = gap.end - gap.start;
        if seconds < SIGNAL_LOST_FOR || !sources.in_air(gap.start) {
            continue;
        }
        let severity = if seconds >= SIGNAL_LOST_LONG {
            Severity::Warning
        } else {
            Severity::Caution
        };
        let message = format!("Signal lost for {}", duration(seconds));
        events.push(event(gap.start, EventKind::SignalLost, severity, message));
    }
}

/// The stretches where no sampled stream records anything: their gaps, before their first record
/// and after their last, the stretches all of them share
fn silences(streams: &Streams) -> Vec<Range<f64>> {
    let mut sampled = streams
        .streams
        .iter()
        .filter_map(|stream| stream.timeline())
        .filter(|timeline| !timeline.is_empty());
    let silent = |timeline: &crate::Timeline| -> Vec<Range<f64>> {
        let (first, last) = (timeline.t[0], timeline.t[timeline.len() - 1]);
        let before = std::iter::once(f64::NEG_INFINITY..first);
        let after = std::iter::once(last..f64::INFINITY);
        before.chain(timeline.gap_spans()).chain(after).collect()
    };
    let Some(first) = sampled.next() else {
        return Vec::new();
    };
    let mut common = silent(first);
    for timeline in sampled {
        let other = silent(timeline);
        let mut both = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < common.len() && j < other.len() {
            let start = common[i].start.max(other[j].start);
            let end = common[i].end.min(other[j].end);
            if start < end {
                both.push(start..end);
            }
            if common[i].end < other[j].end {
                i += 1;
            } else {
                j += 1;
            }
        }
        common = both;
    }
    common.retain(|gap| gap.start.is_finite() && gap.end.is_finite());
    common
}

/// A time in seconds then minutes: `4 s`, `1 min 12 s`
fn duration(seconds: f64) -> String {
    let total = seconds.round() as u64;
    match (total / 60, total % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{FlightData, FlightLog, Frames, LogMeta, RecordedBy, Series};

    /// A minute at 1 Hz, in the air from 5 s to 55 s, recorded by an app
    fn flight(
        series: Vec<(Channel, Vec<f32>)>,
        states: Vec<(Channel, Vec<StateValue>)>,
        t: Option<Vec<f64>>,
    ) -> FlightLog {
        let t = t.unwrap_or_else(|| (0..60).map(f64::from).collect());
        let frames = t.len();
        let mut states: BTreeMap<Channel, States> = states
            .into_iter()
            .map(|(channel, values)| (channel, States::from_frames(&t, values)))
            .collect();
        states.insert(
            Channel::OnGround,
            States::from_frames(
                &t,
                (0..frames).map(|i| StateValue::bool(!(5..55).contains(&i))),
            ),
        );
        let mut meta = LogMeta::default();
        meta.source.recorded_by = Some(RecordedBy::App);
        FlightLog::new(FlightData::from_frames(
            meta,
            Frames {
                series: series
                    .into_iter()
                    .map(|(channel, values)| (channel, Series::F32(values)))
                    .collect(),
                states,
                t,
                ..Frames::default()
            },
        ))
    }

    fn generated(log: &FlightLog, kind: EventKind) -> Vec<(f64, String)> {
        log.events()
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| (e.t, e.text(|_, v| format!("{v:.0} m")).unwrap_or_default()))
            .collect()
    }

    #[test]
    fn a_mode_change_is_an_event_once_it_holds() {
        let mode = |i: usize| match i {
            20 => StateValue::new("Sport", StateCategory::Sport),
            30..40 => StateValue::new("Atti", StateCategory::Attitude),
            45 => StateValue::new("RTH", StateCategory::ReturnHome),
            50.. => StateValue::new("Landing", StateCategory::Landing),
            _ => StateValue::new("P-GPS", StateCategory::Positioning),
        };
        let log = flight(
            vec![],
            vec![(Channel::FlightMode, (0..60).map(mode).collect())],
            None,
        );
        assert_eq!(
            generated(&log, EventKind::FlightMode),
            [
                (30.0, "Flight mode: Atti".to_owned()),
                (40.0, "Flight mode: P-GPS".to_owned()),
                // A return home however short
                (45.0, "Flight mode: RTH".to_owned()),
                (46.0, "Flight mode: P-GPS".to_owned())
            ]
        );
    }

    #[test]
    fn a_setting_changed_is_an_event_with_its_last_value() {
        // Dragged from 30 through 40 to 60 m
        let height = |i: usize| match i {
            0..10 => 30.0,
            10 => 40.0,
            _ => 60.0,
        };
        let log = flight(
            vec![(Channel::ReturnHomeHeight, (0..60).map(height).collect())],
            vec![],
            None,
        );
        assert_eq!(
            generated(&log, EventKind::Setting),
            [(11.0, "Return home height: 60 m".to_owned())]
        );
    }

    #[test]
    fn each_ten_percent_of_charge_is_an_event() {
        // From 94% down by 1% a second, a jump from 70 to 58
        let charge = |i: usize| match i {
            ..25 => 94.0 - i as f32,
            _ => 58.0 - (i - 25) as f32 * 0.1,
        };
        let distance = |i: usize| if i == 41 { 300.0 } else { 100.0 };
        let total = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        let log = flight(
            vec![
                (total, (0..60).map(charge).collect()),
                (Channel::DistanceToHome, (0..60).map(distance).collect()),
            ],
            vec![],
            None,
        );
        assert_eq!(
            generated(&log, EventKind::BatteryLevel),
            [
                (4.0, "Battery at 90%".to_owned()),
                (14.0, "Battery at 80%".to_owned()),
                // 70 then 58: the lowest mark reached, at 60
                (24.0, "Battery at 70%".to_owned()),
                (25.0, "Battery at 60%".to_owned()),
            ]
        );
        let farthest = generated(&log, EventKind::Farthest);
        assert_eq!(farthest[0].1, "Farthest from home: 300 m, battery at 56%");
    }

    #[test]
    fn a_gap_in_the_air_is_a_lost_signal() {
        // 1 Hz with a gap of 6 s at 20 s, and one of 3 s on the ground at 1 s
        let mut t: Vec<f64> = (0..60).map(f64::from).collect();
        for (i, time) in t.iter_mut().enumerate() {
            if i >= 2 {
                *time += 2.0;
            }
            if i >= 21 {
                *time += 5.0;
            }
        }
        let log = flight(vec![], vec![], Some(t));
        let lost: Vec<(f64, Severity)> = log
            .events()
            .iter()
            .filter(|e| e.kind == EventKind::SignalLost)
            .map(|e| (e.t, e.severity))
            .collect();
        assert_eq!(lost, [(22.0, Severity::Warning)]);
    }

    #[test]
    fn the_gnss_left_unused_is_told_with_its_time_and_its_cause_if_known() {
        let cause = |i: usize| match i {
            10..15 => StateValue::new("Compass error", StateCategory::On),
            30..35 => StateValue::bool(true),
            _ => StateValue::bool(false),
        };
        let log = flight(
            vec![],
            vec![(Channel::GnssUnused, (0..60).map(cause).collect())],
            None,
        );
        assert_eq!(
            generated(&log, EventKind::GnssUnused),
            [
                (10.0, "GPS not used for 5 s: compass error".to_owned()),
                (30.0, "GPS lost for 5 s".to_owned())
            ]
        );
    }

    #[test]
    fn the_home_point_is_recorded_then_moved() {
        let lat = |i: usize| match i {
            ..3 => f32::NAN,
            3..30 => 48.0,
            // About 22 m north
            _ => 48.0002,
        };
        let log = flight(
            vec![
                (Channel::HomeLatitude, (0..60).map(lat).collect()),
                (Channel::HomeLongitude, vec![2.0; 60]),
            ],
            vec![],
            None,
        );
        assert_eq!(
            generated(&log, EventKind::HomePoint),
            [
                (3.0, "Home point recorded".to_owned()),
                (30.0, "Home point moved by 22 m".to_owned())
            ]
        );
    }
}
