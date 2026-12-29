//! The attitude of the aircraft: seen from behind and above, over a ring that turns with its
//! heading, with the thrust of each motor and what the camera sees.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

use dronerefly_flight_display::chart::motor_hue;
use dronerefly_model::{Airframe, Angle, Channel, Flight, MotorChannel, Rotor};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use super::{painted, segment};
use crate::look::{self, ACCENT, CANVAS_FONT, CONTENT, ERROR, INK, WARNING, hue, line};
use crate::player::Player;

/// Right, ahead and up, the ring at 1
type Point3 = [f32; 3];

/// How high it is seen from, in radians
const ELEVATION: f32 = 0.95;
/// Where the ring lies, under the aircraft
const GROUND: f32 = -0.25;
/// From the middle to a motor
const ARM: f32 = 0.7;

pub fn has_attitude(flight: &Flight) -> bool {
    [Angle::Pitch, Angle::Roll]
        .iter()
        .all(|angle| flight.has(Channel::Attitude(*angle)))
}

/// The drawing's place on the canvas
#[derive(Clone, Copy)]
struct Seen {
    x: f32,
    y: f32,
    size: f32,
}

impl Seen {
    fn at(&self, [right, ahead, up]: Point3) -> [f32; 2] {
        let (sin, cos) = ELEVATION.sin_cos();
        [
            self.x + right * self.size,
            self.y - (ahead * cos + up * sin) * self.size,
        ]
    }

    /// The outline of points, closed
    fn outline(&self, p: Painter, points: impl IntoIterator<Item = Point3>) -> Painter {
        let mut p = p.begin_path();
        for (index, point) in points.into_iter().enumerate() {
            let [x, y] = self.at(point);
            p = match index {
                0 => p.move_to(x, y),
                _ => p.line_to(x, y),
            };
        }
        p.close_path()
    }

    fn on_ring(&self, bearing: f32, radius: f32) -> [f32; 2] {
        self.at([bearing.sin() * radius, bearing.cos() * radius, GROUND])
    }
}

pub fn attitude(player: &Rc<Player>) -> View {
    let player = player.clone();
    let rotors = rotors(&player.flight);
    painted(move |w, h| {
        let (t, flight) = (player.read_at(), &player.flight);
        let p = Painter::new()
            .font(CANVAS_FONT)
            .text_align(CanvasTextAlign::Center)
            .text_baseline(CanvasTextBaseline::Middle);
        let [Some(roll), Some(pitch), yaw] = flight.attitude_at(t) else {
            return p.fill_color(color(look::ink_2())).fill_text(
                "No attitude at this time",
                w / 2.0,
                h / 2.0,
            );
        };
        // The values beside it in a wide panel, else under it
        let beside = w > h * 1.45 && w > 300.0;
        let (room_w, room_h) = match beside {
            true => (w - 150.0, h),
            false => (w, h - 44.0),
        };
        let seen = Seen {
            x: room_w / 2.0,
            y: room_h / 2.0 + 4.0,
            size: (room_w * 0.4).min(room_h * 0.6).clamp(10.0, 150.0),
        };
        let at = |channel| flight.value_at(channel, t).filter(|v| v.is_finite());
        let p = match yaw {
            Some(yaw) => {
                let home = crate::map::home(&player, t);
                ring(p, seen, yaw.to_radians() as f32, home)
            }
            None => p,
        };
        let gimbal = at(Channel::Gimbal(Angle::Pitch));
        let turned = Turned::new(pitch, roll);
        let mut p = match flight.airframe() {
            Airframe::Wing | Airframe::Plane | Airframe::Vtol => wing(p, seen, &turned),
            _ => multirotor(p, seen, &turned, &rotors, |motor| {
                at(Channel::Motor(motor, MotorChannel::Output))
            }),
        };
        if let Some(gimbal) = gimbal {
            p = camera(p, seen, &turned, (gimbal - pitch).to_radians() as f32);
        }

        if let Some(yaw) = yaw {
            p = bearings(p, seen, yaw.to_radians() as f32);
        }

        let mut values = vec![("Pitch", degrees(pitch)), ("Roll", degrees(roll))];
        if let Some(yaw) = yaw {
            let heading = yaw.round().rem_euclid(360.0);
            values.push(("Heading", format!("{heading:03.0}°")));
        }
        if let Some(gimbal) = gimbal {
            values.push(("Gimbal", degrees(gimbal)));
        }
        let count = values.len() as f32;
        p = p.text_baseline(CanvasTextBaseline::Alphabetic);
        if beside {
            p = p.text_align(CanvasTextAlign::Left);
        }
        for (index, (name, value)) in values.into_iter().enumerate() {
            let index = index as f32;
            let (x, y) = match beside {
                true => (w - 134.0, h / 2.0 - count * 17.0 + index * 34.0 + 12.0),
                false => ((index + 0.5) * w / count, h - 24.0),
            };
            p = p
                .font("500 13px 'Geist Mono', monospace")
                .fill_color(color(INK))
                .fill_text(&value, x, y)
                .font(CANVAS_FONT)
                .fill_color(color(look::ink_2()))
                .fill_text(name, x, y + 14.0);
        }
        p
    })
}

