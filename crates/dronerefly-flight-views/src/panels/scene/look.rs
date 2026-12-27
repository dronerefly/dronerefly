//! How a flight looks in the scene: the scene's colors and the obstacles' in the theme.

use dronerefly_flight_map::Colors;
use dronerefly_map::{Light, LineStyle, ModelSize, Sky, Style, Sun, TimeOfDay};
use dronerefly_model::Flight;
use egui::Color32;

use crate::panels::attitude;
use crate::panels::map::Lighting;
use crate::theme;

/// Points on the screen for a unit of the aircraft's model, which is about two wide
pub(super) const MODEL_POINTS: f32 = 24.0;
/// The camera at rest and the starts and stops of the videos: white, neutral, as the camera
/// is red while it records and the photos in the accent
pub(super) const WHITE: [u8; 4] = [0xf4, 0xf5, 0xf7, 0xff];

/// The snapshots: a color of neither the track, the photos nor the camera
const SNAPSHOT: Color32 = Color32::from_rgb(0xf0, 0x5a, 0xd2);

fn rgba(color: Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}

/// The sky over the imagery, in the colors of the light's air; from space, and at night from
/// the land, the stars
pub(super) fn sky(pixels_per_point: f32) -> Sky {
    Sky {
        stars: pixels_per_point,
    }
}

/// Where the sun was over the flight at `playhead` seconds into it: at its takeoff, or its
/// home; none without its date or place
pub(super) fn sun(flight: &Flight, playhead: f64) -> Option<Sun> {
    let start = flight.start?;
    let summary = &flight.summary;
    let [lat, lon] = summary.takeoff_position.or(summary.home_position)?;
    let unix = start.as_millisecond() as f64 / 1000.0 + playhead;
    Some(Sun::at(unix, lat, lon))
}

/// The light of the scene: as the sun was at the playhead, or of the hour chosen from the side
/// of the sky the sun was on; by day without a flight, or one without its date or place
pub(super) fn light(lighting: Lighting, flight: Option<&Flight>, playhead: f64) -> Light {
    let sun = flight.and_then(|flight| sun(flight, playhead));
    let time = match lighting {
        // The theme isn't known here: see [`themed`]
        Lighting::Auto | Lighting::Theme => {
            return sun.map_or_else(Light::default, Light::under);
        }
        Lighting::Dawn => TimeOfDay::Dawn,
        Lighting::Day => TimeOfDay::Day,
        Lighting::Dusk => TimeOfDay::Dusk,
        Lighting::Night => TimeOfDay::Night,
    };
    Light::of(time, sun)
}

/// The light of a theme: of the night in a dark one, else of the day
pub(super) fn themed(dark: bool) -> Light {
    let time = match dark {
        true => TimeOfDay::Night,
        false => TimeOfDay::Day,
    };
    Light::of(time, None)
}

/// The flight's track: cased, faint where the land or a building hides it, over a curtain
/// down to the ground
pub(super) fn track(pixels_per_point: f32) -> LineStyle {
    LineStyle {
        width: 3.5 * pixels_per_point,
        // The imagery is dark and busy in both themes, like the satellite map
        casing: Some(rgba(theme::DARK.sunken)),
        hidden: 0.35,
        curtain: 0.32,
        curtain_shown: 1.0,
        shown: 1.0,
        risen: 1.0,
    }
}

/// The scene in the theme's colors around it, lit by the hour whatever the theme
pub(super) fn style(light: Light, windows: bool, shadows: bool, trees: bool) -> Style {
    Style {
        background: rgba(theme::bg()),
        sky: None,
        ground: rgba(theme::panel()),
        light,
        windows,
        shadows,
        trees,
    }
}

/// The flight's models in the theme's colors
pub(super) fn colors() -> Colors {
    Colors {
        // The aircraft and its camera as the attitude panel draws them
        aircraft: attitude::aircraft_colors(),
        // White at rest, red while it records as a recorder's light, the photos in the accent
        camera: WHITE,
        recording: rgba(theme::error()),
        photo: rgba(theme::accent()),
        snapshot: rgba(SNAPSHOT),
        // Dark in both themes, as the track's edge
        home: rgba(theme::warning()),
        stem: [0xf4, 0xf5, 0xf7, 0xb0],
    }
}

/// The size of the aircraft's model: `pixels` for a unit of it whatever its distance, or at
/// its `width` in meters, small far away, yet never under a sixth of that on the screen
pub(super) fn size(pixels: f32, width: Option<f32>) -> ModelSize {
    match width {
        None => ModelSize::Pixels(pixels),
        Some(width) => ModelSize::Meters {
            unit: width / 2.0,
            least: pixels / 6.0,
        },
    }
}

/// The obstacles within 10 m on each side, in front, on the right, behind and on the left, each
/// with its distance: amber, red within 4 m
pub(super) fn obstacles_at(flight: &Flight, t: f64) -> [Option<(f64, Color32)>; 4] {
    dronerefly_flight_map::obstacles_at(flight, t).map(|side| {
        let side = side?;
        let color = if side.close {
            theme::error()
        } else {
            theme::warning()
        };
        Some((side.distance, color))
    })
}
