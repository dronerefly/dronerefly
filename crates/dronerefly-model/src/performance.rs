//! How the aircraft performed in the air: how fast it answered the yaw stick, and how far and how
//! long a full charge would have carried it at the pace of the flight.

use std::ops::Range;

use serde::Serialize;

use crate::{Angle, BatteryChannel, BatteryId, Channel, FlightLog, Phase, Series, Stick, Timeline};

/// How fast the heading followed the yaw stick, one side then the other
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct YawResponse {
    pub left: Turns,
    pub right: Turns,
    /// Each turn the heading followed, in time
    pub turns: Vec<Turn>,
}

/// A turn the stick commanded from the center and the heading followed
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Turn {
    /// When the stick left the center
    pub t: f64,
    /// Seconds until the heading turned
    pub delay: f64,
    pub right: bool,
}

/// The turns to one side the stick commanded from the center
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Turns {
    /// Turns the heading followed in time
    pub count: u32,
    /// Seconds from the stick leaving the center to the heading turning, on average, then at most;
    /// none without a turn
    pub mean: Option<f64>,
    pub max: Option<f64>,
}

/// How long and how far the aircraft flew for the charge it used, in the air
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Efficiency {
    /// Percent of charge used in the air
    pub charge_used: f64,
    /// Seconds in the air, and meters flown, per percent of charge used, times 100: what a full
    /// charge would give at that pace
    pub full_charge_time: f64,
    pub full_charge_distance: Option<f64>,
}

/// The stick in its center, in its range of -1 to 1: its rest and the pilot's thumb resting
pub const CENTERED: f64 = 0.1;
/// The stick past this is a turn commanded
pub const COMMANDED: f64 = 0.5;
/// Seconds the stick rests in its center before a turn, and the heading holds
pub const REST: f64 = 0.5;
/// Seconds the stick takes from the center to a turn commanded: longer, a slow push
pub const PUSH: f64 = 0.5;
/// Degrees the heading turns to follow the stick: past its noise when still
pub const TURNED: f64 = 3.0;
/// Seconds the heading has to turn: longer, the aircraft didn't answer the stick, as in a mode
/// that holds the heading
pub const ANSWER: f64 = 2.0;
/// Percent of charge the flight uses for its pace to tell a full charge: the charge is in whole
/// percents
pub const MIN_CHARGE: f64 = 10.0;

