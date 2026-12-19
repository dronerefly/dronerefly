use std::ops::Range;

use serde::Serialize;

/// A gap is longer than this many usual intervals between records
const GAP_FACTOR: f64 = 3.0;

/// The times of the records of a sampled stream, and its gaps
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Timeline {
    /// Seconds since the flight's time 0: never goes back
    pub t: Vec<f64>,
    /// Records around a missing stretch, worked out from `t`: `gap.start` is the last record
    /// before the gap, `gap.end` the first after it
    gaps: Vec<Range<usize>>,
}

impl Timeline {
    /// A timeline from the times of the records, which must not go back: checked when the flight
    /// is built
    pub fn new(t: Vec<f64>) -> Self {
        let gaps = gaps(&t);
        Timeline { t, gaps }
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    /// Seconds from the first to the last record
    pub fn duration(&self) -> f64 {
        match (self.t.first(), self.t.last()) {
            (Some(first), Some(last)) => last - first,
            _ => 0.0,
        }
    }

    /// Index of the last record at or before `t`, none before the first one
    pub fn frame_at(&self, t: f64) -> Option<usize> {
        self.t.partition_point(|&time| time <= t).checked_sub(1)
    }

    /// Whether records `i` and `i + 1` are on both sides of a gap
    pub fn is_gap(&self, i: usize) -> bool {
        self.gaps.binary_search_by_key(&i, |gap| gap.start).is_ok()
    }

    /// The gaps, in order
    pub fn gaps(&self) -> &[Range<usize>] {
        &self.gaps
    }

    /// The gaps as spans of time
    pub fn gap_spans(&self) -> impl Iterator<Item = Range<f64>> + '_ {
        self.gaps
            .iter()
            .map(|gap| self.t[gap.start]..self.t[gap.end])
    }
}

/// Intervals between records longer than a few usual intervals
fn gaps(t: &[f64]) -> Vec<Range<usize>> {
    let mut intervals: Vec<f64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    if intervals.is_empty() {
        return Vec::new();
    }
    intervals.sort_by(f64::total_cmp);
    let usual = intervals[intervals.len() / 2];
    if usual.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return Vec::new();
    }
    t.windows(2)
        .enumerate()
        .filter(|(_, w)| w[1] - w[0] > usual * GAP_FACTOR)
        .map(|(i, _)| i..i + 1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_are_the_intervals_much_longer_than_the_usual_one() {
        let timeline = Timeline::new(vec![0.0, 0.1, 0.2, 0.3, 1.5, 1.6, 1.7]);
        assert_eq!(timeline.gaps(), vec![3..4]);
        assert!(timeline.is_gap(3) && !timeline.is_gap(2));
        assert_eq!(timeline.gap_spans().collect::<Vec<_>>(), [0.3..1.5]);
    }

    #[test]
    fn frame_at_is_the_last_record_at_or_before() {
        let timeline = Timeline::new(vec![0.0, 0.1, 0.2]);
        assert_eq!(timeline.frame_at(-1.0), None);
        assert_eq!(timeline.frame_at(0.0), Some(0));
        assert_eq!(timeline.frame_at(0.15), Some(1));
        assert_eq!(timeline.frame_at(9.0), Some(2));
    }
}
