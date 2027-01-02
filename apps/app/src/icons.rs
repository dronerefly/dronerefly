//! The icons, drawn as lines in a square of 16 points.

use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;

pub const ADD: &str = "M8 3v10M3 8h10";
pub const AIRCRAFT: &str = "M4 6a2 2 0 1 0 0-4 2 2 0 0 0 0 4M12 6a2 2 0 1 0 0-4 2 2 0 0 0 0 4M4 14a2 2 0 1 0 0-4 2 2 0 0 0 0 4M12 14a2 2 0 1 0 0-4 2 2 0 0 0 0 4M5.500 5.500l5 5M10.500 5.500l-5 5";
pub const ATTITUDE: &str = "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12M4 9l2.500-1.500h3L12 9";
pub const BACK: &str = "M12.5 4.5L9 8l3.5 3.5M7.5 4.5L4 8l3.5 3.5";
pub const BATTERY: &str = "M2.5 5h9.5v6h-9.5zM13.5 7v2M4.5 7v2M6.5 7v2";
pub const BUILDING: &str = "M3 13.500V6l4-3 4 3v7.500ZM11 8h2.500v5.500H11M6 9h2M6 11.500h2";
pub const CALENDAR: &str = "M2.500 3.500h11v10h-11ZM2.500 6.500h11M5.500 2v3M10.500 2v3";
pub const CAMERA: &str = "M2 5.500h2.500L6 3.500h4l1.500 2H14v7H2ZM8 11a2.200 2.200 0 1 0 0-4.400A2.200 2.200 0 0 0 8 11";
pub const CHECK: &str = "M3.5 8.5L6.500 11.500L12.500 5";
pub const CLOSE: &str = "M4.5 4.5l7 7M11.5 4.5l-7 7";
pub const CLOUD: &str = "M4.330 12.670 2.600 11.870 1.870 10.130 2.400 8.330 4.130 7.330 4.600 5.470 6 4.070 8 3.600 10 4.200 11.270 5.730 11.600 7.330 13.330 7.870 14.200 9.600 13.730 11.600 12.400 12.670Z";
pub const CLOUD_OFF: &str = "M4.330 12.670 2.600 11.870 1.870 10.130 2.400 8.330 4.130 7.330 4.600 5.470 6 4.070 8 3.600 10 4.200 11.270 5.730 11.600 7.330 13.330 7.870 14.200 9.600 13.730 11.600 12.400 12.670ZM2.670 2.330 13.330 14.330";
pub const COPY: &str = "M5.500 5.500h8v8h-8ZM10.500 5.500v-3h-8v8h3";
/// A check in a circle
pub const DONE: &str =
    "M8 2.2a5.8 5.8 0 1 0 0 11.6a5.8 5.8 0 0 0 0-11.6M5.5 8.2L7.300 10L10.600 6.400";
pub const DOTS: &str = "M3 8a.5.5 0 1 0 1 0a.5.5 0 1 0-1 0M7.500 8a.5.5 0 1 0 1 0a.5.5 0 1 0-1 0M12 8a.5.5 0 1 0 1 0a.5.5 0 1 0-1 0";
pub const DOWN: &str = "M4.5 6.5L8 10l3.5-3.5";
pub const ENLARGE: &str = "M9.5 2.5h4v4M6.5 13.5h-4v-4M13.5 2.5L9 7M2.5 13.5L7 9";
pub const EXPORT: &str = "M8 10V2.500M5 5.500l3-3 3 3M3 9.500v4h10v-4";
/// Out of the app, in the browser
pub const EXTERNAL: &str = "M5 11L11 5M6 5h5v5";
pub const FARTHEST: &str = "M4 13.5V3h7.5l-2 2.500l2 2.500H4";
pub const FILTERS: &str = "M2 12.500h2.500L6 4l2 8.500 1.500-5 1.500 5h3";
/// A cross in a circle
pub const FAILED: &str = "M8 2.2a5.8 5.8 0 1 0 0 11.6a5.8 5.8 0 0 0 0-11.6M6.100 6.100L9.900 9.900M9.900 6.100L6.100 9.900";
pub const FILTER: &str = "M2.5 4h11M4.5 8h7M6.5 12h3";
pub const FIT: &str = "M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10";
pub const FLIGHT: &str = "M13.500 2.500 2.500 6.800l4.500 2.200 2.200 4.500ZM7 9l3-3";
pub const FOLD: &str = "M2.500 3.500h11v9h-11ZM2.500 9.500h11M6 5.500 8 7.300l2-1.800";
pub const FOLDER: &str = "M2 12.500v-9h4l1.500 2h6.500v7Z";
pub const FORWARD: &str = "M3.5 4.5L7 8l-3.5 3.5M8.5 4.5L12 8l-3.5 3.5";
pub const GLOBE: &str =
    "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12M2 8h12M8 2c-4 4-4 8 0 12M8 2c4 4 4 8 0 12";
