//! The aircraft around the drone, as it received them, drawn over the scene in 2D and 3D: a
//! small plane turned to its heading, or a dot when nothing tells it, at its height, named with
//! its height above the drone. One out of the view is shown by an arrow on the view's edge,
//! toward it.

use dronerefly_flight_map::traffic::{Plane, METERS_PER_DEGREE};
use dronerefly_map::Projector;
use dronerefly_model::{Quantity, Severity, TrafficId, TrafficSource};
use egui::{vec2, Align2, CornerRadius, Pos2, Rect, Shape, Stroke};

use crate::theme::{self, Hue};
use crate::ui::hint::{self, Hint, Outline, Side};
use crate::ui::widgets;
use crate::units::Units;

/// The half length of a plane on the screen, in points
const PLANE: f32 = 9.0;
/// Room kept between the arrows and the view's edges, in points: clear of the bars at the top
/// and the bottom, and of the controls down the right side
const EDGE: egui::Margin = egui::Margin {
    left: 28,
    right: 84,
    top: 64,
    bottom: 72,
};

/// The color of an aircraft: as the others, amber or red as its warning rises
fn color(plane: &Plane) -> egui::Color32 {
    match plane.severity {
        None | Some(Severity::Info) => theme::hue(Hue::Purple),
        Some(Severity::Caution | Severity::Warning) => theme::warning(),
        Some(Severity::Critical) => theme::error(),
    }
}

/// Draws the aircraft over the scene in `rect`, each where `projector` has it; `takeoff` the
/// height of the takeoff above the sea, which their heights are above
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    projector: &Projector,
    takeoff: f32,
    planes: &[Plane],
    units: Units,
) {
    let screen = |lat: f64, lon: f64, height: f64| {
        projector
            .place(lat, lon, takeoff + height as f32)
            .map(|[x, y]| rect.min + vec2(x, y))
    };
    let inside = rect - EDGE;
    for plane in planes {
        let Some(at) = screen(plane.latitude, plane.longitude, plane.height) else {
            continue;
        };
        let color = color(plane);
        if !rect.contains(at) {
            arrow(painter, inside, at, plane, color, units);
            continue;
        }
        if let Some(heading) = plane.heading {
            // Its heading on the screen: toward a point a little ahead of it
            let heading = heading.to_radians();
            let ahead = 50.0 / METERS_PER_DEGREE;
            let toward = screen(
                plane.latitude + ahead * heading.cos(),
                plane.longitude
                    + ahead * heading.sin() / plane.latitude.to_radians().cos().max(0.01),
                plane.height,
            )
            .map_or(vec2(0.0, -1.0), |p| (p - at).normalized());
            let toward = if toward.is_finite() && toward.length() > 0.5 {
                toward
            } else {
                vec2(0.0, -1.0)
            };
            silhouette(painter, at, toward, color);
        } else {
            let rim = Stroke::new(1.0, theme::overlay());
            painter.circle(at, PLANE / 2.0, color, rim);
        }

        let text = match height(plane, units) {
            Some(height) => format!("{} {height}", plane.id.to_uppercase()),
            None => plane.id.to_uppercase(),
        };
        let galley = painter.layout_no_wrap(text, theme::mono(10.0), theme::ink());
        let pill_size = galley.size() + vec2(10.0, 4.0);
        // On its right, or on its left where it would leave the view
        let left = at.x + PLANE + 4.0 + pill_size.x > rect.right() - 4.0;
        let pill_x = if left {
            at.x - PLANE - 4.0 - pill_size.x
        } else {
            at.x + PLANE + 4.0
        };
        let pill = Rect::from_min_size(egui::pos2(pill_x, at.y - pill_size.y / 2.0), pill_size);
        painter.rect(
            pill,
            CornerRadius::same((pill.height() / 2.0) as u8),
            theme::overlay(),
            Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill.min + vec2(5.0, 2.0), galley, theme::ink());

        let area = Rect::from_center_size(at, egui::Vec2::splat(2.0 * PLANE)).union(pill);
        if let Some((response, _)) = hint::hovered(ui, area, &format!("traffic {}", plane.id)) {
            hint::show(
                ui,
                &response,
                Outline::Rect(area.expand(2.0)),
                Side::Below,
                6.0,
                details(plane, units),
            );
        }
    }
}

