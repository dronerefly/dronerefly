//! What the user does on a map. A drag moves it, or turns it; the wheel brings it closer. Two
//! fingers apart bring it closer, around each other they turn it, and together up or down they
//! tilt it.

use dronerefly_map::{Drag, Gestures};

use super::choices::Camera;
use super::twist::Twist;
use crate::hands::{apart, pinch_in, spread, Two, DOUBLE, STILL};

/// Points two fingers go before they say what they do
const TOLD: f32 = 5.0;
/// The same, of one while the other stays still
const ALONE: f32 = 20.0;
/// Degrees they turn before the map does
const SLACK: f32 = 10.0;

/// What the map does at a move of the fingers
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Does {
    Tilt(f32),
    /// Around a place: how much bigger it gets, how far it goes and how much it turns, in degrees
    /// clockwise
    Pinch {
        at: [f32; 2],
        scale: f32,
        by: [f32; 2],
        turn: f32,
    },
}

enum Kind {
    Tilt,
    Pinch { twist: Twist, turned: f32 },
}

/// The gesture of two fingers, from where they went down
pub struct Pair {
    from: Two,
    last: Two,
    kind: Option<Kind>,
}

fn middle([a, b]: Two) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn angle([a, b]: Two) -> f32 {
    (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()
}

/// Between two angles, the shorter way
fn between(from: f32, to: f32) -> f32 {
    (to - from + 540.0).rem_euclid(360.0) - 180.0
}

impl Pair {
    pub fn new(from: Two) -> Pair {
        Pair {
            from,
            last: from,
            kind: None,
        }
    }

    fn kind_of(&self, now: Two) -> Option<Kind> {
        let went = [0, 1].map(|index| {
            let (from, to) = (self.from[index], now[index]);
            [to[0] - from[0], to[1] - from[1]]
        });
        let far = went.map(|[x, y]| x.hypot(y));
        let [a, b] = self.from;
        let side_by_side = (b[1] - a[1]).abs() < 1.5 * (b[0] - a[0]).abs();
        let upright = went.iter().all(|[x, y]| y.abs() > x.abs());
        if far.iter().all(|far| *far > TOLD) {
            if side_by_side && upright && went[0][1] * went[1][1] > 0.0 {
                return Some(Kind::Tilt);
            }
        } else if far.iter().all(|far| *far <= ALONE) {
            return None;
        }
        Some(Kind::Pinch {
            twist: Twist::past(0.0, SLACK),
            turned: 0.0,
        })
    }

    pub fn go(&mut self, now: Two) -> Option<Does> {
        if self.kind.is_none() {
            self.kind = self.kind_of(now);
            // From here on, without a jump
            self.last = now;
            return None;
        }
        let last = std::mem::replace(&mut self.last, now);
        let (before, at) = (middle(last), middle(now));
        let by = [at[0] - before[0], at[1] - before[1]];
        Some(match self.kind.as_mut()? {
            Kind::Tilt => Does::Tilt(by[1]),
            Kind::Pinch { twist, turned } => {
                // Too near each other, their angle says nothing
                if apart(now) > 1.0 && apart(last) > 1.0 {
                    *turned += between(angle(last), angle(now));
                }
                Does::Pinch {
                    at,
                    scale: spread(last, now),
                    by,
                    turn: twist.step(*turned),
                }
            }
        })
    }
}

/// How much farther the view goes for a point of the wheel, as a power of e
const WHEEL_ZOOM: f32 = 0.002;
/// How much more than the fingers on a touchpad the view goes, as a power: they have little room
/// there, and no momentum as the wheel has
const PINCH_ZOOM: f32 = 2.0;

/// How much farther the view goes for a turn of the wheel by points, nearer under 1
pub fn wheeled(by: f32, ctrl: bool) -> f32 {
    match pinch_in(by, ctrl) {
        Some(scale) => pinched(scale - 1.0),
        None => (by * WHEEL_ZOOM).exp(),
    }
}

/// How much farther the view goes for a step of a pinch on a touchpad, nearer under 1
pub fn pinched(delta: f32) -> f32 {
    (1.0 + delta).max(0.1).powf(-PINCH_ZOOM)
}

/// The user's moves since the last frame
#[derive(Default)]
pub struct Moves {
    gestures: Gestures,
    /// When the last press was, in milliseconds, unless it became a drag
    pressed: Option<f64>,
    /// How far the land was dragged since, in points
    dragged: f32,
}

impl Moves {
    /// What the next frame follows, `now` in seconds and `dt` since the last one
    pub fn take(&mut self, now: f64, dt: f32) -> Gestures {
        let mut gestures = std::mem::take(&mut self.gestures);
        (gestures.now, gestures.dt) = (now, dt);
        // The pointer stays where it is until it moves
        self.gestures.pointer = gestures.pointer;
        gestures
    }

    /// The pointer is at a place, or out of the map
    pub fn point(&mut self, at: Option<[f32; 2]>) {
        self.gestures.pointer = at;
    }

    pub fn pointer(&self) -> Option<[f32; 2]> {
        self.gestures.pointer
    }

    /// At a time in milliseconds: the second of two near each other goes back to the whole flight
    pub fn press(&mut self, at: f64) {
        let last = self.pressed.replace(at);
        self.dragged = 0.0;
        self.gestures.double_click |= last.is_some_and(|last| at - last < DOUBLE);
    }

    pub fn release(&mut self) {
        self.gestures.released = true;
    }

    pub fn drag(&mut self, kind: Drag, by: [f32; 2]) {
        self.dragged += by[0].hypot(by[1]);
        if self.dragged > STILL {
            self.pressed = None;
        }
        let before = self.gestures.drag.map_or([0.0; 2], |(_, by)| by);
        self.gestures.drag = Some((kind, [before[0] + by[0], before[1] + by[1]]));
    }

    /// Goes farther by a factor, or nearer under 1, around a place or the pointer
    pub fn zoom(&mut self, factor: f32, at: Option<[f32; 2]>) {
        self.gestures.zoom = Some(self.gestures.zoom.unwrap_or(1.0) * factor);
        self.gestures.pointer = at.or(self.gestures.pointer);
    }

    /// Turns the land by degrees clockwise
    pub fn turn(&mut self, by: f32) {
        if by != 0.0 {
            let before = self.gestures.turn.unwrap_or(0.0);
            self.gestures.turn = Some(before + by.to_radians());
        }
    }

    /// Does what two fingers ask of a map seen from `camera`
    pub fn follow(&mut self, does: Does, camera: Camera) {
        match does {
            Does::Tilt(by) => self.drag(Drag::Turn, [0.0, by]),
            Does::Pinch {
                at,
                scale,
                by,
                turn,
            } => {
                self.zoom(1.0 / scale, Some(at));
                self.turn(turn);
                // Held on the aircraft, a drag would look around it
                if camera == Camera::Free {
                    self.drag(Drag::Pan, by);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: Two = [[100.0, 200.0], [200.0, 200.0]];

    #[test]
    fn fingers_apart_bring_the_map_closer_around_them() {
        let mut hands = Pair::new(FROM);
        // Not yet: they may do anything
        assert_eq!(hands.go([[98.0, 200.0], [202.0, 200.0]]), None);
        assert_eq!(hands.go([[90.0, 200.0], [210.0, 200.0]]), None);
        let does = hands.go([[90.0, 200.0], [270.0, 200.0]]);
        let expected = Does::Pinch {
            at: [180.0, 200.0],
            scale: 1.5,
            by: [30.0, 0.0],
            turn: 0.0,
        };
        assert_eq!(does, Some(expected));
    }

    #[test]
    fn fingers_side_by_side_that_go_up_tilt_it() {
        let mut hands = Pair::new(FROM);
        hands.go([[100.0, 190.0], [201.0, 190.0]]);
        assert_eq!(
            hands.go([[100.0, 180.0], [201.0, 180.0]]),
            Some(Does::Tilt(-10.0))
        );
        // One over the other, they move it
        let mut hands = Pair::new([[100.0, 100.0], [100.0, 200.0]]);
        hands.go([[100.0, 90.0], [100.0, 190.0]]);
        let does = hands.go([[100.0, 80.0], [100.0, 180.0]]);
        assert!(matches!(
            does,
            Some(Does::Pinch {
                by: [0.0, -10.0],
                ..
            })
        ));
    }

    #[test]
    fn fingers_that_clearly_turn_turn_it() {
        let around = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [
                [150.0 - 50.0 * cos, 200.0 - 50.0 * sin],
                [150.0 + 50.0 * cos, 200.0 + 50.0 * sin],
            ]
        };
        let mut hands = Pair::new(around(0.0));
        let mut turned = 0.0;
        for step in 1..=20 {
            if let Some(Does::Pinch { turn, .. }) = hands.go(around(step as f32 * 2.0 + 160.0)) {
                turned += turn;
            }
        }
        // But for the slack, and through the half turn
        assert!((26.0..30.0).contains(&turned), "{turned}");
    }
}
