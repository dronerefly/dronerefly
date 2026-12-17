//! Phases of a flight, from the states the aircraft reports, else from its height and its speeds.

use std::ops::Range;

use serde::Serialize;

use crate::{Series, StateCategory, States, Timeline};

/// Ground shorter than this between two airborne segments is a flicker of the flag, in seconds
const FLICKER: f64 = 1.0;
/// Ground between two airborne segments shorter than this is merged into them, in seconds
const MERGE_GROUND: f64 = 10.0;
/// Airborne segments shorter than this are dropped, in seconds: on the corpus, the raw flag gives
/// blips under 1.5 s at the start or the end of the logs
const MIN_AIRBORNE: f64 = 5.0;

/// Without the aircraft telling, it is in the air further than this from the takeoff's height, in
/// meters, above or below. The logs round it to 0.1 m: 0.2 m counts
const OFF_HEIGHT: f64 = 0.15;
/// ... or faster than this, horizontally or vertically, in m/s. The logs round it to 0.1 m/s
const MOVING: f64 = 0.05;
/// Standing still this long up to the end of the log, or from its start, is the ground at any
/// height, in seconds: the landing can be higher or lower than the takeoff. In the middle of the
/// log it is not, as recent aircraft hover without moving at all
const STANDING: f64 = 5.0;

/// What tells whether the aircraft is in the air
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Sources<'a> {
    pub motors_on: Option<&'a States>,
    pub on_ground: Option<&'a States>,
    /// Those below stand for `on_ground` in the logs without it
    pub height: Option<&'a Series>,
    pub horizontal_speed: Option<&'a Series>,
    pub vertical_speed: Option<&'a Series>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// On the ground, motors on or off
    Ground,
    /// In the air
    Flight,
    /// In the air, returning home
    ReturnHome,
}

