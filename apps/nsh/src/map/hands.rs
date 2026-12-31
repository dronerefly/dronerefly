//! Two fingers on the map: apart they bring it closer, around each other they turn it, and
//! together up or down they tilt it.

use super::twist::Twist;
use crate::fingers::{Two, apart, spread};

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
pub struct Hands {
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

impl Hands {
    pub fn new(from: Two) -> Hands {
        Hands {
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

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: Two = [[100.0, 200.0], [200.0, 200.0]];

    #[test]
    fn fingers_apart_bring_the_map_closer_around_them() {
        let mut hands = Hands::new(FROM);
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
        let mut hands = Hands::new(FROM);
        hands.go([[100.0, 190.0], [201.0, 190.0]]);
        assert_eq!(
            hands.go([[100.0, 180.0], [201.0, 180.0]]),
            Some(Does::Tilt(-10.0))
        );
        // One over the other, they move it
        let mut hands = Hands::new([[100.0, 100.0], [100.0, 200.0]]);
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
        let mut hands = Hands::new(around(0.0));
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