/// How fast the heading followed the yaw stick in the air, none without a turn from the center
pub fn yaw_response(flight: &FlightLog) -> Option<YawResponse> {
    let (stick, heading) = (Channel::Stick(Stick::Yaw), Channel::Attitude(Angle::Yaw));
    // At the records of the faster of the two
    let s = flight.streams.fastest(&[stick, heading])?;
    let timeline = flight.streams.timeline(s);
    let t = &timeline.t;
    let stick = flight.streams.on(s, stick)?;
    let heading = flight.streams.on(s, heading)?;
    let air = in_air(flight);
    let in_air = |time: f64| air.iter().any(|span| span.contains(&time));

    // The heading turned since a frame, in degrees, the shortest way: right positive
    let turned = |from: usize, to: usize| {
        let delta = heading.get(to) - heading.get(from);
        (delta + 180.0).rem_euclid(360.0) - 180.0
    };
    let mut turns: Vec<Turn> = Vec::new();
    let mut centered_since: Option<usize> = None;
    let mut i = 1;
    while i < timeline.len() {
        let value = stick.get(i);
        if value.is_nan() || timeline.is_gap(i - 1) {
            centered_since = None;
            i += 1;
            continue;
        }
        if value.abs() < CENTERED {
            centered_since.get_or_insert(i);
            i += 1;
            continue;
        }
        let Some(rest) = centered_since.take() else {
            i += 1;
            continue;
        };
        let start = i;
        let side = value.signum();
        // The stick pushed past a turn commanded, quickly, the same side
        let push = (start..timeline.len())
            .take_while(|&j| t[j] - t[start] <= PUSH && !timeline.is_gap(j.saturating_sub(1)))
            .take_while(|&j| stick.get(j) * side >= CENTERED)
            .find(|&j| stick.get(j) * side >= COMMANDED);
        let still = (rest..start)
            .filter(|&j| t[start - 1] - t[j] <= REST)
            .all(|j| turned(j, start - 1).abs() < TURNED);
        let rested = t[start - 1] - t[rest] >= REST;
        if push.is_some() && still && rested && in_air(t[start]) && !heading.get(start - 1).is_nan()
        {
            // The first frame past the turn, the time it crossed it between the frames
            let answer = (start..timeline.len())
                .take_while(|&j| t[j] - t[start] <= ANSWER && !timeline.is_gap(j - 1))
                .find(|&j| turned(start - 1, j) * side >= TURNED);
            if let Some(j) = answer {
                let before = turned(start - 1, j - 1) * side;
                let after = turned(start - 1, j) * side;
                let share = ((TURNED - before) / (after - before)).clamp(0.0, 1.0);
                let crossed = t[j - 1] + share * (t[j] - t[j - 1]);
                turns.push(Turn {
                    t: t[start],
                    delay: (crossed - t[start]).max(0.0),
                    right: side > 0.0,
                });
            }
        }
        // Wait for the stick to rest again
        // A missing value isn't a rest
        while i < timeline.len() && (stick.get(i).is_nan() || stick.get(i).abs() >= CENTERED) {
            i += 1;
        }
    }

    let side = |right: bool| {
        let delays: Vec<f64> = turns
            .iter()
            .filter(|turn| turn.right == right)
            .map(|turn| turn.delay)
            .collect();
        Turns {
            count: delays.len() as u32,
            mean: (!delays.is_empty()).then(|| delays.iter().sum::<f64>() / delays.len() as f64),
            max: delays.iter().copied().reduce(f64::max),
        }
    };
    if turns.is_empty() {
        return None;
    }
    let (left, right) = (side(false), side(true));
    Some(YawResponse { left, right, turns })
}

/// How long and how far a full charge would have carried the aircraft at the pace of the flight,
/// none under [`MIN_CHARGE`] used in the air
pub fn efficiency(flight: &FlightLog) -> Option<Efficiency> {
    // The packs' charge when the log has it: the whole battery's of some aircraft with two packs
    // jumps from one pack's to the other's
    let packs: Vec<(&Timeline, &Series)> = flight
        .channels()
        .filter(|channel| {
            matches!(
                channel,
                Channel::Battery(BatteryId::Pack(_), BatteryChannel::ChargeLevel)
            )
        })
        .filter_map(|channel| flight.sampled(channel))
        .filter(|(_, series)| series.iter().any(|v| !v.is_nan()))
        .collect();
    let charges = match packs.is_empty() {
        false => packs,
        true => vec![flight.sampled(Channel::Battery(
            BatteryId::Total,
            BatteryChannel::ChargeLevel,
        ))?],
    };
    let traveled = flight.sampled(Channel::DistanceTraveled);

    let (mut used, mut time, mut distance) = (0.0, 0.0, Some(0.0));
    for span in in_air(flight) {
        // The values the nearest the takeoff and the landing on the ground, else in the air: the
        // charge level of some batteries sags under load and comes back up on the ground
        let known = |(timeline, series): (&Timeline, &Series)| {
            let frames = timeline.len();
            if frames == 0 {
                return None;
            }
            let first = timeline.t.partition_point(|&t| t < span.start);
            let last = timeline.t.partition_point(|&t| t < span.end);
            let at = |i: usize| Some(series.get(i)).filter(|v| !v.is_nan());
            let start = (0..=first.min(frames - 1)).rev().find_map(at)?;
            let end = (last.saturating_sub(1)..frames)
                .find_map(at)
                .or_else(|| (first..last).rev().find_map(at))?;
            Some((start, end))
        };
        // The packs drain together: their mean
        let drained: Vec<f64> = charges
            .iter()
            .filter_map(|&charge| known(charge))
            .map(|(start, end)| start - end)
            .collect();
        if drained.is_empty() {
            continue;
        }
        used += drained.iter().sum::<f64>() / drained.len() as f64;
        time += span.end - span.start;
        distance = distance
            .zip(traveled.and_then(known).map(|(start, end)| end - start))
            .map(|(total, flown)| total + flown);
    }
    (used >= MIN_CHARGE).then(|| Efficiency {
        charge_used: used,
        full_charge_time: time / used * 100.0,
        full_charge_distance: distance.map(|distance| distance / used * 100.0),
    })
}

