//! The aircraft around the drone, over the map: a small plane where each is, with its name and
//! its height above the drone, or an arrow on the edge toward one out of the view.

use std::rc::Rc;

use dronerefly_flight_display::format::number;
use dronerefly_flight_map::traffic::{METERS_PER_DEGREE, Plane};
use dronerefly_map::Projector;
use dronerefly_model::{Quantity, Severity};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::Map;
use super::over::{AMBER, INK, RED, pane};
use crate::panels::{painted, rect};
use crate::settings::units;

/// Half the length of a plane, in points
const PLANE: f32 = 9.0;
/// Clear of what lies along the edges: from the left, the top, the right and the bottom
const EDGES: [f32; 4] = [28.0, 72.0, 128.0, 84.0];
const COLOR: AdaptiveColor = AdaptiveColor::rgb(0x8a4fd0, 0xb98cf0);
const FONT: &str = "10px 'Geist Mono', monospace";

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

fn direction([x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let length = x.hypot(y);
    (length.is_finite() && length > 1e-3).then(|| [x / length, y / length])
}

pub fn traffic(map: &Rc<Map>) -> View {
    let around = map.around;
    painted(move |w, h| {
        around.with(|around| {
            around.iter().fold(Painter::new(), |p, plane| {
                let [x, y] = plane.at;
                match (0.0..=w).contains(&x) && (0.0..=h).contains(&y) {
                    true => draw(p, plane, w),
                    false => arrow(p, plane, [w, h]),
                }
            })
        })
    })
    .pointer_events(PointerEvents::None)
}

fn ink(plane: &Spotted) -> AdaptiveColor {
    match plane.severity {
        None | Some(Severity::Info) => COLOR,
        Some(Severity::Caution | Severity::Warning) => AMBER,
        Some(Severity::Critical) => RED,
    }
}

fn draw(p: Painter, plane: &Spotted, w: f32) -> Painter {
    let [x, y] = plane.at;
    let p = p
        .fill_color(color(ink(plane)))
        .stroke_color(color(pane()))
        .line_width(1.0);
    let p = match plane.toward {
        Some(toward) => silhouette(p, plane.at, toward),
        None => p
            .begin_path()
            .arc(x, y, PLANE / 2.0, 0.0, std::f32::consts::TAU)
            .fill()
            .stroke(),
    };
    let above = plane.above.map(|above| {
        let above = units().convert(Quantity::Length, above);
        let sign = if above >= 0.0 { "+" } else { "" };
        let unit = units().unit(Quantity::Length);
        format!(" {sign}{} {unit}", number(above, 0))
    });
    let told = format!("{}{}", plane.name, above.unwrap_or_default());
    let wide = measure_text(FONT, &told).0 + 12.0;
    // On its right, or on its left where it would leave the view
    let left = match x + PLANE + 4.0 + wide > w - 4.0 {
        true => x - PLANE - 4.0 - wide,
        false => x + PLANE + 4.0,
    };
    label(p, &told, [left, y - 8.0, wide], ink(plane))
}

fn label(p: Painter, told: &str, [x, y, w]: [f32; 3], edge: AdaptiveColor) -> Painter {
    p.fill_color(color(pane()))
        .stroke_color(color(edge))
        .line_width(1.0)
        .begin_path()
        .round_rect(rect(x, y, w, 16.0), px(8.0))
        .fill()
        .stroke()
        .fill_color(color(INK))
        .font(FONT)
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(told, x + w / 2.0, y + 8.5)
}

/// A plane seen from above
fn silhouette(p: Painter, [x, y]: [f32; 2], [dx, dy]: [f32; 2]) -> Painter {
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
    shape(p, points)
}

fn shape(p: Painter, points: impl Iterator<Item = [f32; 2]>) -> Painter {
    points
        .enumerate()
        .fold(p.begin_path(), |p, (index, [x, y])| match index {
            0 => p.move_to(x, y),
            _ => p.line_to(x, y),
        })
        .close_path()
        .fill()
        .stroke()
}

/// Toward an aircraft out of the view, with how far it is
fn arrow(p: Painter, plane: &Spotted, [w, h]: [f32; 2]) -> Painter {
    let [left, top, right, bottom] = EDGES;
    let half = [(w - left - right) / 2.0, (h - top - bottom) / 2.0];
    if half[0] <= 0.0 || half[1] <= 0.0 {
        return p;
    }
    let middle = [left + half[0], top + half[1]];
    let Some([dx, dy]) = direction([plane.at[0] - middle[0], plane.at[1] - middle[1]]) else {
        return p;
    };
    let reach = (half[0] / dx.abs().max(1e-6)).min(half[1] / dy.abs().max(1e-6));
    let [x, y] = [middle[0] + dx * reach, middle[1] + dy * reach];
    let p = p
        .fill_color(color(ink(plane)))
        .stroke_color(color(pane()))
        .line_width(1.0);
    let on = |ahead: f32, side: f32| [x + dx * ahead - dy * side, y + dy * ahead + dx * side];
    let p = shape(p, [on(6.0, 0.0), on(-4.0, 5.0), on(-4.0, -5.0)].into_iter());
    let Some(distance) = plane.distance else {
        return p;
    };
    let (distance, unit) = units().distance(distance);
    let told = format!("{} {unit}", number(distance, 1));
    let wide = measure_text(FONT, &told).0 + 12.0;
    // Inward, clear of the arrow
    let [x, y] = on(-(wide / 2.0 * dx.abs() + 8.0 * dy.abs() + 8.0), 0.0);
    label(p, &told, [x - wide / 2.0, y - 8.0, wide], ink(plane))
}
