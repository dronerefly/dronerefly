//! The thrust of each motor, on the aircraft seen from behind and above: what is ahead is
//! farther, and smaller.

use std::f32::consts::TAU;

use dronerefly_flight_display::chart::motor_hue;
use dronerefly_model::{Airframe, Channel, Flight, MotorChannel, Rotor};

use crate::paint::{Drawing, Face, Font, Op, Stroke, Tint, Written};

/// Right, ahead and up, the motors about 0.7 from the middle
type Point3 = [f32; 3];

/// How high it is seen from, in radians, and from how far
const ELEVATION: f32 = 0.85;
const DISTANCE: f32 = 2.5;
/// From the middle to a motor
const ARM: f32 = 0.7;
// Opaque: where its parts cross, nothing shows through
const BODY: Tint = Tint::Pair([0xa7abb2, 0x8b8f97]);
const ARMS: Tint = Tint::Pair([0xc3c6cc, 0x5d6068]);

/// For the aircraft whose motors all push up
pub fn has_thrust(flight: &Flight) -> bool {
    !matches!(
        flight.airframe(),
        Airframe::Wing | Airframe::Plane | Airframe::Vtol
    ) && (1..=8).any(|motor| flight.has(Channel::Motor(motor, MotorChannel::Output)))
}

/// Where the motors are, by their numbers: the frame's usual places when the log doesn't tell
pub fn rotors(flight: &Flight) -> Vec<Rotor> {
    let known = flight.rotors().filter(|rotors| !rotors.is_empty());
    let usual = || flight.rotors_as(flight.airframe());
    let rotors = known.unwrap_or_else(usual);
    match rotors.is_empty() {
        false => rotors,
        true => flight.rotors_as(Airframe::Quad),
    }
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
        let near = self.size * DISTANCE / (DISTANCE + ahead * cos - up * sin);
        [
            self.x + right * near,
            self.y - (ahead * sin + up * cos) * near,
        ]
    }

    fn all(&self, points: impl IntoIterator<Item = Point3>) -> Vec<[f32; 2]> {
        points.into_iter().map(|point| self.at(point)).collect()
    }
}

/// A share of a disc from the front, clockwise
fn arc([x, y, z]: Point3, radius: f32, share: f32) -> impl Iterator<Item = Point3> {
    let steps = (72.0 * share).ceil().max(1.0) as u32;
    (0..=steps).map(move |i| {
        let (sin, cos) = (TAU * share * i as f32 / steps as f32).sin_cos();
        [x + sin * radius, y + cos * radius, z]
    })
}

/// Where a motor is: the lower of two on an arm shows under the other
fn place(rotor: &Rotor) -> Point3 {
    let (sin, cos) = (rotor.bearing.to_radians() as f32).sin_cos();
    let up = if rotor.lower { -0.3 } else { 0.05 };
    [sin * ARM, cos * ARM, up]
}

/// The thrust of the `rotors` of the flight at a time
pub fn draw(flight: &Flight, rotors: &[Rotor], t: f64, w: f32, h: f32) -> Drawing {
    let seen = Seen {
        x: w / 2.0,
        // What is near is larger: the middle of the drawing is under the aircraft's
        y: h / 2.0 - h * 0.03,
        size: (w * 0.44).min(h * 0.57).clamp(10.0, 240.0),
    };
    let output = |motor| {
        let output = flight.value_at(Channel::Motor(motor, MotorChannel::Output), t);
        output.filter(|v| v.is_finite())
    };
    let mut drawing = Drawing::default();
    aircraft(&mut drawing, seen, rotors);
    propellers(&mut drawing, seen, rotors, output);
    drawing
}

fn aircraft(drawing: &mut Drawing, seen: Seen, rotors: &[Rotor]) {
    let arm = Stroke::new(ARMS, (seen.size * 0.05).max(2.0)).round();
    for rotor in rotors {
        let [x, y, _] = place(rotor);
        drawing.segment(seen.at([0.0; 3]), seen.at([x, y, 0.0]), arm);
    }
    let body = [
        [-0.1, 0.24, 0.04],
        [0.1, 0.24, 0.04],
        [0.13, -0.24, 0.04],
        [-0.13, -0.24, 0.04],
    ];
    let nose = [[-0.1, 0.25, 0.04], [0.1, 0.25, 0.04], [0.0, 0.4, 0.04]];
    drawing.shape(seen.all(body), BODY);
    drawing.shape(seen.all(nose), Tint::Error);
}

fn propellers(
    drawing: &mut Drawing,
    seen: Seen,
    rotors: &[Rotor],
    output: impl Fn(u8) -> Option<f64>,
) {
    let radius = if rotors.len() > 4 { 0.26 } else { 0.38 };
    // The lower ones first, then the farthest: the others are over them
    let mut order: Vec<usize> = (0..rotors.len()).collect();
    order.sort_by(|a, b| {
        let key = |index: usize| (!rotors[index].lower, -place(&rotors[index])[1]);
        key(*a).partial_cmp(&key(*b)).expect("places are numbers")
    });
    let mut written = Vec::new();
    for index in order {
        let (rotor, motor) = (&rotors[index], index as u8 + 1);
        let at = place(rotor);
        let output = output(motor).map(|v| v.clamp(0.0, 100.0) as f32);
        let ink = match output {
            Some(_) => Tint::Hue(motor_hue(motor)),
            None => Tint::Faint,
        };
        let disc = seen.all(arc(at, radius, 1.0));
        // The arm ends under it
        drawing.shape(disc.clone(), Tint::Content);
        drawing.shape(disc.clone(), ink.opacity(0.16));
        // Filled clockwise from the front with its thrust
        if let Some(output) = output.filter(|output| *output > 0.0) {
            let slice = arc(at, radius, output / 100.0).chain([at]);
            drawing.shape(seen.all(slice), ink.opacity(0.6));
        }
        drawing.0.push(Op::Loop {
            points: disc,
            stroke: Stroke::new(ink, 1.5),
        });
        if let Some(output) = output {
            let [x, y, z] = at;
            // What shows of a lower one is its near side
            let y = if rotor.lower { y - radius * 0.7 } else { y };
            written.push((seen.at([x, y, z]), output));
        }
    }
    if seen.size < 44.0 {
        return;
    }
    let font = Font::new(Face::Mono, 500, 12.0);
    for (at, output) in written {
        let read = Written::new(format!("{output:.0}%"), at, Tint::Ink).font(font);
        drawing.write(read.halo(Tint::Content));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_ahead_is_higher_and_smaller() {
        let seen = Seen {
            x: 0.0,
            y: 0.0,
            size: 100.0,
        };
        let wide = |ahead: f32| seen.at([0.3, ahead, 0.0])[0] - seen.at([-0.3, ahead, 0.0])[0];
        assert!(wide(0.5) < 0.85 * wide(-0.5));
        assert!(seen.at([0.0, 0.5, 0.0])[1] < seen.at([0.0, -0.5, 0.0])[1]);
    }
}
