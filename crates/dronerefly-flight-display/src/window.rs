//! The time a chart shows and the places of its scales, as numbers.

/// The time shown around the playhead, in seconds, until the user changes it
pub const FOLLOW_SPAN: f64 = 60.0;

/// The time shown around the `playhead` while it plays: `span` long with the playhead in the
/// middle, but never past the ends of the flight
pub fn following(playhead: f64, span: f64, start: f64, end: f64) -> (f64, f64) {
    let from = (playhead - span / 2.0).clamp(start, (end - span).max(start));
    (from, from + span)
}

/// The time from `from` to `to` moved into the flight, from `start` to `end`, and cut to it
pub fn within(from: f64, to: f64, start: f64, end: f64) -> (f64, f64) {
    let span = (to - from).min(end - start);
    let from = from.clamp(start, (end - span).max(start));
    (from, from + span)
}

/// From the values of the right scale to the place on the left one they are drawn at, and back
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rescale {
    pub right: (f64, f64),
    pub left: (f64, f64),
}

impl Rescale {
    pub fn to_left(self, value: f64) -> f64 {
        let (r0, r1) = self.right;
        let (l0, l1) = self.left;
        l0 + (value - r0) * (l1 - l0) / (r1 - r0)
    }

    pub fn to_right(self, value: f64) -> f64 {
        let (r0, r1) = self.right;
        let (l0, l1) = self.left;
        r0 + (value - l0) * (r1 - r0) / (l1 - l0)
    }
}

/// The labels of a scale whose marks fall anywhere, as the right one's: decimals enough for a
/// step between them
pub fn decimals_for(span: f64) -> usize {
    let step = (span / 5.0).abs();
    if step >= 10.0 || step == 0.0 || !step.is_finite() {
        0
    } else {
        (-step.log10().floor()).clamp(0.0, 4.0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn following_keeps_the_playhead_in_the_middle_but_the_flight_in_view() {
        assert_eq!(following(100.0, 60.0, 0.0, 600.0), (70.0, 130.0));
        assert_eq!(following(10.0, 60.0, 0.0, 600.0), (0.0, 60.0));
        assert_eq!(following(590.0, 60.0, 0.0, 600.0), (540.0, 600.0));
        assert_eq!(following(20.0, 60.0, 0.0, 40.0), (0.0, 60.0));
    }

    #[test]
    fn the_time_shown_stays_within_the_flight() {
        assert_eq!(within(100.0, 160.0, 0.0, 600.0), (100.0, 160.0));
        assert_eq!(within(-20.0, 40.0, 0.0, 600.0), (0.0, 60.0));
        assert_eq!(within(580.0, 640.0, 0.0, 600.0), (540.0, 600.0));
        assert_eq!(within(-100.0, 900.0, 0.0, 600.0), (0.0, 600.0));
    }

    #[test]
    fn the_right_scale_is_drawn_over_the_left_one_and_read_back() {
        let scale = Rescale {
            right: (70.0, 90.0),
            left: (0.0, 10.0),
        };
        assert_eq!(scale.to_left(80.0), 5.0);
        assert_eq!(scale.to_right(scale.to_left(73.0)), 73.0);
        assert_eq!((decimals_for(20.0), decimals_for(0.3)), (0, 2));
    }
}
