//! The time a view shows, and where each moment is across it.

use dronerefly_flight_display::window::within;

use crate::hands::NEAR;

/// Seconds a view shows at the least
const SHORTEST: f64 = 2.0;

/// From a second to another, within a flight that lasts `end`
pub fn shown(from: f64, to: f64, end: f64) -> (f64, f64) {
    let span = (to - from).clamp(SHORTEST.min(end), end);
    within(from, from + span, 0.0, end)
}

/// Less time or more, `at` staying where it is
pub fn zoomed((from, to): (f64, f64), factor: f64, at: f64, end: f64) -> (f64, f64) {
    shown(at - (at - from) * factor, at + (to - at) * factor, end)
}

/// Times across a width
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Across {
    pub left: f32,
    pub right: f32,
    pub from: f64,
    pub to: f64,
}

impl Across {
    pub fn x(&self, t: f64) -> f32 {
        let share = (t - self.from) / (self.to - self.from).max(1e-9);
        self.left + (self.right - self.left) * share as f32
    }

    pub fn t(&self, x: f32) -> f64 {
        let share = (x - self.left) / (self.right - self.left).max(1.0);
        self.from + (self.to - self.from) * f64::from(share)
    }

    /// The round times to write, far enough from each other
    pub fn ticks(&self) -> Vec<f64> {
        const STEPS: [f64; 13] = [
            1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0, 1800.0, 3600.0,
        ];
        /// Points for a time
        const ROOM: f32 = 80.0;
        let most = f64::from(((self.right - self.left) / ROOM).max(1.0));
        let step = STEPS
            .into_iter()
            .find(|step| (self.to - self.from) / step <= most)
            .unwrap_or(STEPS[STEPS.len() - 1]);
        let first = (self.from / step).ceil() as i64;
        let last = (self.to / step).floor() as i64;
        (first..=last).map(|i| i as f64 * step).collect()
    }
}

/// What two fingers hold along an axis: each keeps the value it went down on
#[derive(Debug, Clone, Copy)]
pub struct Held {
    values: [f64; 2],
    at: [f32; 2],
    /// Where the axis starts, how wide it is and what it showed
    left: f32,
    width: f32,
    shown: f64,
}

impl Held {
    /// The axis shows from `from` to `to` between `left` and `right`
    pub fn new(mut at: [f32; 2], [left, right]: [f32; 2], (from, to): (f64, f64)) -> Held {
        let width = (right - left).max(1.0);
        at.sort_by(f32::total_cmp);
        let shown = to - from;
        let value = |x: f32| from + f64::from((x - left) / width) * shown;
        Held {
            values: at.map(value),
            at,
            left,
            width,
            shown,
        }
    }

    /// What the axis shows with the fingers there
    pub fn shows(&self, mut at: [f32; 2]) -> (f64, f64) {
        at.sort_by(f32::total_cmp);
        let before = self.at[1] - self.at[0];
        // One over the other, they only move it
        let scale = match before < NEAR {
            true => 1.0,
            false => f64::from((at[1] - at[0]).max(8.0) / before),
        };
        let shown = self.shown / scale;
        let middle = (self.values[0] + self.values[1]) / 2.0;
        let x = (at[0] + at[1]) / 2.0 - self.left;
        let from = middle - f64::from(x / self.width) * shown;
        (from, from + shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_written_are_round_and_apart() {
        let across = Across {
            left: 0.0,
            right: 400.0,
            from: 12.0,
            to: 190.0,
        };
        assert_eq!(across.ticks(), [60.0, 120.0, 180.0]);
        assert_eq!(across.x(across.t(130.0)).round(), 130.0);
    }

    #[test]
    fn what_is_shown_stays_within_the_flight() {
        assert_eq!(shown(-10.0, 50.0, 300.0), (0.0, 60.0));
        assert_eq!(shown(290.0, 350.0, 300.0), (240.0, 300.0));
        assert_eq!(shown(10.0, 10.5, 300.0), (10.0, 12.0));
        // A flight shorter than the least
        assert_eq!(shown(0.0, 9.0, 1.0), (0.0, 1.0));
        assert_eq!(zoomed((0.0, 100.0), 0.5, 50.0, 100.0), (25.0, 75.0));
        assert_eq!(zoomed((25.0, 75.0), 9.0, 50.0, 100.0), (0.0, 100.0));
    }

    fn close((a, b): (f64, f64), (c, d): (f64, f64)) -> bool {
        (a - c).abs() < 1e-3 && (b - d).abs() < 1e-3
    }

    #[test]
    fn what_is_under_each_finger_stays_there() {
        let held = Held::new([150.0, 250.0], [50.0, 450.0], (100.0, 500.0));
        assert!(close(held.shows([150.0, 250.0]), (100.0, 500.0)));
        // Twice as far apart around the same place, whichever comes first
        assert!(close(held.shows([300.0, 100.0]), (175.0, 375.0)));
        // Together to the right: what comes before shows
        assert!(close(held.shows([170.0, 270.0]), (80.0, 480.0)));
    }

    #[test]
    fn fingers_one_over_the_other_only_move_the_time() {
        let held = Held::new([200.0, 205.0], [0.0, 400.0], (0.0, 400.0));
        let (from, to) = held.shows([120.0, 285.0]);
        assert!((to - from - 400.0).abs() < 1e-3);
    }
}