/// Without a sign on 0
fn degrees(value: f64) -> String {
    match (value * 10.0).round() / 10.0 {
        0.0 => "0.0°".to_owned(),
        value => format!("{value:.1}°"),
    }
}

/// Where the motors are, by their numbers: the frame's usual places when the log doesn't tell
fn rotors(flight: &Flight) -> Vec<Rotor> {
    let known = flight.rotors().filter(|rotors| !rotors.is_empty());
    let usual = || flight.rotors_as(flight.airframe());
    let rotors = known.unwrap_or_else(usual);
    match rotors.is_empty() {
        false => rotors,
        true => flight.rotors_as(Airframe::Quad),
    }
}

fn ring(mut p: Painter, seen: Seen, yaw: f32, home: Option<f32>) -> Painter {
    let circle = (0..90).map(|i| {
        let angle = i as f32 * TAU / 90.0;
        [angle.sin(), angle.cos(), GROUND]
    });
    p = seen
        .outline(p, circle)
        .stroke_color(color(line()))
        .line_width(1.5)
        .stroke()
        .stroke_color(color(look::ink_3()));
    for index in 0..12 {
        let bearing = index as f32 * TAU / 12.0 - yaw;
        p = segment(p, seen.on_ring(bearing, 1.0), seen.on_ring(bearing, 0.94));
    }
    let Some(home) = home else { return p };
    let [x, y] = seen.on_ring(home - yaw, 1.0);
    p.fill_color(color(WARNING))
        .begin_path()
        .arc(x, y, 8.0, 0.0, TAU)
        .fill()
        .font("600 10px Inter, sans-serif")
        .fill_color(rgb(0x16181d).to_hsla())
        .fill_text("H", x, y + 0.5)
        .font(CANVAS_FONT)
}

/// The names of the bearings, over the aircraft: readable where a propeller is behind
fn bearings(mut p: Painter, seen: Seen, yaw: f32) -> Painter {
    p = p
        .line_join(LineJoin::Round)
        .stroke_color(color(CONTENT))
        .line_width(3.0);
    for (index, name) in ["N", "E", "S", "W"].into_iter().enumerate() {
        let [x, y] = seen.on_ring(index as f32 * FRAC_PI_2 - yaw, 1.14);
        let ink = if index == 0 { ERROR } else { look::ink_2() };
        p = p
            .stroke_text(name, x, y)
            .fill_color(color(ink))
            .fill_text(name, x, y);
    }
    p
}

/// The rotation of the aircraft: its roll about its length, then its pitch about its width
struct Turned {
    roll: (f32, f32),
    pitch: (f32, f32),
}

impl Turned {
    fn new(pitch: f64, roll: f64) -> Turned {
        Turned {
            roll: (roll.to_radians() as f32).sin_cos(),
            pitch: (pitch.to_radians() as f32).sin_cos(),
        }
    }

    fn of(&self, [x, y, z]: Point3) -> Point3 {
        let ((sr, cr), (sp, cp)) = (self.roll, self.pitch);
        let (x, z) = (x * cr + z * sr, z * cr - x * sr);
        [x, y * cp - z * sp, y * sp + z * cp]
    }
}