pub const GIMBAL: &str = "M8 2v12M6 2h4M6 14h4M6.500 6h3M6.500 10h3";
pub const GRIP: &str = "M6 4v.01M10 4v.01M6 8v.01M10 8v.01M6 12v.01M10 12v.01";
pub const INFO: &str = "M8 2.2a5.8 5.8 0 1 0 0 11.6a5.8 5.8 0 0 0 0-11.6M8 7.4v3.4M8 5.1v.01";
pub const KEY: &str = "M10.500 9a3.500 3.500 0 1 0-3.300-2.300L2.500 11.400v2.100h2.300v-1.700h1.700v-1.700l1.300-1.300A3.500 3.500 0 0 0 10.500 9M11.400 4.700v.01";
pub const KEYBOARD: &str =
    "M2 4.500h12v7h-12ZM4.500 7v.01M7 7v.01M9.500 7v.01M11.800 7v.01M5.500 9.500h5";
pub const LANDING: &str = "M8 3v7.5M5 7.5l3 3l3-3M3.5 13.5h9";
pub const LIBRARY: &str = "M2 8.670h12v4.670h-12ZM2 8.670 4.670 2.670h6.670L14 8.670M4.670 11h.01";
pub const LAYERS: &str = "M8 2.500 14 5.700 8 8.900 2 5.700ZM2.500 8.900 8 11.800l5.500-2.900M2.500 11.600 8 14.500l5.500-2.900";
pub const LEFT: &str = "M9.500 4.500 6 8l3.500 3.500";
pub const LEGEND: &str = "M2 6h12v4H2ZM6 6v4M10 6v4";
pub const LOCK: &str = "M4 7.500h8v6H4ZM5.500 7.500V5a2.500 2.500 0 0 1 5 0v2.500";
pub const LOG: &str = "M4 2.500h5l3 3v8H4ZM9 2.500v3h3M6 8.500h4M6 11h4";
pub const MAP: &str = "M2.5 4L6 2.5L10 4l3.5-1.5V12L10 13.5L6 12l-3.5 1.5zM6 2.5V12M10 4v9.5";
pub const MINUS: &str = "M3.5 8h9";
pub const MODE: &str = "M2.5 5h8l3 3l-3 3h-8z";
pub const NEXT: &str = "M4 4v8l5.5-4zM12 4v8";
/// Of the libraries that aren't on a server
pub const HERE: &str = if cfg!(target_arch = "wasm32") {
    GLOBE
} else {
    LIBRARY
};
pub const OUT: &str = "M6.500 2.500h-4v11h4M6.500 8h7M10.500 5l3 3-3 3";
pub const PENCIL: &str = "M3 13l.700-3L10.500 3.200l2.300 2.300L6 12.300ZM9 4.700 11.300 7";
pub const NOTE: &str = "M3.500 2.500h9v7l-4 4h-5zM12.500 9.500h-4v4M5.500 5.500h5M5.500 8h2.500";
pub const OBSTACLES: &str = "M3 6.500a7 7 0 0 1 10 0M5 9a4.200 4.200 0 0 1 6 0M8 12h.01";
pub const OPEN: &str = "M9 2.500h4.500V7M13.500 2.500 8 8M7 3.500H2.500v10h10V9";
pub const OVERVIEW: &str = "M2.5 2.5H7V7H2.5zM9 2.5h4.5V7H9zM2.5 9H7v4.5H2.5zM9 9h4.5v4.5H9z";
pub const PATH: &str = "M4 13.500a1.700 1.700 0 1 0 0-3.400 1.700 1.700 0 0 0 0 3.400M12 5.900a1.700 1.700 0 1 0 0-3.400 1.700 1.700 0 0 0 0 3.400M5.700 11.800H10a2 2 0 0 0 0-4H6a1.800 1.800 0 0 1 0-3.600h4.300";
pub const PAUSE: &str = "M5.5 3.5v9M10.5 3.5v9";
pub const PHOTO: &str =
    "M2.5 5h2.5l1-1.500h4L11 5h2.5v7.5h-11zM8 6.8a1.9 1.9 0 1 0 0 3.8a1.9 1.9 0 0 0 0-3.8";
