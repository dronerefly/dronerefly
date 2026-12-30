//! DroneRefly on NSH: the flights, and each on the map and in its charts, played.

mod about;
mod acts;
mod app;
mod controls;
mod current;
mod dates;
#[cfg(target_arch = "wasm32")]
mod decoder;
mod equipment;
mod export;
mod filter;
mod flight;
mod flights;
mod held;
mod icons;
mod in_place;
mod info;
#[cfg(not(target_arch = "wasm32"))]
mod key;
mod layout;
#[cfg(not(target_arch = "wasm32"))]
mod libraries;
mod list;
mod look;
mod map;
mod menu;
mod notices;
mod opening;
mod overview;
// The browser's, tested everywhere
#[cfg(any(target_arch = "wasm32", test))]
mod packed;
mod palette;
mod panels;
mod player;
mod preferences;
mod profile;
mod reading;
mod relief;
mod reorder;
#[cfg(not(target_arch = "wasm32"))]
mod secret;
mod selection;
#[cfg(not(target_arch = "wasm32"))]
mod server_pages;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod server_tests;
#[cfg(not(target_arch = "wasm32"))]
mod servers;
#[cfg(not(target_arch = "wasm32"))]
mod session;
mod settings;
mod shelf;
mod shortcuts;
mod slide;
mod sounds;
mod start;
mod tiles;
mod timebar;
#[cfg(not(target_arch = "wasm32"))]
mod upkeep;
mod views;
mod work;
#[cfg(target_arch = "wasm32")]
mod worker;

use nsh_core::prelude::*;

pub use app::App;

/// The app's root, as `nsh.json` names it
#[native_module("dronerefly/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}
