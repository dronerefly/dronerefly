//! How a flight looks in the scene: the scene's colors and the obstacles' in the theme.

use dronerefly_map::{LineStyle, Sky, Style};
use dronerefly_model::FlightLog;
use egui::Color32;

use crate::panels::attitude;
use crate::theme;

/// How much of the background the imagery takes in the dark theme, out of 255
const IMAGERY_DIM: u8 = 40;
/// The camera at rest and the starts and stops of the videos: white, neutral, as the camera
/// is red while it records and the photos in the accent
pub(super) const WHITE: [u8; 4] = [0xf4, 0xf5, 0xf7, 0xff];

fn rgba(color: Color32) -> [u8; 4] {
    color.to_srgba_unmultiplied()
}

/// The sky over the imagery: a hazy horizon, blue above, a little quieter in the dark theme;
/// from space, the stars behind the globe
pub(super) fn sky(pixels_per_point: f32) -> Sky {
    if theme::palette().dark {
        Sky {
            horizon: [0xa4, 0xb4, 0xc6, 0xff],
            zenith: [0x3a, 0x66, 0x9c, 0xff],
            stars: pixels_per_point,
        }
    } else {
        Sky {
            horizon: [0xc9, 0xd7, 0xe6, 0xff],
            zenith: [0x56, 0x8a, 0xc8, 0xff],
            stars: pixels_per_point,
        }
    }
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

/// The scene in the theme's colors
pub(super) fn style(pixels_per_point: f32) -> Style {
    Style {
        background: rgba(theme::bg()),
        sky: None,
        ground: rgba(theme::panel()),
        // Quieter in the dark theme, so that the track stands out on the imagery
        imagery_tint: {
            let [r, g, b, _] = rgba(theme::bg());
            [
                r,
                g,
                b,
                if theme::palette().dark {
                    IMAGERY_DIM
                } else {
                    0
                },
            ]
        },
        // The camera while it records, as a recorder's light
        recording: rgba(theme::error()),
        // The aircraft and its camera as the attitude panel draws them
        aircraft: attitude::aircraft_colors(),
        // White at rest, red while it records, the photos in the accent
        camera: WHITE,
        photo: rgba(theme::accent()),
        home: rgba(theme::warning()),
        stem: [0xf4, 0xf5, 0xf7, 0xb0],
        photos_shown: 1.0,
        model_pixels: 24.0 * pixels_per_point,
        model_meters: None,
    }
}

/// The obstacles within 10 m on each side, in front, on the right, behind and on the left, each
/// with its distance: amber, red within 4 m
pub(super) fn obstacles_at(flight: &FlightLog, t: f64) -> [Option<(f64, Color32)>; 4] {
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
