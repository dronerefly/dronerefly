//! Two fingers on a touch screen, which only tells where each one is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dronerefly_flight_drawing::hands::NEAR;
use nsh_core::prelude::*;
use nsh_core::{PointerType, TouchEvent, TouchPhase};

/// Where two fingers are in a view, in points
pub type Two = [[f32; 2]; 2];

/// Milliseconds after the first finger within which a second one makes a gesture of two: what the
/// first one did wasn't meant
const TOGETHER: f64 = 400.0;

pub fn apart([a, b]: Two) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// How much farther apart they are than before
pub fn spread(before: Two, now: Two) -> f32 {
    apart(now).max(NEAR) / apart(before).max(NEAR)
}

/// Whether two fingers have the view: what one of them does is left aside until both are lifted
#[derive(Clone, Default)]
pub struct Fingers(Rc<Cell<bool>>);

impl Fingers {
    pub fn are_two(&self) -> bool {
        self.0.get()
    }
}

/// What two fingers do, from where they went down
type Follows = Box<dyn FnMut(Two)>;

struct Gesture {
    ids: [u32; 2],
    follows: Follows,
}

/// Follows two fingers over `view`. `begin` is told where they went down, and whether both did
/// together; what it gives is told each of their moves.
pub fn two_fingers(
    view: View,
    fingers: &Fingers,
    begin: impl Fn(Two, bool) -> Follows + 'static,
) -> View {
    let held = fingers.0.clone();
    let gesture = RefCell::new(None::<Gesture>);
    let first = Cell::new(f64::NEG_INFINITY);
    view.on_touch(move |event: &TouchEvent| {
        let points: Vec<_> = event
            .points
            .iter()
            .filter(|point| point.pointer_type == PointerType::Touch)
            .map(|point| (point.id, [point.location.x.0, point.location.y.0], point))
            .collect();
        match event.phase {
            TouchPhase::Start => match points.as_slice() {
                [_] => first.set(event.timestamp),
                [(a, from, one), (b, to, other)] => {
                    held.set(true);
                    let at_once = one.changed && other.changed;
                    let together = at_once || event.timestamp - first.get() < TOGETHER;
                    *gesture.borrow_mut() = Some(Gesture {
                        ids: [*a, *b],
                        follows: begin([*from, *to], together),
                    });
                }
                _ => {}
            },
            TouchPhase::Move => {
                if let Some(gesture) = gesture.borrow_mut().as_mut() {
                    let at = gesture.ids.map(|id| {
                        let point = points.iter().find(|(other, ..)| *other == id);
                        point.map(|(_, at, _)| *at)
                    });
                    if let [Some(a), Some(b)] = at {
                        (gesture.follows)([a, b]);
                    }
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                *gesture.borrow_mut() = None;
                if points.iter().all(|(.., point)| point.changed) {
                    held.set(false);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_apart_make_it_bigger() {
        let at = |x: f32| [[0.0, 0.0], [x, 0.0]];
        assert_eq!(spread(at(100.0), at(150.0)), 1.5);
        assert_eq!(spread(at(2.0), at(12.0)), 1.0);
    }
}
