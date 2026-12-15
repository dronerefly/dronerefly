//! Where the places of the world are on a view as it drew a frame: what its host draws over
//! the image with its own UI, and what it picks under the pointer, goes through it.

use crate::camera::{Lens, OrbitCamera, FOV_Y};
use crate::geo::Local;
use crate::globe::Globe;
use crate::math::{self, Vec3};

/// A frame of a view, to place things on: its camera, its frame, and how far it is the globe
#[derive(Debug, Clone, Copy)]
pub struct Projector {
    camera: OrbitCamera,
    globe: Globe,
    /// The view's width and height, in points
    size: [f32; 2],
    lens: Lens,
}

impl Projector {
    /// Of a view `size` points wide and high, drawn from `camera` in the frame of `globe`
    pub fn new(camera: OrbitCamera, globe: Globe, size: [f32; 2]) -> Self {
        Projector {
            camera,
            globe,
            size,
            lens: camera.lens(size),
        }
    }

    /// The frame the view was measured in: a point of another frame is placed in it first
    /// (`Local::place`)
    pub fn local(&self) -> Local {
        self.globe.local
    }

    /// The view's width and height, in points
    pub fn size(&self) -> [f32; 2] {
        self.size
    }

    /// Where a point of the view's frame is on the view, in points from its top-left corner,
    /// as drawn; none where it doesn't show: behind the camera, or on the far side of the
    /// globe. A point that shows may be out of the view, past its edges.
    pub fn point(&self, point: Vec3) -> Option<[f32; 2]> {
        self.globe.project_through(&self.camera, &self.lens, point)
    }

    /// Where a place of the world is on the view, at a height above the sea: as
    /// [`Projector::point`]
    pub fn place(&self, lat: f64, lon: f64, height: f32) -> Option<[f32; 2]> {
        self.point(self.globe.local.position(lat, lon, height))
    }

    /// The part of the world's square a point of the view covers where the camera looks: the
    /// scale of the map, whatever the latitude. What tells how far apart places stand on the
    /// view ([`crate::cluster::radius`]).
    pub fn world_per_point(&self) -> f64 {
        f64::from(self.camera.meters_per_point(self.size[1])) / self.globe.local.meters()
    }

    /// The meters a point of the view is at a point of the view's frame: what keeps its size
    /// on the view, whatever its distance, is that many times its size in points
    pub fn meters_per_point(&self, point: Vec3) -> f32 {
        let distance = math::length(self.camera.from_eye(point)).max(0.1);
        2.0 * distance * (FOV_Y / 2.0).tan() / self.size[1].max(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view 800 by 600 points at 45° north, looking down at its frame's middle from the south,
    /// 1 km away; on the globe as far as `transition`
    fn projector(transition: f32) -> Projector {
        let local = Local::new(45.0, 6.0);
        let camera = OrbitCamera::fit([0.0; 3], 300.0);
        let globe = Globe {
            local,
            transition,
            at: [0.0; 2],
        };
        Projector::new(camera, globe, [800.0, 600.0])
    }

    #[test]
    fn what_the_camera_looks_at_is_in_the_middle_of_the_view() {
        let projector = projector(0.0);
        let [x, y] = projector.point([0.0; 3]).unwrap();
        assert!(
            (x - 400.0).abs() < 1e-3 && (y - 300.0).abs() < 1e-3,
            "{x} {y}"
        );
        // East of it to the right, north of it up the view, higher up too
        let east = projector.point([100.0, 0.0, 0.0]).unwrap();
        let north = projector.point([0.0, 100.0, 0.0]).unwrap();
        let above = projector.point([0.0, 0.0, 100.0]).unwrap();
        assert!(east[0] > x && (east[1] - y).abs() < 1e-3);
        assert!(north[1] < y && above[1] < y);
    }

    #[test]
    fn a_place_of_the_world_is_where_its_point_of_the_frame_is() {
        let projector = projector(0.0);
        let at = projector.place(45.0, 6.0, 0.0).unwrap();
        assert!((at[0] - 400.0).abs() < 1e-3 && (at[1] - 300.0).abs() < 1e-3);
        // A point of another frame, placed in the view's
        let other = Local::new(45.001, 6.0);
        let placed = projector.local().place(&other);
        let there = projector.point(placed.apply([0.0; 3])).unwrap();
        let same = projector.place(45.001, 6.0, 0.0).unwrap();
        assert!((there[0] - same[0]).abs() < 1e-2 && (there[1] - same[1]).abs() < 1e-2);
        assert!(there[1] < at[1]);
    }

    #[test]
    fn nothing_shows_behind_the_camera_nor_on_the_far_side_of_the_globe() {
        // The camera looks north from the south: far to the south is behind it
        assert_eq!(projector(0.0).point([0.0, -5000.0, 0.0]), None);
        // On the globe, the other side of the world
        let globe = projector(1.0);
        assert!(globe.point([0.0; 3]).is_some());
        assert_eq!(globe.place(-45.0, -174.0, 0.0), None);
        // In Mercator it is only far away
        assert!(projector(0.0).place(60.0, 6.0, 0.0).is_some());
    }

    #[test]
    fn a_point_of_the_view_is_more_meters_farther_from_the_eye() {
        let projector = projector(0.0);
        let near = projector.meters_per_point([0.0; 3]);
        let far = projector.meters_per_point([0.0, 2000.0, 0.0]);
        assert!(far > 2.0 * near, "{near} {far}");
        // At the target: as the camera says
        let camera = OrbitCamera::fit([0.0; 3], 300.0);
        assert!((near - camera.meters_per_point(600.0)).abs() < 1e-4);
        // And as a part of the world's square: two places that far apart on it are a point
        // apart on the view
        let per_point = projector.world_per_point();
        let local = projector.local();
        let [x, y] = local.world();
        let [east, _] = local.from_world([x + 100.0 * per_point, y]);
        let there = projector.point([east as f32, 0.0, 0.0]).unwrap();
        assert!((there[0] - 500.0).abs() < 0.01, "{}", there[0]);
    }
}
