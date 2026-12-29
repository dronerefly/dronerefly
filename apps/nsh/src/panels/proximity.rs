//! The obstacles around the aircraft, from above and from the side: the closer, the nearer their
//! arc.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

use dronerefly_flight_display::format::number;
use dronerefly_model::alerts::OBSTACLE;
use dronerefly_model::{Channel, Direction, Flag, Flight, Quantity, StateCategory};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap};
use nsh_core::prelude::*;

use super::{painted, segment};
use crate::look::{self, CANVAS_FONT, CANVAS_MONO, ERROR, INK, WARNING, line};
use crate::player::Player;
use crate::settings::units;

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

pub fn proximity(player: &Rc<Player>) -> View {
    let player = player.clone();
    painted(move |w, h| {
        let t = player.read_at();
        let flight = &player.flight;
        let reach = (h / 2.0 - 26.0).min(w / 4.0 - 20.0).clamp(20.0, 120.0);
        let y = h / 2.0 + 4.0;
        let mut p = Painter::new()
            .text_align(CanvasTextAlign::Center)
            .text_baseline(CanvasTextBaseline::Middle);
        let sides = [
            (w / 2.0 - reach - 20.0, &ABOVE[..], "From above"),
            (w / 2.0 + reach + 20.0, &BESIDE[..], "From the side"),
        ];
        for (x, directions, name) in sides {
            p = p
                .font(CANVAS_FONT)
                .fill_color(color(look::ink_2()))
                .fill_text(name, x, (y - reach - 14.0).max(8.0))
                .stroke_color(color(line()))
                .line_width(1.0);
            for part in [0.5, 1.0] {
                p = p.begin_path().arc(x, y, reach * part, 0.0, TAU).stroke();
            }
            for &(direction, angle) in directions {
                let meters = flight
                    .value_at(Channel::Obstacle(direction), t)
                    .filter(|meters| meters.is_finite() && *meters > 0.0);
                let Some(meters) = meters else { continue };
                let ink = match meters {
                    _ if meters <= OBSTACLE.danger => ERROR,
                    _ if meters <= OBSTACLE.caution => WARNING,
                    _ => look::ink_3(),
                };
                let radius = reach * (meters / REACH).clamp(0.22, 1.0) as f32;
                let shown = number(units().convert(Quantity::Length, meters), 1);
                // Its distance on the side it has room on
                let read = match radius > 34.0 {
                    true => radius - 15.0,
                    false => radius + 14.0,
                };
                p = p
                    .stroke_color(color(ink))
                    .line_width(4.0)
                    .line_cap(LineCap::Round)
                    .begin_path()
                    .arc(x, y, radius, angle - SPAN, angle + SPAN)
                    .stroke()
                    .font(CANVAS_MONO)
                    .fill_color(color(INK))
                    .fill_text(&shown, x + angle.cos() * read, y + angle.sin() * read);
            }
        }
        p = aircraft(p, sides[0].0, sides[1].0, y);
        let on = |flag| {
            let state = flight.state_at(Channel::Flag(flag), t);
            state.is_some_and(|state| state.category == StateCategory::On)
        };
        let doing = [
            (Flag::ObstacleBraking, "Braking", ERROR),
            (Flag::AvoidingObstacle, "Avoiding", WARNING),
        ];
        match doing.into_iter().find(|(flag, ..)| on(*flag)) {
            Some((_, name, ink)) => p
                .font("600 12px Inter, sans-serif")
                .fill_color(color(ink))
                .fill_text(name, w / 2.0, y + reach + 12.0),
            None => p,
        }
    })
}

/// The aircraft in the middle of both, its nose up then to the right
fn aircraft(mut p: Painter, above: f32, beside: f32, y: f32) -> Painter {
    p = p.stroke_color(color(look::ink_2())).line_width(2.5);
    for side in [1.0, -1.0] {
        p = segment(
            p,
            [above - 11.0, y - 11.0 * side],
            [above + 11.0, y + 11.0 * side],
        );
    }
    p = p.line_width(1.5);
    for (right, down) in [(-11.0, -11.0), (11.0, -11.0), (-11.0, 11.0), (11.0, 11.0)] {
        let ink = if down < 0.0 { ERROR } else { look::ink_2() };
        p = p
            .stroke_color(color(ink))
            .begin_path()
            .arc(above + right, y + down, 6.0, 0.0, TAU)
            .stroke();
    }
    p = p.stroke_color(color(look::ink_2())).line_width(2.5);
    p = segment(p, [beside - 13.0, y], [beside + 13.0, y]).line_width(1.5);
    for (right, ink) in [(-13.0, look::ink_2()), (13.0, ERROR)] {
        p = p.stroke_color(color(ink));
        p = segment(
            p,
            [beside + right - 7.0, y - 5.0],
            [beside + right + 7.0, y - 5.0],
        );
    }
    p
}
