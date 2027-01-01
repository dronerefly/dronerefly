//! What the pointer and the fingers do in a view along the time: a drag moves the playhead, the
//! wheel or a pinch shows less time or more, a double click all of it.

use crate::time::{shown, zoomed, Across, Held};

/// Points between two fingers under which they say nothing of a size
pub const NEAR: f32 = 24.0;
/// Where two fingers are in a view, in points
pub type Two = [[f32; 2]; 2];
/// Milliseconds between the two presses of a double click, at most
pub const DOUBLE: f64 = 300.0;
/// Points a press moves at most: farther it is a drag, and no part of a double click
pub const STILL: f32 = 4.0;
/// From the playhead, to be on it
const ON: f32 = 5.0;

pub fn apart([a, b]: Two) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// How much farther apart they are than before
pub fn spread(before: Two, now: Two) -> f32 {
    apart(now).max(NEAR) / apart(before).max(NEAR)
}

/// An event of the host, its places across the view
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// At a time in milliseconds
    Press {
        x: f32,
        at: f64,
    },
    Drag {
        x: f32,
    },
    /// By points, `ctrl` held or not
    Wheel {
        x: f32,
        by: [f32; 2],
        ctrl: bool,
    },
    /// A step of a pinch on a touchpad: how much bigger it makes things, 0 for the same
    Pinch {
        x: f32,
        by: f32,
    },
    /// Two fingers went down, `together` or the second one later
    Fingers {
        at: [f32; 2],
        together: bool,
    },
    FingersMove {
        at: [f32; 2],
    },
    /// The pointer moved with no button pressed
    Hover {
        x: f32,
    },
    Leave,
}

/// What the host does then
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Seek(f64),
    /// Shows a time, from one second to another
    Show(f64, f64),
    /// Reads the values there instead of at the playhead
    Point(Option<f64>),
}

/// What the hands hold of a view
#[derive(Debug, Clone, Copy, Default)]
pub struct Hands {
    /// When the last press was and where across, unless it became a drag
    pressed: Option<(f64, f32)>,
    /// Where the playhead was before the last press
    was: f64,
    held: Option<Held>,
}

impl Hands {
    /// What an event does to a view that shows `across`, of a flight that lasts `end`
    pub fn take(&mut self, input: Input, across: Across, playhead: f64, end: f64) -> Vec<Act> {
        let range = (across.from, across.to);
        let show = |(from, to)| Act::Show(from, to);
        match input {
            Input::Press { x, at } => {
                let last = self.pressed.replace((at, x));
                self.was = playhead;
                if last.is_some_and(|(last, _)| at - last < DOUBLE) {
                    let (from, to) = shown(0.0, end, end);
                    let all = Across { from, to, ..across };
                    return vec![show((from, to)), Act::Seek(all.t(x))];
                }
                vec![Act::Seek(across.t(x))]
            }
            Input::Drag { x } => {
                self.pressed = self.pressed.filter(|(_, from)| (x - from).abs() <= STILL);
                vec![Act::Seek(across.t(x))]
            }
            Input::Wheel { x, by, ctrl } => {
                if by[0].abs() > by[1].abs() {
                    let width = f64::from((across.right - across.left).max(1.0));
                    let by = f64::from(by[0]) * (range.1 - range.0) / width;
                    return vec![show(shown(range.0 + by, range.1 + by, end))];
                }
                vec![show(zoomed(range, wheeled(by[1], ctrl), across.t(x), end))]
            }
            Input::Pinch { x, by } => {
                vec![show(zoomed(range, pinched(by), across.t(x), end))]
            }
            Input::Fingers { at, together } => {
                let sides = [across.left, across.right];
                self.held = Some(Held::new(at, sides, range));
                // The first finger wasn't there to choose a time
                together
                    .then_some(Act::Seek(self.was))
                    .into_iter()
                    .collect()
            }
            Input::FingersMove { at } => {
                let to = self.held.map(|held| held.shows(at));
                to.map(|(from, to)| show(shown(from, to, end)))
                    .into_iter()
                    .collect()
            }
            Input::Hover { x } => {
                let over = (across.left..=across.right).contains(&x);
                vec![Act::Point(over.then(|| across.t(x)))]
            }
            Input::Leave => vec![Act::Point(None)],
        }
    }
}

/// Whether the pointer is on the playhead, which it can drag
pub fn is_on_playhead(x: f32, across: Across, playhead: f64) -> bool {
    (across.left..=across.right).contains(&x) && (across.x(playhead) - x).abs() < ON
}

/// How much more time is shown after a turn of the wheel by points
pub fn wheeled(by: f32, ctrl: bool) -> f64 {
    match pinch_in(by, ctrl) {
        Some(scale) => 1.0 / f64::from(scale),
        None => (f64::from(by) * 0.0022).exp(),
    }
}

