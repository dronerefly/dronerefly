//! How fast a value changes, for the speeds a log doesn't have: from the positions and the height.

use crate::timeline::Timeline;

/// Seconds before and after a frame over which its rate is taken. Against the recorded speeds of
/// 133 real flights, shorter ones let the trembling of the positions through, and longer ones
/// flatten the highest speeds.
const AROUND: f64 = 1.0;
/// The shortest time that tells a rate, in seconds
const SHORTEST: f64 = 0.5;

/// The change per second of each value of a frame between the first and the last frames around it
/// that have them, NaN where they are too close: never across a gap
pub(crate) fn rates<const N: usize>(
    timeline: &Timeline,
    values: impl Fn(usize) -> [f64; N],
) -> Vec<[f64; N]> {
    let frames = timeline.len();
    let t = &timeline.t;
    let known = |i: usize| values(i).iter().all(|v| !v.is_nan());
    let rate = |i: usize| {
        // The frames next to it at least, in the logs of a row every few seconds
        let (mut first, mut last) = (i, i);
        while first > 0
            && !timeline.is_gap(first - 1)
            && (first == i || t[i] - t[first - 1] <= AROUND)
        {
            first -= 1;
        }
        while last + 1 < frames
            && !timeline.is_gap(last)
            && (last == i || t[last + 1] - t[i] <= AROUND)
        {
            last += 1;
        }
        let first = (first..=i).find(|&i| known(i))?;
        let last = (i..=last).rev().find(|&i| known(i))?;
        let time = t[last] - t[first];
        let (from, to) = (values(first), values(last));
        (time >= SHORTEST).then(|| std::array::from_fn(|n| (to[n] - from[n]) / time))
    };
    (0..frames)
        .map(|i| rate(i).unwrap_or([f64::NAN; N]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates_of(t: Vec<f64>, values: &[f64]) -> Vec<f64> {
        let rates = rates(&Timeline::new(None, t), |i| [values[i]]);
        rates.into_iter().map(|[rate]| rate).collect()
    }

    #[test]
    fn a_rate_is_taken_over_the_second_before_and_after() {
        let t = (0..9).map(|i| f64::from(i) * 0.5).collect();

        // Up by 4 at once in the middle
        let rates = rates_of(t, &[0.0, 0.0, 0.0, 0.0, 4.0, 4.0, 4.0, 4.0, 4.0]);

        assert_eq!(rates, [0.0, 0.0, 2.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn slow_logs_take_the_frames_next_to_each() {
        let rates = rates_of(vec![0.0, 3.0, 6.0], &[0.0, 3.0, 12.0]);

        assert_eq!(rates, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn nothing_is_taken_across_a_gap_nor_from_a_missing_value() {
        let t = vec![0.0, 1.0, 2.0, 20.0, 21.0, 22.0];

        let rates = rates_of(t, &[0.0, 1.0, f64::NAN, 50.0, 51.0, 52.0]);

        assert_eq!(rates[..2], [1.0, 1.0]);
        assert!(rates[2].is_nan());
        assert_eq!(rates[3..], [1.0, 1.0, 1.0]);
    }
}