/// Airborne segments, in frame indices (end excluded), cleaned of the blips of the raw flags.
/// None when the log has no way to tell.
pub(crate) fn airborne_segments(
    timeline: &Timeline,
    sources: Sources,
) -> Option<Vec<Range<usize>>> {
    let frames = timeline.len();
    let mut airborne: Vec<bool> = match (sources.on_ground, sources.height) {
        (Some(on_ground), _) => (0..frames).map(|i| !is_on(on_ground, i)).collect(),
        (None, Some(height)) => off_the_ground(timeline, height, &sources),
        (None, None) => return None,
    };
    if let Some(motors_on) = sources.motors_on {
        for (i, air) in airborne.iter_mut().enumerate() {
            *air &= is_on(motors_on, i);
        }
    }

    let mut raw: Vec<Range<usize>> = Vec::new();
    let mut start = None;
    for (i, air) in airborne.iter().enumerate() {
        match (air, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                raw.push(s..i);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        raw.push(s..frames);
    }

    let t = |i: usize| timeline.t[i.min(frames - 1)];
    let merge = |segments: Vec<Range<usize>>, gap: f64| {
        let mut merged: Vec<Range<usize>> = Vec::new();
        for segment in segments {
            match merged.last_mut() {
                Some(last) if t(segment.start) - t(last.end) < gap => last.end = segment.end,
                _ => merged.push(segment),
            }
        }
        merged
    };
    // Flickers of the flag first, then the blips on the ground, then short stops in the air
    let mut segments = merge(raw, FLICKER);
    segments.retain(|segment| t(segment.end) - t(segment.start) >= MIN_AIRBORNE);
    Some(merge(segments, MERGE_GROUND))
}

/// Whether the aircraft is in the air at each frame, from its height and its speeds
fn off_the_ground(timeline: &Timeline, height: &Series, sources: &Sources) -> Vec<bool> {
    let frames = timeline.len();
    // False for a missing value too
    let faster = |speed: Option<&Series>, i| speed.is_some_and(|s| s.get(i).abs() > MOVING);
    let moves = |i| faster(sources.horizontal_speed, i) || faster(sources.vertical_speed, i);
    let mut airborne: Vec<bool> = (0..frames)
        .map(|i| height.get(i).abs() > OFF_HEIGHT || moves(i))
        .collect();

    // How many frames it stands still from one end of the log, in their order
    let stands = |order: &mut dyn Iterator<Item = usize>| {
        let mut at = None;
        order
            .take_while(|&i| {
                let here = height.get(i);
                let at = *at.get_or_insert(here);
                let away = (here - at).abs() > OFF_HEIGHT;
                !moves(i) && !away
            })
            .count()
    };
    let start = stands(&mut (0..frames));
    let end = frames - stands(&mut (0..frames).rev());
    let t = &timeline.t;
    if start > 0 && t[start - 1] - t[0] >= STANDING {
        airborne[..start].fill(false);
    }
    if end < frames && t[frames - 1] - t[end] >= STANDING {
        airborne[end..].fill(false);
    }
    airborne
}

/// The phases over the whole log, in seconds
pub(crate) fn phases(
    timeline: &Timeline,
    airborne: &[Range<usize>],
    flight_mode: Option<&States>,
) -> Vec<(Range<f64>, Phase)> {
    let frames = timeline.len();
    if frames == 0 {
        return Vec::new();
    }
    let mut per_frame = vec![Phase::Ground; frames];
    for segment in airborne {
        for (i, phase) in per_frame[segment.clone()].iter_mut().enumerate() {
            let frame = segment.start + i;
            let returning = flight_mode
                .and_then(|modes| modes.at_frame(frame))
                .is_some_and(|mode| mode.category == StateCategory::ReturnHome);
            *phase = if returning {
                Phase::ReturnHome
            } else {
                Phase::Flight
            };
        }
    }

    let mut phases: Vec<(Range<f64>, Phase)> = Vec::new();
    let mut start = 0;
    for i in 1..=frames {
        if i == frames || per_frame[i] != per_frame[start] {
            let end = timeline.t[i.min(frames - 1)];
            // A landing on the last frame leaves a phase of no time
            if end > timeline.t[start] || phases.is_empty() {
                phases.push((timeline.t[start]..end, per_frame[start]));
            }
            start = i;
        }
    }
    phases
}

fn is_on(states: &States, frame: usize) -> bool {
    states
        .at_frame(frame)
        .is_some_and(|value| value.category == StateCategory::On)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StateValue;

    fn timeline(frames: usize) -> Timeline {
        Timeline::new(None, (0..frames).map(|i| i as f64 / 10.0).collect())
    }

    /// States of `frames` frames, on in the given ranges of seconds
    fn on_in(frames: usize, ranges: &[Range<f64>]) -> States {
        States::from_frames((0..frames).map(|i| {
            let t = i as f64 / 10.0;
            StateValue::bool(ranges.iter().any(|r| r.contains(&t)))
        }))
    }

    fn not_in(frames: usize, ranges: &[Range<f64>]) -> States {
        States::from_frames((0..frames).map(|i| {
            let t = i as f64 / 10.0;
            StateValue::bool(!ranges.iter().any(|r| r.contains(&t)))
        }))
    }

    #[test]
    fn blips_are_dropped_and_short_landings_merged() {
        let frames = 1000;
        let timeline = timeline(frames);
        let motors = on_in(frames, &[0.0..100.0]);
        // A blip at the start, a flight with a 3 s touch, a 20 s stop, a second flight
        let on_ground = not_in(frames, &[0.0..0.5, 2.0..30.0, 33.0..50.0, 70.0..90.0]);

        let segments = airborne_segments(
            &timeline,
            Sources {
                motors_on: Some(&motors),
                on_ground: Some(&on_ground),
                ..Sources::default()
            },
        )
        .unwrap();

        assert_eq!(segments, [20..500, 700..900]);
    }

    #[test]
    fn no_phases_without_on_ground_nor_height() {
        let timeline = timeline(10);
        assert!(airborne_segments(&timeline, Sources::default()).is_none());
    }

    /// The segments of a flight that only has the height and the vertical speed, given by second
    fn from_height(seconds: usize, height: fn(f64) -> f64, speed: fn(f64) -> f64) -> Vec<[f64; 2]> {
        let timeline = timeline(seconds * 10);
        let series = |value: fn(f64) -> f64| {
            Series::F32(timeline.t.iter().map(|&t| value(t) as f32).collect())
        };
        let segments = airborne_segments(
            &timeline,
            Sources {
                height: Some(&series(height)),
                vertical_speed: Some(&series(speed)),
                ..Sources::default()
            },
        );
        let t = |i: usize| timeline.t[i.min(timeline.len() - 1)];
        let segments = segments.unwrap();
        segments.iter().map(|s| [t(s.start), t(s.end)]).collect()
    }

    #[test]
    fn without_on_ground_the_height_and_the_speeds_tell() {
        // Up at 10 s, still in the air until 80 s, back at its height
        let height = |t: f64| if (10.0..80.0).contains(&t) { 20.0 } else { 0.0 };
        assert_eq!(from_height(100, height, |_| 0.0), [[10.0, 80.0]]);
        // Below the takeoff's height too
        assert_eq!(
            from_height(
                100,
                |t| if (10.0..80.0).contains(&t) { -3.0 } else { 0.0 },
                |_| 0.0
            ),
            [[10.0, 80.0]]
        );
    }

    #[test]
    fn a_landing_at_another_height_is_on_the_ground() {
        // It comes down on a hill, 8 m over the takeoff, and stands there
        let height = |t: f64| match t {
            t if t < 10.0 => 0.0,
            t if t < 60.0 => 30.0,
            _ => 8.0,
        };
        let speed = |t: f64| if (55.0..60.0).contains(&t) { -4.0 } else { 0.0 };
        assert_eq!(from_height(100, height, speed), [[10.0, 60.0]]);
        // A log that stops right after tells nothing of the kind
        assert_eq!(from_height(63, height, speed), [[10.0, 62.9]]);
    }

    #[test]
    fn phases_cover_the_log() {
        let timeline = timeline(100);
        let airborne: Vec<Range<usize>> = std::iter::once(20..80).collect();
        let phases = phases(&timeline, &airborne, None);
        let kinds: Vec<Phase> = phases.iter().map(|(_, p)| *p).collect();
        assert_eq!(kinds, [Phase::Ground, Phase::Flight, Phase::Ground]);
        assert_eq!(phases[0].0.start, 0.0);
        assert_eq!(phases[1].0, 2.0..8.0);
        assert_eq!(phases[2].0.end, 9.9);
    }
}
