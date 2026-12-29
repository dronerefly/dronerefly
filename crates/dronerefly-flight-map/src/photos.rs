//! The photos taken during a flight, and the images its log holds, where the aircraft was and where its camera looked.

use std::sync::Arc;

use dronerefly_map::math::Vec3;

use crate::sink;

/// What an image taken in flight is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// A photo of the camera
    Photo,
    /// An image the log holds
    Snapshot,
}

impl Taken {
    /// Those of a flight are drawn in this order
    pub const ALL: [Taken; 2] = [Taken::Photo, Taken::Snapshot];
}

/// A photo the camera took, or a snapshot: where it was and where it looked, in radians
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
    /// How many were taken: those of a series, from the first one; 1 for a single photo
    pub photos: u32,
}

/// The photos of a flight that show at a time, or its snapshots
#[derive(Debug, Clone)]
pub struct Photos {
    pub taken: Taken,
    pub shots: Arc<[Shot]>,
    /// Those drawn: their indices in `shots`
    pub shown: std::ops::Range<usize>,
    /// The last one taken, drawn in full, the others faint
    pub last: Option<usize>,
}

impl Photos {
    /// The photo of a pinhole, by the pinhole's index among those [`crate::Look::photos`]
    /// gives: its index in `shots`
    pub fn of_pinhole(&self, pinhole: usize) -> Option<usize> {
        self.shots.get(self.shown.clone())?;
        self.shown.clone().nth(pinhole)
    }
}

/// The photos, or the snapshots, sunk toward the land under them as the flight is, kept from
/// frame to frame
#[derive(Debug, Default)]
pub struct Standing([Option<Sunk>; 2]);

/// The photos, how high they stand, from 0 to 1, and as they stand
type Sunk = (Arc<[Shot]>, f32, Arc<[Shot]>);

impl Standing {
    /// Those at `risen` from 0 on the land to 1 at their heights: the same ones while they stand
    /// as high, so that the scene is drawn again only as they move
    pub fn at(&mut self, taken: Taken, shots: Arc<[Shot]>, risen: f32) -> Arc<[Shot]> {
        let kept = &mut self.0[taken as usize];
        if risen >= 1.0 {
            *kept = None;
            return shots;
        }
        if let Some((of, at, sunk)) = kept {
            if Arc::ptr_eq(of, &shots) && *at == risen {
                return sunk.clone();
            }
        }
        let sunk: Arc<[Shot]> = shots
            .iter()
            .map(|shot| {
                let [x, y, height] = shot.position;
                Shot {
                    position: [x, y, sink(height, shot.floor, risen)],
                    ..*shot
                }
            })
            .collect();
        *kept = Some((shots, risen, sunk.clone()));
        sunk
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
            photos: 1,
        };
        Photos {
            taken: Taken::Photo,
            shots: (0..count).map(shot).collect(),
            shown,
            last,
        }
    }

    #[test]
    fn a_pinhole_is_that_of_a_photo_drawn() {
        // Five photos, the second to the fourth drawn, the third the last taken
        let some = photos(5, 1..4, Some(2));
        assert_eq!(some.of_pinhole(0), Some(1));
        assert_eq!(some.of_pinhole(2), Some(3));
        assert_eq!(some.of_pinhole(3), None);
        // More drawn than there are: no pinhole
        let past = photos(2, 1..4, None);
        assert_eq!(past.of_pinhole(0), None);
    }
}
