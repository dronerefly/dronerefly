//! Two fingers of a touchpad that turn the map.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use nsh_core::element::{AnimatedValue, GestureEvent};
use nsh_core::prelude::*;

use super::Map;

/// Degrees two fingers turn before the map does: those of a pinch turn a little too
const SLACK: f32 = 5.0;
/// Between two looks at the angle: nothing tells that it changed
const STEP: Duration = Duration::from_millis(8);

/// A turn of two fingers, in degrees clockwise
pub struct Twist {
    /// The angle it started from: it goes on from one turn to the next
    from: f32,
    /// How far from it the map starts to turn
    slack: f32,
    /// What the map followed up to, once it does
    done: Option<f32>,
}

impl Twist {
    fn new(from: f32) -> Twist {
        Twist::past(from, SLACK)
    }

    /// A turn followed once it is past `slack`
    pub fn past(from: f32, slack: f32) -> Twist {
        Twist {
            from,
            slack,
            done: None,
        }
    }

    /// How much more the map turns, the fingers now at `angle`
    pub fn step(&mut self, angle: f32) -> f32 {
        if self.done.is_none() && (angle - self.from).abs() < self.slack {
            return 0.0;
        }
        // From where it starts to follow, without a jump
        angle - self.done.replace(angle).unwrap_or(angle)
    }
}

/// Turns the map as two fingers do over `view`
pub fn turned_by(view: View, map: &Rc<Map>) -> View {
    let value: AnimatedValue = animated_value(0.0);
    let map = map.clone();
    // The angle last seen, and which turn is going on: none between two
    let last = Rc::new(Cell::new(0.0));
    let (turns, going) = (Cell::new(0_u32), Rc::new(Cell::new(None)));
    let ended = going.clone();
    view.rotation_value(&value)
        .on_rotation_start(move |_: &GestureEvent<Radians>| {
            let turn = Some(turns.replace(turns.get().wrapping_add(1)));
            going.set(turn);
            let mut twist = Twist::new(last.get());
            let (map, last, going) = (map.clone(), last.clone(), going.clone());
            spawn(async move {
                loop {
                    // Once more after its end, for the last of it
                    let is_over = going.get() != turn;
                    let angle = value.value().await;
                    last.set(angle);
                    let by = twist.step(angle);
                    // Those of a screen are followed one by one
                    if !map.fingers.are_two() {
                        map.turn(by);
                    }
                    if is_over {
                        break;
                    }
                    timer(STEP).await;
                }
                map.gesture(|gestures| gestures.released = true);
            });
        })
        .on_rotation_end(move |_: &GestureEvent<Radians>| ended.set(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_turns_once_the_fingers_clearly_do_without_a_jump() {
        let mut twist = Twist::new(90.0);
        assert_eq!(twist.step(93.0), 0.0);
        assert_eq!(twist.step(96.0), 0.0);
        assert_eq!(twist.step(100.0), 4.0);
        // Back under the slack, it still follows
        assert_eq!(twist.step(92.0), -8.0);
        assert_eq!(twist.step(92.0), 0.0);
    }
}
