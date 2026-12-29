//! DroneRefly on NSH: the flights, and each on the map and in its charts, played.

mod app;
mod flight;
mod flights;
mod icons;
mod layout;
mod list;
mod look;
mod map;
mod overview;
mod panels;
mod player;
mod tiles;
mod timebar;
mod views;

use nsh_core::prelude::*;

pub use app::App;

/// The app's root, as `nsh.json` names it
#[native_module("dronerefly/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}
