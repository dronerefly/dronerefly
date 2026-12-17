//! How far the aircraft flew: from its speed, and from its positions where those show the speed is
//! wrong, as on an aircraft carried by the wind without knowing it.

use crate::summary::meters_apart;
use crate::timeline::Timeline;
use crate::Series;

/// Seconds over which the positions are compared with the speed: long enough for their trembling
/// not to count
const WINDOW: f64 = 5.0;
/// Meters per second the positions must move faster than the speed tells
const EXCESS: f64 = 1.0;
/// Windows in a row that must agree: a position corrected at once is wrong in one only
const IN_A_ROW: usize = 3;

/// Meters flown since the first frame
pub(crate) fn distance_traveled(
    timeline: &Timeline,
    speed: &Series,
    positions: Option<(&Series, &Series)>,
) -> Vec<f32> {
    let frames = timeline.len();
    let elapsed = |i: usize| timeline.t[i] - timeline.t[i - 1];
    // What each frame adds, by trapezoids: nothing across a gap nor beside a missing speed
    let mut steps: Vec<f64> = (0..frames)
        .map(|i| {
            if i == 0 || timeline.is_gap(i - 1) {
                return 0.0;
            }
            let step = (speed.get(i - 1) + speed.get(i)) / 2.0 * elapsed(i);
            if step.is_nan() {
                0.0
            } else {
                step
            }
        })
        .collect();

    if let Some((latitude, longitude)) = positions {
        let position = |i: usize| [latitude.get(i), longitude.get(i)];
        let located = |i: usize| position(i).iter().all(|v| !v.is_nan());
        // Across the gaps too: short ones are many on some phones, and the positions on both sides
        // of one tell how far the aircraft went. Windows whose positions move faster than the speed, in a row: each with its straight line
        let mut wrong: Vec<(usize, usize, f64)> = Vec::new();
        let sums: Vec<f64> = steps
            .iter()
            .scan(0.0, |sum, step| {
                *sum += step;
                Some(*sum)
            })
            .collect();
        let mut mend = |wrong: &mut Vec<(usize, usize, f64)>| {
            if wrong.len() >= IN_A_ROW {
                for &(start, end, straight) in wrong.iter() {
                    let pace = straight / (timeline.t[end] - timeline.t[start]);
                    let window = steps.iter_mut().enumerate().take(end + 1).skip(start + 1);
                    for (i, step) in window {
                        *step = pace * elapsed(i);
                    }
                }
            }
            wrong.clear();
        };
        let mut start = 0;
        for i in 1..frames {
            if !located(i) || !located(start) {
                mend(&mut wrong);
                start = i;
                continue;
            }
            let time = timeline.t[i] - timeline.t[start];
            if time < WINDOW {
                continue;
            }
            let straight = meters_apart(position(start), position(i));
            if straight > sums[i] - sums[start] + EXCESS * time {
                wrong.push((start, i, straight));
            } else {
                mend(&mut wrong);
            }
            start = i;
        }
        mend(&mut wrong);
    }

    let mut total = 0.0;
    let mut sum = |step: f64| {
        total += step;
        total as f32
    };
    steps.into_iter().map(&mut sum).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meters flown at the end of a flight of a frame per second, whose speed is always 1 m/s
    fn flown(north: impl Fn(usize) -> f64) -> f64 {
        let frames = 41;
        let timeline = Timeline::new(None, (0..frames).map(|i| i as f64).collect());
        let speed = Series::F32(vec![1.0; frames]);
        let meter = 1.0 / 6_371_000.0_f64.to_radians();
        let latitude = Series::F64((0..frames).map(|i| 45.0 + north(i) * meter).collect());
        let longitude = Series::F64(vec![6.0; frames]);
        let flown = distance_traveled(&timeline, &speed, Some((&latitude, &longitude)));
        f64::from(flown[frames - 1])
    }

    #[test]
    fn the_positions_count_where_they_move_faster_than_the_speed() {
        // As the speed says, and a little faster
        assert!((flown(|i| i as f64) - 40.0).abs() < 0.1);
        assert!((flown(|i| i as f64 * 1.5) - 40.0).abs() < 0.1);
        // Carried by the wind for the last 20 s
        let carried = flown(|i| i.min(20) as f64 + 8.0 * i.saturating_sub(20) as f64);
        assert!((carried - 180.0).abs() < 0.5, "{carried}");
        // Positions that go on from the other end of the field aren't a flight to there
        let moved = flown(|i| if i < 20 { i as f64 } else { i as f64 + 300.0 });
        assert!((moved - 40.0).abs() < 0.1, "{moved}");
        assert!((flown(|_| f64::NAN) - 40.0).abs() < 0.1);
    }
}
