//! The viewer of a flight as a widget that an app embeds: views of one flight, the map, the charts,
//! the instruments and the lists, all on the same clock, drawn with egui. It opens no window and no
//! file, keeps no key, has no layout and saves nothing: its host gives it a session and options, says
//! which views there are and draws each where it wants it, commands it, and reads what happened with
//! [`Viewer::events`]. The work of its commands (opening a log, an export) runs off the UI thread by
//! itself.

pub mod jobs;
pub mod panels;
mod shortcuts;
pub mod theme;
mod timeline;
pub mod ui;
pub mod units;
mod viewer;

pub use dronerefly_model as model;
pub use dronerefly_session::{self as session, Direction, Stop};
#[cfg(target_arch = "wasm32")]
pub use panels::scene::platform::{decode_tile, decoder_of, set_tile_decoder, Decoder};
pub use panels::sticks::StickMode;
pub use shortcuts::{shortcut_keys, shortcut_tip};
pub use timeline::{clock, SPEEDS};
pub use viewer::{Event, Settings, Viewer, ViewerOptions};

/// Gives the map its renderer: once, before the first viewer, with the render state of egui's
/// wgpu backend
///
/// Without a render state, as when egui doesn't draw with wgpu, the maps stay empty.
pub fn install_map_renderer(render_state: Option<&egui_wgpu::RenderState>) {
    if let Some(render_state) = render_state {
        panels::scene::install_renderer(render_state);
    }
}

/// The example of the README compiles
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
