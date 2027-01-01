//! Where the aircraft around the drone are on the view.

use dronerefly_flight_map::traffic::{Plane, METERS_PER_DEGREE};
use dronerefly_map::Projector;
use dronerefly_model::Severity;

/// An aircraft on the view
#[derive(Debug, Clone, PartialEq)]
pub struct Spotted {
    /// In points of the view, and out of it too
    pub at: [f32; 2],
    /// Where its nose is on the view, when it is known
    pub toward: Option<[f32; 2]>,
    pub name: String,
    /// Meters
    pub above: Option<f64>,
    pub distance: Option<f64>,
    pub severity: Option<Severity>,
}

/// The aircraft on the view, `takeoff` meters above the sea the height theirs are from
pub fn spot(projector: &Projector, takeoff: f32, planes: &[Plane]) -> Vec<Spotted> {
    let spotted = planes.iter().filter_map(|plane| {
        let height = takeoff + plane.height as f32;
        let (lat, lon) = (plane.latitude, plane.longitude);
        let at = projector.place(lat, lon, height)?;
        // Toward a point a little ahead of it
        let toward = plane.heading.and_then(|heading| {
            let (sin, cos) = heading.to_radians().sin_cos();
            let ahead = 50.0 / METERS_PER_DEGREE;
            let east = ahead * sin / lat.to_radians().cos().max(0.01);
            let [x, y] = projector.place(lat + ahead * cos, lon + east, height)?;
            direction([x - at[0], y - at[1]])
        });
        Some(Spotted {
            at,
            toward,
            name: plane.id.to_uppercase(),
            above: plane.relative_altitude,
            distance: plane.distance,
            severity: plane.severity,
        })
    });
    spotted.collect()
}

/// A way, as long as one point; none for no way
pub fn direction([x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let length = x.hypot(y);
    (length.is_finite() && length > 1e-3).then(|| [x / length, y / length])
}
