//! How a view draws the world far out: on the globe, or flat in Mercator at every zoom.

use crate::camera::FOV_Y;
use crate::geo::Local;
use crate::globe;

/// How a view draws the world far out. Near the land the two are the same map: Mercator, from
/// zoom 12.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Projection {
    /// The globe far out, which turns into Mercator as the view nears zoom 12
    #[default]
    Globe,
    /// Mercator at every zoom: the world flat, its square from 85° north to 85° south
    Mercator,
}

impl Projection {
    /// How far the view is from Mercator, at 0, to the globe, at 1, for a camera whose target
    /// is seen at `meters_per_point` in `local`
    pub fn transition(self, local: &Local, meters_per_point: f32) -> f32 {
        match self {
            Projection::Globe => globe::transition(local, meters_per_point),
            Projection::Mercator => 0.0,
        }
    }

    /// The farthest a camera looking at the land goes from it, on a view `size` points wide
    /// and high whose frame is `local`: the whole globe in the view; or in Mercator the
    /// world's square as wide and as high as the view at the least, seen from straight above,
    /// so that the view shows none of what is past its edges
    pub fn farthest(self, local: &Local, size: [f32; 2]) -> f32 {
        match self {
            Projection::Globe => globe::farthest(size),
            Projection::Mercator => {
                let across = 2.0 * (FOV_Y / 2.0).tan() * aspect(size).max(1.0);
                (local.meters() / f64::from(across)) as f32
            }
        }
    }

    /// The share of its tilt a camera `distance` meters from its target shows: all of it from
    /// zoom 12, less and less as it zooms out, none at its farthest, where it looks straight
    /// down at the globe or at the whole map. The tilt itself is kept.
    pub fn tilt_shown(self, local: &Local, distance: f32, size: [f32; 2]) -> f32 {
        globe::tilt_shown_within(local, distance, size, self.farthest(local, size))
    }

    /// In Mercator, the place of the world's square nearest `at` from which a camera
    /// `distance` meters from its target, looking straight down, sees nothing past the north
    /// and south ends of the square: `at` itself where it does already, and on the globe,
    /// which has no ends
    pub fn within(self, at: [f64; 2], distance: f32, size: [f32; 2]) -> [f64; 2] {
        if self == Projection::Globe {
            return at;
        }
        let half = f64::from((FOV_Y / 2.0).tan());
        let most = 0.5 / f64::from(aspect(size).max(1.0));
        // Half the height of the view on the world's square, from a place that far from the
        // nearest end: no more than at the farthest the camera goes there
        let reach = |from_end: f64| {
            let meters = Local::at_world([at[0], from_end]).meters();
            (f64::from(distance) * half / meters).min(most)
        };
        let from_end = at[1].min(1.0 - at[1]);
        if from_end >= reach(from_end) {
            return at;
        }
        // The nearest place that far from the end: the view reaches less far on the square
        // toward the equator, where its meters are longer
        let (mut near, mut far) = (from_end, 0.5);
        for _ in 0..48 {
            let middle = (near + far) / 2.0;
            if middle >= reach(middle) {
                far = middle;
            } else {
                near = middle;
            }
        }
        let y = if at[1] < 0.5 { far } else { 1.0 - far };
        [at[0], y]
    }
}