/// A plane seen from above, its nose toward `toward`, in its color with a dark rim
fn silhouette(painter: &egui::Painter, at: Pos2, toward: egui::Vec2, color: egui::Color32) {
    let side = vec2(-toward.y, toward.x);
    let p = |forward: f32, right: f32| at + toward * forward * PLANE + side * right * PLANE;
    let rim = Stroke::new(1.0, theme::overlay());
    let parts = [
        // The body
        vec![
            p(1.0, 0.0),
            p(0.7, 0.13),
            p(-0.8, 0.1),
            p(-0.8, -0.1),
            p(0.7, -0.13),
        ],
        // The wings
        vec![p(0.25, 0.0), p(-0.2, 0.95), p(-0.35, 0.95), p(-0.15, 0.0)],
        vec![p(0.25, 0.0), p(-0.15, 0.0), p(-0.35, -0.95), p(-0.2, -0.95)],
        // The tail
        vec![p(-0.6, 0.0), p(-0.95, 0.38), p(-1.0, 0.38), p(-0.85, 0.0)],
        vec![p(-0.6, 0.0), p(-0.85, 0.0), p(-1.0, -0.38), p(-0.95, -0.38)],
    ];
    for part in parts {
        painter.add(Shape::convex_polygon(part, color, rim));
    }
}

/// An aircraft out of the view: an arrow on the edge toward it, with its distance
fn arrow(
    painter: &egui::Painter,
    inside: Rect,
    at: Pos2,
    plane: &Plane,
    color: egui::Color32,
    units: Units,
) {
    let center = inside.center();
    let way = at - center;
    if !way.is_finite() || way.length() < 1.0 {
        return;
    }
    let way = way.normalized();
    // Where the line from the middle toward it leaves the view
    let reach = |half: f32, d: f32| {
        if d.abs() < 1e-6 {
            f32::INFINITY
        } else {
            half / d.abs()
        }
    };
    let s = reach(inside.width() / 2.0, way.x).min(reach(inside.height() / 2.0, way.y));
    let tip = center + way * s;
    let side = vec2(-way.y, way.x);
    painter.add(Shape::convex_polygon(
        vec![
            tip + way * 6.0,
            tip - way * 4.0 + side * 5.0,
            tip - way * 4.0 - side * 5.0,
        ],
        color,
        Stroke::new(1.0, theme::overlay()),
    ));
    let Some(distance) = plane.distance else {
        return;
    };
    let (distance, unit) = units.distance(distance);
    let text = format!("{} {unit}", widgets::number(distance, 1));
    let anchor = tip - way * 10.0;
    let align = Align2([
        if way.x > 0.3 {
            egui::Align::Max
        } else if way.x < -0.3 {
            egui::Align::Min
        } else {
            egui::Align::Center
        },
        if way.y > 0.3 {
            egui::Align::Max
        } else if way.y < -0.3 {
            egui::Align::Min
        } else {
            egui::Align::Center
        },
    ]);
    let galley = painter.layout_no_wrap(text, theme::mono(9.5), theme::ink());
    let size = galley.size() + vec2(8.0, 2.0);
    let pill = align.anchor_size(anchor, size);
    painter.rect(
        pill,
        CornerRadius::same((pill.height() / 2.0) as u8),
        theme::overlay(),
        Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
    painter.galley(pill.min + vec2(4.0, 1.0), galley, theme::ink());
}

/// Its height above the drone, signed, in the user's units
fn height(plane: &Plane, units: Units) -> Option<String> {
    let value = units.convert(Quantity::Length, plane.relative_altitude?);
    let sign = if value >= 0.0 { "+" } else { "" };
    Some(format!(
        "{sign}{}{}",
        widgets::number(value, 0),
        units.unit(Quantity::Length)
    ))
}

/// What the hint of an aircraft tells
fn details(plane: &Plane, units: Units) -> Hint {
    let id = match plane.id_type {
        TrafficId::Icao => "ICAO",
        TrafficId::Flarm => "FLARM",
        TrafficId::Serial => "Serial number",
        TrafficId::Other => "Identifier",
    };
    let mut values = vec![(id, plane.id.to_uppercase())];
    let source = plane.source.and_then(|source| match source {
        TrafficSource::AdsB => Some("ADS-B"),
        TrafficSource::Flarm => Some("FLARM"),
        TrafficSource::RemoteId => Some("Remote ID"),
        TrafficSource::Other => None,
    });
    if let Some(source) = source {
        values.push(("Received by", source.to_owned()));
    }
    if let Some(distance) = plane.distance {
        let (distance, unit) = units.distance(distance);
        values.push((
            "Distance",
            format!("{} {unit}", widgets::number(distance, 1)),
        ));
    }
    if let Some(height) = height(plane, units) {
        values.push(("Above the drone", height));
    }
    if let Some(altitude) = plane.altitude {
        values.push((
            "Altitude",
            format!(
                "{} {}",
                widgets::number(units.convert(Quantity::Length, altitude), 0),
                units.unit(Quantity::Length)
            ),
        ));
    }
    if let Some(speed) = plane.speed {
        values.push((
            "Speed",
            format!(
                "{} {}",
                widgets::number(units.convert(Quantity::Speed, speed), 0),
                units.unit(Quantity::Speed)
            ),
        ));
    }
    if let Some(heading) = plane.heading {
        values.push(("Heading", format!("{heading:.0}°")));
    }
    Hint {
        title: "Aircraft",
        values,
        detail: (plane.severity >= Some(Severity::Caution))
            .then_some("The drone warns of this aircraft."),
    }
}