pub const PICTURE: &str =
    "M2.500 3h11v10h-11ZM2.500 10.500 6 7.500l3 3 1.500-1.500 3 2.500M10.500 6h.01";
pub const PICTURES: &str = "M4.500 4.500V2.500h9v7h-2M2.500 5h9v8.500h-9Z";
pub const PILOTING: &str = "M4.500 11.500a3 3 0 1 0 0-6 3 3 0 0 0 0 6M4.500 8.500l1-1.500M11.500 11.500a3 3 0 1 0 0-6 3 3 0 0 0 0 6M11.500 8.500V7";
pub const PLANE: &str = "M8 1.500v13M2 9l6-3.500L14 9M5.500 14.500 8 13l2.500 1.500";
pub const USER: &str = "M8 7.500a2.700 2.700 0 1 0 0-5.400 2.700 2.700 0 0 0 0 5.400M2.800 14c.4-2.700 2.300-4.300 5.200-4.300s4.800 1.600 5.200 4.300";
pub const PLAY: &str = "M5 3.2v9.6L12.5 8z";
pub const PLUS: &str = "M8 3.5v9M3.5 8h9";
pub const PREVIOUS: &str = "M12 4v8L6.5 8zM4 4v8";
pub const REDUCE: &str = "M13 7H9V3M3 9h4v4M9 7l4.5-4.5M7 9l-4.5 4.5";
pub const RESET: &str = "M3.200 6.500A5 5 0 1 1 3 8.500M3 3v3.500h3.500";
pub const RIGHT: &str = "M6.500 4.500 10 8l-3.500 3.500";
pub const SEARCH: &str = "M7 2.5a4.5 4.5 0 1 0 0 9a4.5 4.5 0 0 0 0-9M10.3 10.3L13.5 13.5";
pub const SENSORS: &str = "M8 12.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9M8 1.500v4M8 10.500v4M1.500 8h4M10.500 8h4";
pub const SETTINGS: &str = "M8 3.7a4.3 4.3 0 1 0 0 8.6a4.3 4.3 0 0 0 0-8.6M8 6.5a1.5 1.5 0 1 0 0 3a1.5 1.5 0 0 0 0-3M8 1.7v2M8 12.3v2M1.7 8h2M12.3 8h2M3.55 3.55l1.4 1.4M11.05 11.05l1.4 1.4M3.55 12.45l1.4-1.4M11.05 4.95l1.4-1.4";
pub const SIDE: &str = "M2.5 3.5h11v9h-11zM6.5 3.5v9";
pub const STATUS: &str = "M3 13v-2.500M6.300 13V8M9.700 13V5.500M13 13V3";
pub const TABLE: &str = "M2.500 3h11v10h-11ZM2.500 6.300h11M2.500 9.700h11M6.500 3v10";
pub const TAG: &str = "M2.500 2.500h5.500l5.500 5.500-5.500 5.500L2.500 8ZM5.500 5.500v.01";
pub const TAKEOFF: &str = "M8 11V3.5M5 6.5l3-3l3 3M3.5 13.5h9";
pub const TRASH: &str = "M3 4.5h10M6 4.5v-2h4v2M4.5 4.5l.5 9h6l.5-9";
pub const TUNING: &str = "M2 13h2.500C6 13 6 4 8 4s1.500 3 6 3";
pub const MOTORS: &str = "M8 9.200a1.200 1.200 0 1 0 0-2.400 1.200 1.200 0 0 0 0 2.400M8 6.800C5.500 5.500 6 2.500 8 2s3 2 0 4.800M9 8.600c2.400-1.500 4.700.500 4.100 2.500s-3.200 1.200-4.100-2.500M7 8.600c-.9 3.700-3.500 4.500-4.100 2.500S4.600 7.100 7 8.600";
pub const UNFOLD: &str = "M2.500 3.500h11v9h-11ZM2.500 10.500h11M6 8 8 6.200 10 8";
pub const UP: &str = "M4.5 9.5L8 6l3.5 3.5";
#[cfg(not(target_arch = "wasm32"))]
pub const UPDATE: &str = "M8 2.500V10M5 7l3 3 3-3M3 9.500v4h10v-4";
pub const VIDEO: &str = "M2.5 4.5h7.5v7h-7.5zM10 7l3.5-2v6L10 9";
pub const VIEW: &str = "M2.500 3h11v10h-11ZM8.500 3v10M8.500 8h5";
pub const WARNING: &str = "M8 2.8L14 13H2zM8 6.8v3M8 11.4v.01";

