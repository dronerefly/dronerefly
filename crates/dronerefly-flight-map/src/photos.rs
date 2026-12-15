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
