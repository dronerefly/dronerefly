//! Values of a log at their own times, for the formats whose records each come at their own rate:
//! each kind of record is a stream of its own, and only what holds between its records is read at
//! the times of another.

use dronerefly_model::{StateValue, States};

/// Values at times, in seconds since the start of the flight
pub(crate) type Track = Vec<(f64, f64)>;

/// The last value at or before a time, missing before the first
pub(crate) fn held_at(track: &[(f64, f64)], t: f64) -> f64 {
    let after = track.partition_point(|(at, _)| *at <= t);
    after.checked_sub(1).map_or(f64::NAN, |i| track[i].1)
}

/// What an autopilot asks for, up to where it stops asking: it stops the records then, as when
/// the pilot takes over, and the last one doesn't hold until the next
pub(crate) fn until_pauses(t: &[f64], mut values: Vec<f64>) -> Vec<f64> {
    /// Seconds without a record, of ten a second or more
    const PAUSE: f64 = 1.0;
    for (value, times) in values.iter_mut().zip(t.windows(2)) {
        if times[1] - times[0] > PAUSE {
            *value = f64::NAN;
        }
    }
    values
}

/// The latitude and the longitude of a place told in meters north and east of another
pub(crate) fn offset([latitude, longitude]: [f64; 2], north: f64, east: f64) -> [f64; 2] {
    const EARTH_RADIUS: f64 = 6_371_000.0;
    let there = latitude + (north / EARTH_RADIUS).to_degrees();
    // The meridians between the two, as the distances are worked out
    let across = ((latitude + there) / 2.0).to_radians().cos();
    [
        there,
        longitude + (east / EARTH_RADIUS / across).to_degrees(),
    ]
}

/// The changes of a value that holds until the next, within the flight's `0..=end`: one before
/// 0 holds from 0
pub(crate) fn changes(track: &[(f64, f64)], end: f64) -> Track {
    let before = track.iter().rev().find(|(t, _)| *t <= 0.0);
    let within = track.iter().filter(|(t, _)| *t > 0.0 && *t <= end);
    before
        .map(|&(_, value)| (0.0, value))
        .into_iter()
        .chain(within.copied())
        .collect()
}

/// A state from the changes of a value
pub(crate) fn state(track: &[(f64, f64)], value: impl Fn(f64) -> StateValue) -> States {
    let t: Vec<f64> = track.iter().map(|(t, _)| *t).collect();
    States::from_frames(&t, track.iter().map(|(_, v)| value(*v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_holds_from_its_record_and_one_before_the_flight_from_its_start() {
        let track = vec![(-2.0, 1.0), (-1.0, 2.0), (3.0, 4.0), (9.0, 5.0)];
        assert!(held_at(&track, -3.0).is_nan());
        assert_eq!(held_at(&track, 3.0), 4.0);
        assert_eq!(changes(&track, 5.0), [(0.0, 2.0), (3.0, 4.0)]);
    }
}
