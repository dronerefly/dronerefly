//! DroneRefly on NSH: a flight on the map, played.

mod app;
mod look;
mod map;
mod player;
mod tiles;

use nsh_core::prelude::*;

pub use app::App;

/// The app's root, as `nsh.json` names it
#[native_module("dronerefly/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}