/// How much bigger a pinch on a touchpad makes things, when it comes as a wheel turned `by` points:
/// most browsers tell it so, with Control and by small steps. None for a wheel.
pub fn pinch_in(by: f32, ctrl: bool) -> Option<f32> {
    /// Points of the least notch of a wheel
    const NOTCH: f32 = 50.0;
    let is_pinch = cfg!(any(target_arch = "wasm32", test)) && ctrl && by.abs() < NOTCH;
    is_pinch.then(|| (-by * 0.01).exp())
}

/// How much more time is shown after a step of a pinch
pub fn pinched(by: f32) -> f64 {
    1.0 / (1.0 + f64::from(by)).max(0.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACROSS: Across = Across {
        left: 50.0,
        right: 250.0,
        from: 0.0,
        to: 100.0,
    };

    #[test]
    fn a_press_and_a_drag_move_the_playhead_and_two_presses_show_all() {
        let mut hands = Hands::default();
        let mut take = |input, across| hands.take(input, across, 7.0, 400.0);
        let press = |at| Input::Press { x: 150.0, at };
        assert_eq!(take(press(0.0), ACROSS), [Act::Seek(50.0)]);
        // A hand moves a little as it presses
        let drag = Input::Drag { x: 152.0 };
        assert_eq!(take(drag, ACROSS), [Act::Seek(ACROSS.t(152.0))]);
        // The time under the pointer is then that of the whole flight
        let all = [Act::Show(0.0, 400.0), Act::Seek(200.0)];
        assert_eq!(take(press(200.0), ACROSS), all);
        assert_eq!(take(press(900.0), ACROSS), [Act::Seek(50.0)]);
        // Nor is the end of a drag the start of a double click
        let drag = Input::Drag { x: 200.0 };
        assert_eq!(take(drag, ACROSS), [Act::Seek(75.0)]);
        assert_eq!(take(press(1100.0), ACROSS), [Act::Seek(50.0)]);
    }

    #[test]
    fn the_wheel_zooms_around_the_pointer_and_moves_across() {
        let mut hands = Hands::default();
        let mut wheel = |by| {
            let ctrl = false;
            let acts = hands.take(Input::Wheel { x: 150.0, by, ctrl }, ACROSS, 0.0, 400.0);
            match acts[..] {
                [Act::Show(from, to)] => (from, to),
                _ => panic!("{acts:?}"),
            }
        };
        let (from, to) = wheel([0.0, -100.0]);
        assert!(from > 0.0 && to < 100.0 && ((from + to) / 2.0 - 50.0).abs() < 1e-9);
        assert_eq!(wheel([20.0, 1.0]), (10.0, 110.0));
        // Not before the flight
        assert_eq!(wheel([-20.0, 1.0]), (0.0, 100.0));
    }

    #[test]
    fn two_fingers_together_put_the_playhead_back() {
        let mut hands = Hands::default();
        hands.take(Input::Press { x: 150.0, at: 0.0 }, ACROSS, 7.0, 400.0);
        let at = [100.0, 200.0];
        let fingers = |together| Input::Fingers { at, together };
        let acts = hands.take(fingers(true), ACROSS, 50.0, 400.0);
        assert_eq!(acts, [Act::Seek(7.0)]);
        assert!(hands.take(fingers(false), ACROSS, 50.0, 400.0).is_empty());
        let moved = Input::FingersMove { at: [100.0, 150.0] };
        let acts = hands.take(moved, ACROSS, 7.0, 400.0);
        assert_eq!(acts, [Act::Show(0.0, 200.0)]);
    }

    #[test]
    fn the_pointer_reads_the_time_under_it_within_the_lines_only() {
        let mut hands = Hands::default();
        let mut take = |input| hands.take(input, ACROSS, 50.0, 400.0);
        assert_eq!(take(Input::Hover { x: 100.0 }), [Act::Point(Some(25.0))]);
        assert_eq!(take(Input::Hover { x: 10.0 }), [Act::Point(None)]);
        assert_eq!(take(Input::Leave), [Act::Point(None)]);
        assert!(is_on_playhead(153.0, ACROSS, 50.0));
        assert!(!is_on_playhead(160.0, ACROSS, 50.0));
    }

    #[test]
    fn fingers_apart_show_less_time_and_together_more() {
        assert!(pinched(0.1) < 1.0);
        assert!(pinched(-0.1) > 1.0);
        assert!((pinched(0.0) - 1.0).abs() < 1e-9);
        // Never to nothing nor the other way
        assert!(pinched(-2.0) > 0.0 && pinched(-2.0).is_finite());
    }

    #[test]
    fn a_pinch_that_comes_as_a_wheel_is_told_from_one() {
        assert_eq!(pinch_in(5.0, false), None);
        // A notch of a wheel, with Control held
        assert_eq!(pinch_in(100.0, true), None);
        assert!(pinch_in(-5.0, true).unwrap() > 1.0);
        assert!(pinch_in(5.0, true).unwrap() < 1.0);
    }

    #[test]
    fn fingers_apart_make_it_bigger() {
        let at = |x: f32| [[0.0, 0.0], [x, 0.0]];
        assert_eq!(spread(at(100.0), at(150.0)), 1.5);
        assert_eq!(spread(at(2.0), at(12.0)), 1.0);
    }
}