/// How many times wider than high a view is
fn aspect(size: [f32; 2]) -> f32 {
    size[0] / size[1].max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::OrbitCamera;

    const SIZE: [f32; 2] = [1600.0, 1000.0];

    #[test]
    fn the_globe_turns_into_mercator_near_the_land_and_mercator_stays_flat() {
        let local = Local::new(45.0, 6.0);
        assert_eq!(Projection::Globe.transition(&local, 100_000.0), 1.0);
        assert_eq!(Projection::Globe.transition(&local, 1.0), 0.0);
        assert_eq!(Projection::Mercator.transition(&local, 100_000.0), 0.0);
        assert_eq!(Projection::Mercator.transition(&local, 1.0), 0.0);
    }

    #[test]
    fn in_mercator_the_camera_goes_as_far_as_the_world_fills_the_view() {
        for (lat, size) in [(0.0, SIZE), (60.0, SIZE), (45.0, [600.0, 1000.0])] {
            let local = Local::new(lat, 6.0);
            let farthest = Projection::Mercator.farthest(&local, size);
            let camera = OrbitCamera::top([0.0; 3], farthest);
            // The view's width and height in meters of its frame, where the world's square is
            // as wide and as high as the frame's meters say
            let per_point = f64::from(camera.meters_per_point(size[1]));
            let (wide, high) = (
                per_point * f64::from(size[0]),
                per_point * f64::from(size[1]),
            );
            let world = local.meters();
            assert!(wide <= world * 1.0001 && high <= world * 1.0001);
            assert!(
                (wide.max(high) - world).abs() < world * 1e-4,
                "{wide} {high}"
            );
        }
        // The globe: the same from everywhere
        assert_eq!(
            Projection::Globe.farthest(&Local::new(0.0, 0.0), SIZE),
            Projection::Globe.farthest(&Local::new(60.0, 0.0), SIZE)
        );
    }

    #[test]
    fn the_tilt_shows_less_and_less_to_none_at_the_farthest() {
        let local = Local::new(45.0, 6.0);
        for projection in [Projection::Globe, Projection::Mercator] {
            let farthest = projection.farthest(&local, SIZE);
            assert_eq!(projection.tilt_shown(&local, 1000.0, SIZE), 1.0);
            let half = projection.tilt_shown(&local, farthest / 30.0, SIZE);
            assert!(half > 0.2 && half < 0.95, "{half}");
            assert_eq!(projection.tilt_shown(&local, farthest, SIZE), 0.0);
        }
    }

    #[test]
    fn in_mercator_the_view_stops_at_the_ends_of_the_world() {
        let size = SIZE;
        // Near the land, anywhere on the square
        let near = [0.3, 0.001];
        let kept = Projection::Mercator.within(near, 1000.0, size);
        assert!((kept[1] - near[1]).abs() < 1e-4 && kept[0] == near[0]);
        // At the farthest it goes from the equator: half the view's height from each end
        let equator = Local::at_world([0.5, 0.5]);
        let farthest = Projection::Mercator.farthest(&equator, size);
        assert_eq!(
            Projection::Mercator.within([0.5, 0.5], farthest, size),
            [0.5, 0.5]
        );
        let half = 0.5 * f64::from(size[1] / size[0]);
        let north = Projection::Mercator.within([0.2, 0.0], farthest, size);
        assert!(
            (north[1] - half).abs() < 1e-6 && north[0] == 0.2,
            "{north:?}"
        );
        let south = Projection::Mercator.within([0.2, 0.99], farthest, size);
        assert!((south[1] - (1.0 - half)).abs() < 1e-6, "{south:?}");
        // From there, the top of the view is the end of the square
        let at = Local::at_world(north);
        let camera = OrbitCamera::top([0.0; 3], Projection::Mercator.farthest(&at, size));
        let up = f64::from(camera.meters_per_point(size[1])) * f64::from(size[1]) / 2.0;
        assert!((at.to_world(0.0, up)[1]).abs() < 1e-5);
        // Nearer the land: nearer the end, the top of the view at it again
        let closer = Projection::Mercator.within([0.2, 0.0], farthest / 4.0, size);
        assert!(closer[1] > 0.0 && closer[1] < north[1], "{closer:?}");
        let camera = OrbitCamera::top([0.0; 3], farthest / 4.0);
        let up = f64::from(camera.meters_per_point(size[1])) * f64::from(size[1]) / 2.0;
        assert!((Local::at_world(closer).to_world(0.0, up)[1]).abs() < 1e-5);
        // The globe has no ends
        assert_eq!(
            Projection::Globe.within([0.2, 0.0], farthest, size),
            [0.2, 0.0]
        );
    }
}
