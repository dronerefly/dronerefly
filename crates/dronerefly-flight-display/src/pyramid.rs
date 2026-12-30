//! Levels of a series for drawing: each level keeps the lowest and highest value of every 4
//! points of the level below, in time order, so that a long flight draws fast and its peaks stay
//! visible. Built once per channel, as a flight doesn't change once loaded.
//!
//! A gap of the timeline is a missing value between its two records, and no chunk takes in a
//! missing value: the line breaks there at every level, as between the bursts of a gyro logged
//! in batches.

use dronerefly_model::{Timeline, Values};

/// Points of a level grouped into one chunk of the next. Each chunk keeps two points, so a level
/// has half the points of the one below: the level drawn is never much coarser than the room for
/// it, as it would be with bigger chunks.
const FACTOR: usize = 4;
/// Levels above the full series
const LEVELS: usize = 10;

/// A point of a chart: seconds and value, NaN where the value is missing
pub type Point = [f64; 2];

#[derive(Default)]
pub struct Pyramid {
    /// From the full series up, each sorted by time
    levels: Vec<Vec<Point>>,
}

impl Pyramid {
    pub fn new(timeline: &Timeline, series: &Values) -> Self {
        let t = &timeline.t;
        let mut full: Vec<Point> = Vec::with_capacity(t.len() + timeline.gaps().len());
        for (i, &at) in t.iter().enumerate() {
            full.push([at, series.get(i)]);
            if timeline.is_gap(i) {
                full.push([(at + t[i + 1]) / 2.0, f64::NAN]);
            }
        }
        let mut levels = vec![full];
        for _ in 0..LEVELS {
            let below = levels.last().map_or(&[][..], Vec::as_slice);
            if below.len() <= FACTOR * 2 {
                break;
            }
            levels.push(level(below));
        }
        Pyramid { levels }
    }

    /// The points between two times, from the finest level that has at most `max` of them, with
    /// one more on each side so that the line runs to the edges
    pub fn visible(&self, from: f64, to: f64, max: usize) -> &[Point] {
        let mut chosen: &[Point] = &[];
        for level in &self.levels {
            let start = level.partition_point(|p| p[0] < from).saturating_sub(1);
            let end = (level.partition_point(|p| p[0] <= to) + 1).min(level.len());
            chosen = &level[start..end.max(start)];
            if chosen.len() <= max {
                break;
            }
        }
        chosen
    }
}

/// The level above `below`: its runs of known values in chunks, a missing value kept between
/// them, once
fn level(below: &[Point]) -> Vec<Point> {
    let mut level = Vec::with_capacity(below.len() / 2);
    for run in below.split_inclusive(|p| p[1].is_nan()) {
        let (known, missing) = match run.split_last() {
            Some((last, known)) if last[1].is_nan() => (known, Some(*last)),
            _ => (run, None),
        };
        level.extend(known.chunks(FACTOR).flat_map(min_max).flatten());
        let after_missing = level.last().is_some_and(|p: &Point| p[1].is_nan());
        if let Some(missing) = missing.filter(|_| !after_missing) {
            level.push(missing);
        }
    }
    level
}

/// The lowest and highest values of a chunk, in the order they come; one missing value when all
/// are missing, so that the line breaks there
fn min_max(chunk: &[Point]) -> [Option<Point>; 2] {
    let known = chunk.iter().filter(|p| !p[1].is_nan());
    let low = known.clone().min_by(|a, b| a[1].total_cmp(&b[1]));
    let high = known.max_by(|a, b| a[1].total_cmp(&b[1]));
    match (low, high) {
        (Some(low), Some(high)) if low[0] == high[0] => [Some(*low), None],
        (Some(low), Some(high)) if low[0] < high[0] => [Some(*low), Some(*high)],
        (Some(low), Some(high)) => [Some(*high), Some(*low)],
        _ => [Some([chunk[0][0], f64::NAN]), None],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pyramid(values: Vec<f32>) -> Pyramid {
        let t = (0..values.len()).map(|i| i as f64).collect();
        Pyramid::new(&Timeline::new(t), &Values::F32(values))
    }

    #[test]
    fn a_long_series_keeps_its_peaks() {
        let mut values = vec![1.0; 10_000];
        values[5_000] = 50.0;
        values[7_000] = -20.0;
        let pyramid = pyramid(values);
        let points = pyramid.visible(0.0, 10_000.0, 500);
        assert!(points.len() <= 500);
        assert!(points.iter().any(|p| p[1] == 50.0));
        assert!(points.iter().any(|p| p[1] == -20.0));
        assert!(points.windows(2).all(|w| w[0][0] <= w[1][0]));
    }

    #[test]
    fn a_short_range_shows_every_point_and_one_beyond() {
        let pyramid = pyramid((0..1000).map(|i| i as f32).collect());
        let points = pyramid.visible(100.0, 110.0, 500);
        assert_eq!(points.first().map(|p| p[0]), Some(99.0));
        assert_eq!(points.last().map(|p| p[0]), Some(111.0));
    }

    #[test]
    fn the_line_breaks_at_a_gap_at_every_level() {
        // Bursts of 1000 records a second, apart by a second
        let t: Vec<f64> = (0..20_000)
            .map(|i| (i / 1000) as f64 * 2.0 + (i % 1000) as f64 / 1000.0)
            .collect();
        let values = (0..t.len()).map(|i| (i % 7) as f32).collect();
        let pyramid = Pyramid::new(&Timeline::new(t), &Values::F32(values));
        for max in [50, 200, 1000, 5000, 30_000] {
            let points = pyramid.visible(0.0, 40.0, max);
            let breaks = points.iter().filter(|p| p[1].is_nan()).count();
            assert_eq!(breaks, 19, "{max}");
            assert!(points.windows(2).all(|w| w[0][0] <= w[1][0]));
        }
    }

    #[test]
    fn missing_values_stay_missing() {
        let mut values = vec![f32::NAN; 2000];
        values[1000..].fill(3.0);
        let pyramid = pyramid(values);
        let points = pyramid.visible(0.0, 2000.0, 300);
        assert!(points.iter().any(|p| p[1].is_nan()));
        assert!(points.iter().any(|p| p[1] == 3.0));
    }
}
