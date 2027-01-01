//! The obstacles around the aircraft, from above and from the side: the closer, the nearer their
//! arc.

use std::f32::consts::{FRAC_PI_2, PI};

use dronerefly_flight_display::format::number;
use dronerefly_flight_display::Units;
use dronerefly_model::alerts::OBSTACLE;
use dronerefly_model::{Channel, Direction, Flag, Flight, Quantity, StateCategory};

use crate::paint::{Drawing, Face, Font, Stroke, Tint, Written};

/// Meters at the outer circle
const REACH: f64 = 10.0;
/// Half of an arc, in radians
const SPAN: f32 = 0.55;

const ABOVE: [(Direction, f32); 4] = [
    (Direction::Front, -FRAC_PI_2),
    (Direction::Right, 0.0),
    (Direction::Back, FRAC_PI_2),
    (Direction::Left, PI),
];
const BESIDE: [(Direction, f32); 2] = [(Direction::Up, -FRAC_PI_2), (Direction::Down, FRAC_PI_2)];

pub fn has_obstacles(flight: &Flight) -> bool {
    let mut directions = ABOVE.iter().chain(&BESIDE);
    directions.any(|(direction, _)| flight.has(Channel::Obstacle(*direction)))
}

pub fn draw(flight: &Flight, units: Units, t: f64, w: f32, h: f32) -> Drawing {
    let reach = (h / 2.0 - 26.0).min(w / 4.0 - 20.0).clamp(20.0, 120.0);
    let y = h / 2.0 + 4.0;
    let mut drawing = Drawing::default();
    let sides = [
        (w / 2.0 - reach - 20.0, &ABOVE[..], "From above"),
        (w / 2.0 + reach + 20.0, &BESIDE[..], "From the side"),
    ];
    for (x, directions, name) in sides {
        let at = [x, (y - reach - 14.0).max(8.0)];
        drawing.write(Written::new(name, at, Tint::Soft));
        for part in [0.5, 1.0] {
            drawing.circle([x, y], reach * part, Stroke::new(Tint::Line, 1.0));
        }
        for &(direction, angle) in directions {
            let meters = flight
                .value_at(Channel::Obstacle(direction), t)
                .filter(|meters| meters.is_finite() && *meters > 0.0);
            let Some(meters) = meters else { continue };
            let ink = match meters {
                _ if meters <= OBSTACLE.danger => Tint::Error,
                _ if meters <= OBSTACLE.caution => Tint::Warning,
                _ => Tint::Faint,
            };
            let radius = reach * (meters / REACH).clamp(0.22, 1.0) as f32;
            let shown = number(units.convert(Quantity::Length, meters), 1);
            // Its distance on the side it has room on
            let read = match radius > 34.0 {
                true => radius - 15.0,
                false => radius + 14.0,
            };
            let angles = [angle - SPAN, angle + SPAN];
            drawing.arc([x, y], radius, angles, Stroke::new(ink, 4.0).round());
            let at = [x + angle.cos() * read, y + angle.sin() * read];
            drawing.write(Written::new(shown, at, Tint::Ink).font(Font::NUMBERS));
        }
    }
    aircraft(&mut drawing, sides[0].0, sides[1].0, y);
    let on = |flag| {
        let state = flight.state_at(Channel::Flag(flag), t);
        state.is_some_and(|state| state.category == StateCategory::On)
    };
    let doing = [
        (Flag::ObstacleBraking, "Braking", Tint::Error),
        (Flag::AvoidingObstacle, "Avoiding", Tint::Warning),
    ];
    if let Some((_, name, ink)) = doing.into_iter().find(|(flag, ..)| on(*flag)) {
        let font = Font::new(Face::Sans, 600, 12.0);
        let at = [w / 2.0, y + reach + 12.0];
        drawing.write(Written::new(name, at, ink).font(font));
    }
    drawing
}

/// The aircraft in the middle of both, its nose up then to the right
fn aircraft(drawing: &mut Drawing, above: f32, beside: f32, y: f32) {
    let body = Stroke::new(Tint::Soft, 2.5).round();
    for side in [1.0, -1.0] {
        let down = 11.0 * side;
        drawing.segment([above - 11.0, y - down], [above + 11.0, y + down], body);
    }
    for (right, down) in [(-11.0, -11.0), (11.0, -11.0), (-11.0, 11.0), (11.0, 11.0)] {
        let ink = if down < 0.0 { Tint::Error } else { Tint::Soft };
        drawing.circle([above + right, y + down], 6.0, Stroke::new(ink, 1.5));
    }
    drawing.segment([beside - 13.0, y], [beside + 13.0, y], body);
    for (right, ink) in [(-13.0, Tint::Soft), (13.0, Tint::Error)] {
        let (from, to) = (beside + right - 7.0, beside + right + 7.0);
        let stroke = Stroke::new(ink, 1.5).round();
        drawing.segment([from, y - 5.0], [to, y - 5.0], stroke);
    }
}
