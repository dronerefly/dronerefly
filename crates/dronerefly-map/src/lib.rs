//! The map in 3D, and what is put over it: the land around the camera in tiles, as on web maps,
//! each on its heights from elevation tiles with aerial imagery or a map painted from vector
//! tiles on it, out to the horizon and wherever the camera goes, buildings, and over them
//! lines at their heights with a curtain to the ground, models and symbols at their places.
//! It says what a view draws in a frame ([`Frame`]) and draws nothing: `dronerefly-map-wgpu`
//! does, on the GPU. The camera of a view is moved by the user's gestures, as its host read
//! them ([`View`]). It has no UI code and fetches nothing, its platform gives it the tiles the
//! views choose.

pub mod buildings;
pub mod camera;
pub mod cluster;
pub mod frame;
pub mod geo;
pub mod globe;
pub mod imagery;
pub mod labels;
pub mod land;
pub mod language;
pub mod light;
pub mod line;
pub mod math;
pub mod mesh;
pub mod model;
pub mod platform;
pub mod raster;
pub mod server;
pub mod stars;
pub mod store;
pub mod symbol;
pub mod terrain;
pub mod tiles;
pub mod trees;
mod triangulate;
mod under;
pub mod vector;
pub mod view;

pub use buildings::{BuildingVertex, Buildings, Footprint, Site};
pub use camera::{FlightArc, OrbitCamera, FOV_Y};
pub use cluster::Cluster;
pub use frame::{Frame, LandPiece, LineLayer, LineShown, LineStyle, Sky, Style};
pub use land::TileTerrain;
pub use language::Language;
pub use light::{Light, Sun, TimeOfDay};
pub use line::{Line, LinePoint, PathPoint};
pub use mesh::{Mesh, SolidVertex};
pub use model::{Model, ModelLayer, ModelLook, ModelSize, Part, Stem};
pub use server::TileServer;
pub use symbol::{Disc, Symbol, SymbolLayer};
pub use tiles::{Draped, ImageTile, MapTile, Piece, MAP_TILE};
pub use trees::{Tree, Trees};
pub use under::Under;
pub use view::{
    Drag, Drawn, Eyes, Followed, Gestures, Projection, Projector, Servers, View, Viewpoint,
    Viewport,
};