/// The mark of DroneRefly, in the color of the text around it
pub fn logo() -> Svg {
    svg(ImageSrc::svg_markup(LOGO))
}

/// Where the code is, drawn finer than the others
pub fn github() -> Svg {
    svg(ImageSrc::svg_markup(&markup("0 0 24 24", GITHUB, 2.0)))
}

const GITHUB: &str = "M9 19c-5 1.500-5-2.500-7-3m14 6v-3.870a3.370 3.370 0 0 0-.940-2.610c3.140-.350 6.440-1.540 6.440-7A5.440 5.440 0 0 0 20 4.770 5.070 5.070 0 0 0 19.910 1S18.730.650 16 2.480a13.380 13.380 0 0 0-7 0C6.270.650 5.090 1 5.090 1A5.070 5.070 0 0 0 5 4.770a5.440 5.440 0 0 0-1.500 3.780c0 5.420 3.300 6.610 6.440 7A3.370 3.370 0 0 0 9 18.130V22";

const LOGO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path d="M24.87 38.95A13 13 0 1 1 38.95 24.87M61.05 24.87A13 13 0 1 1 75.13 38.95M38.95 75.13A13 13 0 1 1 24.87 61.05M75.13 61.05A13 13 0 1 1 61.05 75.13" fill="none" stroke="currentColor" stroke-width="5"/><path d="M28.88 28.88Q50 43.66 71.12 28.88Q56.34 50 71.12 71.12Q50 56.34 28.88 71.12Q43.66 50 28.88 28.88ZM43 41.5L59.5 50L43 58.5Z" fill-rule="evenodd" fill="currentColor"/></svg>"#;

/// Colored through `currentColor`, by the color of the text around it
pub fn icon(path: &'static str) -> Svg {
    svg(move || drawn(path))
}

/// An icon that changes with what it reads
pub fn icon_of(path: impl Fn() -> &'static str + 'static) -> Svg {
    svg(move || drawn(path()))
}

fn drawn(path: &str) -> ImageSrc {
    ImageSrc::svg_markup(&markup("0 0 16 16", path, 1.4))
}

/// The drawing of one line
pub fn markup(view_box: &str, path: &str, width: f32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view_box}" fill="none" stroke="currentColor" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#
    )
}
