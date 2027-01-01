//! The keys and the wheel of the browser, apart from it so that it is tested natively.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_session::{Direction, Stop};

/// How far an arrow moves the playhead, in seconds
const STEP: f64 = 10.0;

/// What a key does to the playback
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shortcut {
    /// Plays, or pauses
    Toggle,
    Move(f64),
    Step(Direction, Stop),
}

/// What a `KeyboardEvent.key` does: nothing with Ctrl or Cmd, which are the browser's
pub fn shortcut(key: &str, shift: bool, alt: bool, command: bool) -> Option<Shortcut> {
    if command {
        return None;
    }
    let (direction, sign) = match key {
        " " if !shift && !alt => return Some(Shortcut::Toggle),
        "ArrowLeft" => (Direction::Previous, -1.0),
        "ArrowRight" => (Direction::Next, 1.0),
        _ => return None,
    };
    match (shift, alt) {
        (false, false) => Some(Shortcut::Move(sign * STEP)),
        (true, false) => Some(Shortcut::Step(direction, Stop::Event)),
        (false, true) => Some(Shortcut::Step(direction, Stop::FlightMode)),
        (true, true) => None,
    }
}

/// The points of a turn of the wheel, of a `WheelEvent.deltaMode`
pub fn points(delta: f64, mode: u32) -> f32 {
    let unit = match mode {
        0 => 1.0,
        1 => 20.0,
        _ => 400.0,
    };
    (delta * unit) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrows_move_and_step() {
        let of = |key, shift, alt| shortcut(key, shift, alt, false);
        assert_eq!(of(" ", false, false), Some(Shortcut::Toggle));
        assert_eq!(of("ArrowLeft", false, false), Some(Shortcut::Move(-10.0)));
        let event = Shortcut::Step(Direction::Next, Stop::Event);
        assert_eq!(of("ArrowRight", true, false), Some(event));
        let mode = Shortcut::Step(Direction::Previous, Stop::FlightMode);
        assert_eq!(of("ArrowLeft", false, true), Some(mode));
        assert_eq!(of("a", false, false), None);
        assert_eq!(shortcut("ArrowLeft", false, false, true), None);
    }

    #[test]
    fn a_line_of_the_wheel_is_several_points() {
        assert_eq!(points(3.0, 0), 3.0);
        assert_eq!(points(3.0, 1), 60.0);
    }
}
