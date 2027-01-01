//! Two fingers of a touchpad that turn the map.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use dronerefly_flight_drawing::map::twist::Twist;
use nsh_core::element::{AnimatedValue, GestureEvent};
use nsh_core::prelude::*;

use super::{Map, Moves};

/// Between two looks at the angle: nothing tells that it changed
const STEP: Duration = Duration::from_millis(8);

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
                        map.gesture(|moves| moves.turn(by));
                    }
                    if is_over {
                        break;
                    }
                    timer(STEP).await;
                }
                map.gesture(Moves::release);
            });
        })
        .on_rotation_end(move |_: &GestureEvent<Radians>| ended.set(None))
}
