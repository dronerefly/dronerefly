//! A flight on the map of `dronerefly-map`: where it took off, its track on the land, the
//! aircraft, its home point and the obstacles around it at a time, and the ground under it all
//! along. It reads the flight and asks the map for the land under it; it has no UI code and no
//! color, and fetches nothing: the map's platform does.

mod flown;
pub mod ground;
mod pose;

pub use flown::{tiles_under, Flown};
pub use ground::Ground;
pub use pose::{home_at, obstacles_at, pose_at, Obstacle};
