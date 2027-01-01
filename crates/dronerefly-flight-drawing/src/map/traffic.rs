//! The aircraft around the drone, over the map: a small plane where each is, with its name and
//! its height above the drone, or an arrow on the edge toward one out of the view.

use dronerefly_flight_display::format::number;
use dronerefly_flight_display::Units;
use dronerefly_flight_map::traffic::{Plane, METERS_PER_DEGREE};
use dronerefly_map::Projector;
use dronerefly_model::{Quantity, Severity};

use crate::over::{AMBER, INK, RED};
use crate::paint::{Drawing, Face, Font, Op, Rect, Stroke, Tint, Written};

/// Half the length of a plane, in points
const PLANE: f32 = 9.0;
/// Clear of what lies along the edges: from the left, the top, the right and the bottom
const EDGES: [f32; 4] = [28.0, 72.0, 128.0, 84.0];
const COLOR: Tint = Tint::Pair([0x8a4fd0, 0xb98cf0]);
const FONT: Font = Font::new(Face::Mono, 400, 10.0);

/// An aircraft on the view
#[derive(Debug, Clone, PartialEq)]
pub struct Spotted {
    /// In points of the view, and out of it too
    at: [f32; 2],
    /// Where its nose is on the view, when it is known
    toward: Option<[f32; 2]>,
    name: String,
    /// Meters
    above: Option<f64>,
    distance: Option<f64>,
    severity: Option<Severity>,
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
fn direction([x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let length = x.hypot(y);
    (length.is_finite() && length > 1e-3).then_some([x / length, y / length])
}

pub fn draw(around: &[Spotted], units: Units, w: f32, h: f32) -> Drawing {
    let mut drawing = Drawing::default();
    for plane in around {
        let [x, y] = plane.at;
        match (0.0..=w).contains(&x) && (0.0..=h).contains(&y) {
            true => plane.draw(&mut drawing, units, w),
            false => plane.arrow(&mut drawing, units, [w, h]),
        }
    }
    drawing
}

impl Spotted {
    fn ink(&self) -> Tint {
        match self.severity {
            None | Some(Severity::Info) => COLOR,
            Some(Severity::Caution | Severity::Warning) => AMBER,
            Some(Severity::Critical) => RED,
        }
    }

    fn draw(&self, drawing: &mut Drawing, units: Units, w: f32) {
        let [x, y] = self.at;
        match self.toward {
            Some(toward) => silhouette(drawing, self.at, toward, self.ink()),
            None => drawing.0.push(Op::Dot {
                at: self.at,
                radius: PLANE / 2.0,
                fill: self.ink().into(),
                edge: Some(Stroke::new(Tint::Pane, 1.0)),
            }),
        }
        let above = self.above.map(|above| {
            let above = units.convert(Quantity::Length, above);
            let sign = if above >= 0.0 { "+" } else { "" };
            let unit = units.unit(Quantity::Length);
            format!(" {sign}{} {unit}", number(above, 0))
        });
        let told = format!("{}{}", self.name, above.unwrap_or_default());
        let wide = FONT.width(&told) + 12.0;
        // On its right, or on its left where it would leave the view
        let left = match x + PLANE + 4.0 + wide > w - 4.0 {
            true => x - PLANE - 4.0 - wide,
            false => x + PLANE + 4.0,
        };
        label(drawing, told, [left, y - 8.0, wide], self.ink());
    }

    /// Toward it out of the view, with how far it is
    fn arrow(&self, drawing: &mut Drawing, units: Units, [w, h]: [f32; 2]) {
        let [left, top, right, bottom] = EDGES;
        let half = [(w - left - right) / 2.0, (h - top - bottom) / 2.0];
        if half[0] <= 0.0 || half[1] <= 0.0 {
            return;
        }
        let middle = [left + half[0], top + half[1]];
        let Some([dx, dy]) = direction([self.at[0] - middle[0], self.at[1] - middle[1]]) else {
            return;
        };
        let reach = (half[0] / dx.abs().max(1e-6)).min(half[1] / dy.abs().max(1e-6));
        let [x, y] = [middle[0] + dx * reach, middle[1] + dy * reach];
        let on = |ahead: f32, side: f32| [x + dx * ahead - dy * side, y + dy * ahead + dx * side];
        let tip = vec![on(6.0, 0.0), on(-4.0, 5.0), on(-4.0, -5.0)];
        edged(drawing, tip, self.ink());
        let Some(distance) = self.distance else {
            return;
        };
        let (distance, unit) = units.distance(distance);
        let told = format!("{} {unit}", number(distance, 1));
        let wide = FONT.width(&told) + 12.0;
        // Inward, clear of the arrow
        let [x, y] = on(-(wide / 2.0 * dx.abs() + 8.0 * dy.abs() + 8.0), 0.0);
        label(drawing, told, [x - wide / 2.0, y - 8.0, wide], self.ink());
    }
}

fn label(drawing: &mut Drawing, told: String, [x, y, w]: [f32; 3], edge: Tint) {
    drawing.0.push(Op::Rect {
        rect: Rect::new(x, y, w, 16.0),
        radius: 8.0,
        fill: Tint::Pane.into(),
    });
    drawing.0.push(Op::Edge {
        rect: Rect::new(x, y, w, 16.0),
        radius: 8.0,
        stroke: Stroke::new(edge, 1.0),
    });
    drawing.write(Written::new(told, [x + w / 2.0, y + 8.5], INK).font(FONT));
}

fn edged(drawing: &mut Drawing, points: Vec<[f32; 2]>, ink: Tint) {
    drawing.shape(points.clone(), ink);
    drawing.0.push(Op::Loop {
        points,
        stroke: Stroke::new(Tint::Pane, 1.0),
    });
}

/// A plane seen from above
fn silhouette(drawing: &mut Drawing, [x, y]: [f32; 2], [dx, dy]: [f32; 2], ink: Tint) {
    const OUTLINE: [(f32, f32); 10] = [
        (1.0, 0.0),
        (0.7, 0.13),
        (0.22, 0.13),
        (-0.2, 0.95),
        (-0.38, 0.95),
        (-0.15, 0.12),
        (-0.65, 0.1),
        (-0.9, 0.38),
        (-1.0, 0.38),
        (-0.88, 0.0),
    ];
    let right = OUTLINE.iter().map(|&(ahead, side)| (ahead, side));
    let left = OUTLINE.iter().rev().map(|&(ahead, side)| (ahead, -side));
    let points = right.chain(left).map(|(ahead, side)| {
        let (ahead, side) = (ahead * PLANE, side * PLANE);
        [x + dx * ahead - dy * side, y + dy * ahead + dx * side]
    });
    edged(drawing, points.collect(), ink);
}
