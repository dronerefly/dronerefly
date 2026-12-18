//! Values recorded at their own times, sampled at the frames of the flight, ten times a second:
//! for the formats whose records each come at their own rate.

use dronerefly_model::rotation;

/// Seconds between two frames
pub(crate) const STEP: f64 = 0.1;
/// Seconds between two records of a value beyond which it is missing between them
pub(crate) const MAX_GAP: f64 = 3.0;

/// Values at times, in seconds since the first frame
pub(crate) type Track = Vec<(f64, f64)>;

/// The times of the frames
pub(crate) fn times(frames: usize) -> Vec<f64> {
    (0..frames).map(|i| i as f64 * STEP).collect()
}

/// The first frame at or after a time
pub(crate) fn frame_at(t: f64) -> usize {
    (t / STEP).ceil().max(0.0) as usize
}

/// The values at each frame, in a line between the records around
pub(crate) fn sampled(frames: usize, track: &Track) -> Vec<f64> {
    at_frames(frames, track, f64::NAN, |a, b, ratio| a + (b - a) * ratio)
}

/// Angles at each frame, the short way round between the records around
pub(crate) fn angles(frames: usize, track: &Track) -> Vec<f64> {
    at_frames(frames, track, f64::NAN, turned)
}

/// The angle a `ratio` of the way from `a` to `b`, the short way round
fn turned(a: f64, b: f64, ratio: f64) -> f64 {
    let turn = (b - a + 180.0).rem_euclid(360.0) - 180.0;
    a + turn * ratio
}

/// The roll, pitch and yaw at each frame, in degrees: the shortest turn between the records
/// around, as through a flip; each angle on its own where the yaw is missing. Roll, pitch and
/// yaw in their own series
pub(crate) fn attitudes(frames: usize, track: &[(f64, [f64; 3])]) -> [Vec<f64>; 3] {
    let attitudes = at_frames(frames, track, [f64::NAN; 3], |a, b, ratio| {
        if a.iter().chain(&b).all(|v| v.is_finite()) {
            return rotation::between(a, b, ratio);
        }
        [
            turned(a[0], b[0], ratio),
            a[1] + (b[1] - a[1]) * ratio,
            turned(a[2], b[2], ratio),
        ]
    });
    // Within a half turn, as the log gives it
    let roll = |a: &[f64; 3]| (a[0] + 180.0).rem_euclid(360.0) - 180.0;
    [
        attitudes.iter().map(roll).collect(),
        attitudes.iter().map(|a| a[1]).collect(),
        attitudes.iter().map(|a| a[2]).collect(),
    ]
}

fn at_frames<T: Copy>(
    frames: usize,
    track: &[(f64, T)],
    missing: T,
    between: impl Fn(T, T, f64) -> T,
) -> Vec<T> {
    let mut values = vec![missing; frames];
    if track.is_empty() {
        return values;
    }
    let mut next = 0;
    for (frame, value) in values.iter_mut().enumerate() {
        let t = frame as f64 * STEP;
        while next < track.len() && track[next].0 < t {
            next += 1;
        }
        // The record at the time, else those before and after it
        if let Some(&(_, at)) = track.get(next).filter(|(at, _)| *at == t) {
            *value = at;
            continue;
        }
        let (Some(before), Some(after)) = (next.checked_sub(1), track.get(next)) else {
            continue;
        };
        let (a, b) = (track[before], *after);
        if b.0 - a.0 <= MAX_GAP {
            *value = between(a.1, b.1, (t - a.0) / (b.0 - a.0));
        }
    }
    values
}

/// The last value at or before each frame, the first one before it
pub(crate) fn held(frames: usize, track: &Track) -> Vec<f64> {
    let mut values = Vec::with_capacity(frames);
    let mut next = 0;
    for frame in 0..frames {
        let t = frame as f64 * STEP;
        while next < track.len() && track[next].0 <= t {
            next += 1;
        }
        let at = next.checked_sub(1).or((!track.is_empty()).then_some(0));
        values.push(at.map_or(f64::NAN, |at| track[at].1));
    }
    values
}

/// The last value at or before each frame, missing before the first
pub(crate) fn held_from(frames: usize, track: &Track) -> Vec<f64> {
    let mut values = held(frames, track);
    let first = track.first().map_or(f64::INFINITY, |(t, _)| *t);
    values
        .iter_mut()
        .take(frame_at(first))
        .for_each(|v| *v = f64::NAN);
    values
}
