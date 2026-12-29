//! A flight on the map of `dronerefly-map`: where it took off, its track on the land, the
//! aircraft, its home point and the obstacles around it at a time, the photos it took, and the
//! ground under it all along; and all of it as lines and models for the map to draw. It reads
//! the flight and asks the map for the land under it; it has no UI code, takes its colors from
//! its host, and fetches nothing: the map's platform does.

pub mod captures;
mod flown;
pub mod ground;
mod look;
pub mod models;
mod photos;
mod pose;
mod stand;
mod sun;
pub mod traffic;

pub use flown::{tiles_under, Flown};
pub use ground::Ground;
pub use look::{Colors, Look};
pub use models::AircraftColors;
pub use photos::{Photos, Shot, Standing, Taken};
pub use pose::{home_at, obstacles_at, pose_at, Obstacle, Pose};
pub use stand::{flatness, sink};
pub use sun::sun;
