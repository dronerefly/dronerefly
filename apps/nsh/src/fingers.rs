//! Two fingers on a touch screen, which only tells where each one is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nsh_core::prelude::*;
use nsh_core::{PointerType, TouchEvent, TouchPhase};

/// Where two fingers are in a view, in points
pub type Two = [[f32; 2]; 2];

/// Milliseconds after the first finger within which a second one makes a gesture of two: what the
/// first one did wasn't meant
const TOGETHER: f64 = 400.0;
/// Points between two fingers under which they say nothing of a size
const NEAR: f32 = 24.0;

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
    pub fn new(two: Two, [left, right]: [f32; 2], (from, to): (f64, f64)) -> Held {
        let width = (right - left).max(1.0);
        let mut at = two.map(|[x, _]| x);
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
    pub fn shows(&self, two: Two) -> (f64, f64) {
        let mut at = two.map(|[x, _]| x);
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

    fn close((a, b): (f64, f64), (c, d): (f64, f64)) -> bool {
        (a - c).abs() < 1e-3 && (b - d).abs() < 1e-3
    }

    #[test]
    fn what_is_under_each_finger_stays_there() {
        let held = Held::new([[150.0, 0.0], [250.0, 40.0]], [50.0, 450.0], (100.0, 500.0));
        assert!(close(
            held.shows([[150.0, 9.0], [250.0, 9.0]]),
            (100.0, 500.0)
        ));
        // Twice as far apart around the same place, whichever comes first
        assert!(close(
            held.shows([[300.0, 0.0], [100.0, 0.0]]),
            (175.0, 375.0)
        ));
        // Together to the right: what comes before shows
        assert!(close(
            held.shows([[170.0, 0.0], [270.0, 0.0]]),
            (80.0, 480.0)
        ));
    }

    #[test]
    fn fingers_one_over_the_other_only_move_the_time() {
        let held = Held::new([[200.0, 0.0], [205.0, 90.0]], [0.0, 400.0], (0.0, 400.0));
        let (from, to) = held.shows([[120.0, 0.0], [285.0, 90.0]]);
        assert!((to - from - 400.0).abs() < 1e-3);
    }

    #[test]
    fn fingers_apart_make_it_bigger() {
        let at = |x: f32| [[0.0, 0.0], [x, 0.0]];
        assert_eq!(spread(at(100.0), at(150.0)), 1.5);
        assert_eq!(spread(at(2.0), at(12.0)), 1.0);
    }
}
