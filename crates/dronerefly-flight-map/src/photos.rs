//! The photos taken during a flight, where the aircraft was and where its camera looked.

use std::sync::Arc;

use dronerefly_map::math::Vec3;

/// A photo the camera took: where it was and where it looked, in radians
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub t: f64,
    /// In the frame of its flight's track, its height above the sea
    pub position: Vec3,
    /// The height of the land under it, above the sea
    pub floor: f32,
    /// The gimbal's pitch, up positive, and its heading clockwise from the north
    pub pitch: f32,
    pub heading: f32,
    /// The aircraft's heading, pitch and roll, as in [`crate::Pose`]: where its lens was
    pub attitude: [f32; 3],
}

/// The photos of a flight that show at a time
#[derive(Debug, Clone)]
pub struct Photos {
    pub shots: Arc<[Shot]>,
    /// Those drawn: their indices in `shots`
    pub shown: std::ops::Range<usize>,
    /// The last one taken, drawn in full, the others faint
    pub last: Option<usize>,
}

impl Photos {
    /// Those drawn that there are, in their order
    fn there(&self) -> std::ops::Range<usize> {
        let count = self.shots.len();
        self.shown.start.min(count)..self.shown.end.min(count)
    }

    /// The photos drawn in the order of their marks ([`crate::Look::marks`]): the last one
    /// taken after the others, over them
    pub fn marked(&self) -> impl Iterator<Item = usize> + '_ {
        let there = self.there();
        let last = self.last.filter(|last| there.contains(last));
        there.filter(move |&index| Some(index) != last).chain(last)
    }

    /// The photo of a mark, by the mark's index among those [`crate::Look::marks`] gives: its
    /// index in `shots`
    pub fn of_mark(&self, mark: usize) -> Option<usize> {
        self.marked().nth(mark)
    }

    /// The photo of a pinhole, by the pinhole's index among those [`crate::Look::photos`]
    /// gives: its index in `shots`
    pub fn of_pinhole(&self, pinhole: usize) -> Option<usize> {
        self.shots.get(self.shown.clone())?;
        self.shown.clone().nth(pinhole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photos(count: usize, shown: std::ops::Range<usize>, last: Option<usize>) -> Photos {
        let shot = |index: usize| Shot {
            t: index as f64,
            position: [0.0; 3],
            floor: 0.0,
            pitch: 0.0,
            heading: 0.0,
            attitude: [0.0; 3],
        };
        Photos {
            shots: (0..count).map(shot).collect(),
            shown,
            last,
        }
    }

    #[test]
    fn a_mark_and_a_pinhole_are_those_of_a_photo_drawn() {
        // Five photos, the second to the fourth drawn, the third the last taken
        let some = photos(5, 1..4, Some(2));
        assert_eq!(some.marked().collect::<Vec<_>>(), [1, 3, 2]);
        assert_eq!(some.of_mark(0), Some(1));
        assert_eq!(some.of_mark(2), Some(2));
        assert_eq!(some.of_mark(3), None);
        assert_eq!(some.of_pinhole(0), Some(1));
        assert_eq!(some.of_pinhole(2), Some(3));
        assert_eq!(some.of_pinhole(3), None);
        // The last taken not among those drawn: each in its turn
        let earlier = photos(5, 1..4, Some(4));
        assert_eq!(earlier.marked().collect::<Vec<_>>(), [1, 2, 3]);
        let none = photos(5, 1..4, None);
        assert_eq!(none.marked().collect::<Vec<_>>(), [1, 2, 3]);
        // More drawn than there are: no pinhole, and the marks of those there are
        let past = photos(2, 1..4, None);
        assert_eq!(past.of_pinhole(0), None);
        assert_eq!(past.marked().collect::<Vec<_>>(), [1]);
    }
}
