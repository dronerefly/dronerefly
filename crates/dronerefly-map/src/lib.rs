//! The map in 3D, and a flight over it: the land around the camera in tiles, as on web maps,
//! each on its heights from elevation tiles with aerial imagery or a map painted from vector
//! tiles on it, out to the horizon and wherever the camera goes, buildings, the track at its
//! height with a curtain to the ground, the aircraft turned as it was and the home point. It
//! says what a view draws in a frame ([`Frame`]) and draws nothing: `dronerefly-map-wgpu` does,
//! on the GPU. It has no UI code and fetches nothing, its platform gives it the tiles the views
//! choose.

pub mod buildings;
pub mod camera;
pub mod frame;
pub mod geo;
pub mod globe;
pub mod imagery;
pub mod labels;
pub mod land;
pub mod line;
pub mod math;
pub mod mesh;
pub mod models;
pub mod platform;
pub mod server;
pub mod stars;
pub mod store;
pub mod terrain;
pub mod tiles;
mod triangulate;
pub mod vector;

pub use buildings::{BuildingVertex, Buildings, Footprint, Site};
pub use camera::{FlightArc, OrbitCamera, FOV_Y};
pub use frame::{
    FlightLayer, Frame, LandPiece, LineLayer, LineShown, LineStyle, Photos, Pose, Shot, Sky, Style,
};
pub use land::TileTerrain;
pub use line::{Line, LinePoint, PathPoint};
pub use mesh::{Mesh, SolidVertex};
pub use models::AircraftColors;
pub use server::TileServer;
pub use tiles::{Draped, ImageTile, MapTile, Piece, MAP_TILE};
