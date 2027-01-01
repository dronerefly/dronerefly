//! A turn of two fingers, which the map follows once it is clear.

/// Degrees two fingers turn on a touchpad before the map does: those of a pinch turn a little too
const SLACK: f32 = 5.0;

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
    /// On a touchpad
    pub fn new(from: f32) -> Twist {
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
