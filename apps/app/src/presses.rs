//! The double clicks of what is dragged too, whose events don't count the clicks.

use std::cell::Cell;
use std::time::Duration;

use dronerefly_flight_drawing::hands::{DOUBLE, STILL};
use nsh_core::time::{Instant, now};

/// When the last press was, unless it became a drag
#[derive(Default)]
pub struct Presses(Cell<Option<Instant>>);

impl Presses {
    /// Whether this press is the second of a double click
    pub fn press(&self) -> bool {
        let now = now();
        let last = self.0.replace(Some(now));
        let most = Duration::from_secs_f64(DOUBLE / 1000.0);
        last.is_some_and(|last| now.saturating_duration_since(last) < most)
    }

    /// The pointer went this far since the press, in points
    pub fn drag(&self, by: f32) {
        if by.abs() > STILL {
            self.0.set(None);
        }
    }
}