fn multirotor(
    mut p: Painter,
    seen: Seen,
    turned: &Turned,
    rotors: &[Rotor],
    output: impl Fn(u8) -> Option<f64>,
) -> Painter {
    let place = |rotor: &Rotor| {
        let bearing = rotor.bearing.to_radians() as f32;
        // The lower of two on an arm shows under the other
        let up = if rotor.lower { -0.12 } else { 0.05 };
        [bearing.sin() * ARM, bearing.cos() * ARM, up]
    };
    p = p
        .line_cap(LineCap::Round)
        .stroke_color(color(look::ink_2()))
        .line_width((seen.size * 0.045).max(2.0));
    for rotor in rotors {
        let [x, y, _] = place(rotor);
        p = segment(
            p,
            seen.at(turned.of([0.0; 3])),
            seen.at(turned.of([x, y, 0.0])),
        );
    }
    p = p.line_width(1.5);
    let crowd = if rotors.len() > 4 { 0.24 } else { 0.36 };
    let mut written = Vec::new();
    // The lower ones first, under the others
    let mut order: Vec<usize> = (0..rotors.len()).collect();
    order.sort_by_key(|index| !rotors[*index].lower);
    for index in order {
        let rotor = &rotors[index];
        let motor = index as u8 + 1;
        let [x, y, z] = place(rotor);
        let output = output(motor).map(|v| v.clamp(0.0, 100.0) as f32);
        let front = rotor.bearing.to_radians().cos() > 0.1;
        let radius = if output.is_some() {
            crowd
        } else {
            crowd * 0.75
        };
        let disc = |share: f32| {
            let steps = (72.0 * share).ceil() as u32;
            (0..=steps).map(move |i| {
                let angle = TAU * share * i as f32 / steps.max(1) as f32;
                [x + angle.sin() * radius, y + angle.cos() * radius, z]
            })
        };
        let turn = |points: Vec<Point3>| points.into_iter().map(|point| turned.of(point));
        let whole = || turn(disc(1.0).collect());
        let ink = match (output, front) {
            (Some(_), _) => color(hue(motor_hue(motor))),
            (None, true) => color(ERROR),
            (None, false) => color(look::ink_2()),
        };
        // Filled clockwise from the front with its thrust
        p = seen
            .outline(p, whole())
            .fill_color(ink.opacity(if output.is_some() { 0.14 } else { 0.2 }))
            .fill();
        if let Some(output) = output.filter(|output| *output > 0.0) {
            let mut slice: Vec<Point3> = disc(output / 100.0).collect();
            slice.push([x, y, z]);
            p = seen
                .outline(p, turn(slice))
                .fill_color(ink.opacity(0.55))
                .fill();
        }
        p = seen.outline(p, whole()).stroke_color(ink).stroke();
        if let Some(output) = output.filter(|_| seen.size > 44.0 && !rotor.lower) {
            written.push((seen.at(turned.of([x, y, z])), output));
        }
    }
    let body = [
        [-0.1, 0.24, 0.04],
        [0.1, 0.24, 0.04],
        [0.13, -0.24, 0.04],
        [-0.13, -0.24, 0.04],
    ];
    let nose = [[-0.09, 0.25, 0.04], [0.09, 0.25, 0.04], [0.0, 0.4, 0.04]];
    p = seen
        .outline(p, body.map(|point| turned.of(point)))
        .fill_color(color(look::ink_2()))
        .fill();
    p = seen
        .outline(p, nose.map(|point| turned.of(point)))
        .fill_color(color(ERROR))
        .fill();
    p = p
        .font("500 11px 'Geist Mono', monospace")
        .line_join(LineJoin::Round)
        .stroke_color(color(CONTENT))
        .line_width(3.0)
        .fill_color(color(INK));
    for ([x, y], output) in written {
        let read = format!("{output:.0}%");
        p = p.stroke_text(&read, x, y).fill_text(&read, x, y);
    }
    p.font(CANVAS_FONT)
}

fn wing(p: Painter, seen: Seen, turned: &Turned) -> Painter {
    let half = |side: f32| {
        [
            [0.0, 0.5, 0.0],
            [side * 0.95, -0.3, 0.05],
            [side * 0.9, -0.45, 0.05],
            [0.0, -0.25, 0.0],
        ]
        .map(|point| turned.of(point))
    };
    let p = seen
        .outline(p, half(-1.0))
        .fill_color(color(look::ink_3()))
        .fill();
    let p = seen
        .outline(p, half(1.0))
        .fill_color(color(look::ink_2()))
        .fill();
    let nose = [[-0.07, 0.42, 0.01], [0.07, 0.42, 0.01], [0.0, 0.52, 0.01]];
    seen.outline(p, nose.map(|point| turned.of(point)))
        .fill_color(color(ERROR))
        .fill()
}

/// What the camera sees, `down` radians from where the nose points
fn camera(mut p: Painter, seen: Seen, turned: &Turned, down: f32) -> Painter {
    const FAR: f32 = 0.42;
    const LENS: f32 = 0.26;
    let (sin, cos) = down.sin_cos();
    let corners = [(-0.16, 0.1), (0.16, 0.1), (0.16, -0.1), (-0.16, -0.1)]
        .map(|(x, up)| turned.of([x, LENS + FAR * cos - up * sin, FAR * sin + up * cos]));
    let lens = seen.at(turned.of([0.0, LENS, 0.0]));
    p = seen
        .outline(p, corners)
        .fill_color(color(ACCENT).opacity(0.16))
        .fill()
        .stroke_color(color(ACCENT))
        .stroke()
        .stroke_color(color(ACCENT).opacity(0.6))
        .line_width(1.0);
    corners
        .into_iter()
        .fold(p, |p, corner| segment(p, lens, seen.at(corner)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pitch_up_raises_the_nose_and_a_roll_to_the_right_lowers_the_right() {
        let near = |a: Point3, b: Point3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(near(
            Turned::new(90.0, 0.0).of([0.0, 1.0, 0.0]),
            [0.0, 0.0, 1.0]
        ));
        assert!(near(
            Turned::new(0.0, 90.0).of([1.0, 0.0, 0.0]),
            [0.0, 0.0, -1.0]
        ));
        assert_eq!(degrees(-0.02), "0.0°");
    }
}
