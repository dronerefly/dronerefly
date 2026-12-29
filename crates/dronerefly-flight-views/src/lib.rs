//! The viewer of a flight as a widget that an app embeds: views of one flight, the map, the charts,
//! the instruments and the lists, all on the same clock, drawn with egui. It opens no window and no
//! file, keeps no key, has no layout and saves nothing: its host gives it a session and options, says
//! which views there are and draws each where it wants it, commands it, and reads what happened with
//! [`Viewer::events`]. The work of its commands (opening a log, an export) runs off the UI thread by
//! itself.

mod jobs;
mod language;
mod panels;
mod shortcuts;
mod theme;
mod timeline;
mod ui;
mod viewer;

use dronerefly_flight_display::units;

pub use dronerefly_model as model;
pub use dronerefly_session::{self as session, Direction, Stop};

pub use dronerefly_flight_display::Units;
pub use panels::analyser::{
    AnalyserOptions, Drawn as AnalyserPair, Kind as AnalyserKind, Overlay as AnalyserOverlay,
};
pub use panels::charts::{Chart, ChartOptions, LineSpec, LineStyle, Tone, ValueRange, Zone};
pub use panels::frames::FramesOptions;
pub use panels::map::{
    Basemap, ColorBy, Lighting, MapCamera, MapChoices, MapControls, MapOverlays, MapSources,
    MapValue, Projection, Schema, Shown as TrackShown, TileServer,
};
pub use panels::sticks::StickMode;
pub use panels::tuning::{Over as StepOver, StepOptions};
pub use panels::{Pane, View, ViewId};
pub use theme::{Choice as Theme, Palette, Palettes, DARK, LIGHT};
pub use timeline::SPEEDS;
pub use viewer::{Event, Settings, Viewer, ViewerOptions};

/// What DroneRefly's own app shares with the views, to look like them: no part of the API of this
/// crate, and changed in any version without notice
#[doc(hidden)]
pub mod internal {
    pub use crate::language::set_map_language;
    #[cfg(target_arch = "wasm32")]
    pub use crate::panels::scene::platform::{decode_tile, decoder_of, set_tile_decoder, Decoder};
    pub use crate::panels::{bar_color, NO_DATA};
    pub use crate::shortcuts::{shortcut_keys, shortcut_tip};
    pub use dronerefly_flight_display::format::clock;

    /// The flights of a library on a map of the world
    pub mod flights_map {
        pub use crate::panels::scene::flights::{FlightsMap, Mark, Pointed, Seen, Shown, Track};
    }
    pub mod icons {
        pub use crate::ui::icons::{paint, Icon};
    }
    pub mod jobs {
        pub use crate::jobs::{Ended, Jobs};
    }
    pub mod theme {
        pub use crate::theme::{
            accent, apply, bg, body, chrome, controls, error, ink, ink_2, ink_3, ink_4, line,
            medium, mono, over, panel, semibold, shadow, success, warning, wash, wash_hover,
            wash_selected, CONTROL_HEIGHT, CONTROL_RADIUS, PANEL_RADIUS,
        };
    }
    pub mod widgets {
        pub use crate::ui::widgets::{
            button, check, chevron, compact_icon_button, dialog_frame, dropdown, fitted_menu,
            icon_button, menu_heading, menu_row, menu_separator, number, placeholder, popup_frame,
            roomy_menu_row, roomy_submenu_row, scrolled, section_label, segmented, submenu_row,
            switch, values_tooltip, wide_button, Kind, Tone, COMPACT_HEIGHT, MENU_HEADING_HEIGHT,
        };
    }
}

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