/// The spans of time in the air, the return home included
pub(crate) fn in_air(flight: &FlightLog) -> Vec<Range<f64>> {
    let mut spans: Vec<Range<f64>> = Vec::new();
    let Some(phases) = flight.states(Channel::Phase) else {
        return spans;
    };
    for (start, end, value) in phases.runs(flight.end()) {
        if Phase::of(value) == Phase::Ground {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last.end >= start => last.end = end,
            _ => spans.push(start..end),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, Frames, LogMeta, StateValue, States};

    /// A minute at 10 Hz, in the air from 5 s to 55 s
    fn flight(series: Vec<(Channel, Vec<f32>)>) -> FlightLog {
        let frames = 600;
        let t: Vec<f64> = (0..frames).map(|i| i as f64 / 10.0).collect();
        let on_ground = (0..frames).map(|i| StateValue::bool(!(50..550).contains(&i)));
        let frames = Frames {
            states: [(Channel::OnGround, States::from_frames(&t, on_ground))].into(),
            t,
            series: series
                .into_iter()
                .map(|(channel, values)| (channel, Series::F32(values)))
                .collect(),
            ..Frames::default()
        };
        FlightLog::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    #[test]
    fn the_yaw_response_is_the_delay_of_the_heading_after_the_stick() {
        // Right at 20 s, the heading turning across north from 20.3 s at 30°/s; left at 30 s,
        // from 30.2 s; right at 40 s, unanswered; right at 2 s, on the ground
        let stick: Vec<f32> = (0..600)
            .map(|i| match i {
                20..25 | 200..210 | 400..410 => 0.8,
                300..310 => -0.8,
                _ => 0.0,
            })
            .collect();
        let heading: Vec<f32> = (0..600)
            .map(|i| {
                let t = i as f32 / 10.0;
                let right = (t - 20.3).clamp(0.0, 1.0) * 30.0;
                let left = (t - 30.2).clamp(0.0, 1.0) * 30.0;
                (359.0 + right - left).rem_euclid(360.0)
            })
            .collect();
        let log = flight(vec![
            (Channel::Stick(Stick::Yaw), stick),
            (Channel::Attitude(Angle::Yaw), heading),
        ]);
        let yaw = yaw_response(&log).unwrap();
        assert_eq!((yaw.left.count, yaw.right.count), (1, 1));
        assert!((yaw.left.mean.unwrap() - 0.3).abs() < 1e-3, "{yaw:?}");
        assert!((yaw.right.mean.unwrap() - 0.4).abs() < 1e-3, "{yaw:?}");
    }

    #[test]
    fn a_full_charge_is_the_pace_in_the_air() {
        // 20% and 500 m in 50 s in the air: 250 s and 2500 m a full charge, to a frame
        let charge = |used: f32| -> Vec<f32> {
            (0..600)
                .map(|i| 100.0 - used * ((i as f32 - 50.0) / 500.0).clamp(0.0, 1.0))
                .collect()
        };
        let traveled: Vec<f32> = (0..600)
            .map(|i| (i as f32 - 50.0).clamp(0.0, 500.0))
            .collect();
        let total = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        let log = flight(vec![
            (total, charge(20.0)),
            (Channel::DistanceTraveled, traveled),
        ]);
        let pace = efficiency(&log).unwrap();
        assert!((pace.full_charge_time - 250.0).abs() < 1.0, "{pace:?}");
        assert!((pace.full_charge_distance.unwrap() - 2500.0).abs() < 10.0);

        // Too little charge used to tell
        assert_eq!(efficiency(&flight(vec![(total, charge(5.0))])), None);
    }
}
