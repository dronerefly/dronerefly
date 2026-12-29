//! How the flight stands over its land: as it flew from the side, flat on it from the top.

use dronerefly_map::camera::TOP;
use dronerefly_map::view::FLAT;

/// Radians under the top where the curtain starts to fade and the flight to sink onto the land
const FLATTEN: f32 = 0.25;

/// A height above the sea as drawn `risen` from the `floor` under it, from 0 on it to 1 at it
pub fn sink(height: f32, floor: f32, risen: f32) -> f32 {
    floor + (height - floor) * risen
}

/// How flat the scene is drawn for a tilt: 0 as it stands, 1 from the top, as a 2D map
pub fn flatness(pitch: f32) -> f32 {
    let t = ((pitch - (TOP - FLATTEN)) / (FLATTEN - FLAT)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use dronerefly_map::view::TILT;

    use super::*;

    #[test]
    fn the_scene_flattens_as_the_camera_nears_the_top() {
        assert_eq!(flatness(TILT), 0.0);
        assert_eq!(flatness(TOP - FLATTEN), 0.0);
        assert_eq!(flatness(TOP), 1.0);
        let half = flatness(TOP - FLATTEN / 2.0);
        assert!(half > 0.3 && half < 0.7);
    }

    #[test]
    fn the_flight_sinks_onto_the_land_under_it_from_the_top() {
        // 100 meters over land at 500
        let height = |pitch: f32| sink(600.0, 500.0, 1.0 - flatness(pitch));
        assert_eq!(height(TILT), 600.0);
        assert_eq!(height(TOP), 500.0);
        let half = height(TOP - FLATTEN / 2.0);
        assert!(half > 530.0 && half < 570.0);
    }
}
