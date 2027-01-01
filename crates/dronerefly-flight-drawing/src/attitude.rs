//! The attitude of the aircraft: the horizon and the headings around it, beside how far its camera
//! looks down.

use std::f32::consts::{PI, TAU};

use dronerefly_model::{Angle, Channel, Flight};
use dronerefly_session::Channels;

use crate::chart::Read;
use crate::paint::{Color, Drawing, Face, Font, Op, Rect, Stroke, Tint, Written};
use crate::value_at;

/// Of the dial, its marks included
pub const DIAL: f32 = 48.0;
/// Of the horizon, of what is around it, and of the marks on its edge
const DISC: f32 = 32.0;
const RIM: f32 = 41.0;
const MARK: f32 = 7.0;
const WHITE: Tint = Tint::Pair([0xffffff; 2]);
const BLACK: Tint = Tint::Pair([0x16181d; 2]);
const SKY: Tint = Tint::Pair([0x3f74b5; 2]);
const LAND: Tint = Tint::Pair([0x76583a; 2]);
/// Of the home point, as on the land
const HOME: Tint = Tint::Pair([0xffb93d; 2]);
/// The aircraft on the horizon, the same in both themes
const AIRCRAFT: Tint = Tint::Pair([0xff6166; 2]);

pub fn has_attitude(flight: &Flight) -> bool {
    [Angle::Pitch, Angle::Roll]
        .iter()
        .all(|angle| flight.has(Channel::Attitude(*angle)))
}

/// How the aircraft stands, in radians
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stands {
    pub roll: f32,
    pub pitch: f32,
    /// None where the log doesn't tell
    pub yaw: Option<f32>,
    /// Where home is, clockwise from the north; none too near to tell
    pub home: Option<f32>,
}

/// Where home is from the aircraft, in radians clockwise from the north; none too near to tell
pub fn home(channels: Channels<'_>, t: f64) -> Option<f32> {
    let summary = &channels.flight.summary;
    let [lat, lon] = summary.home_position.or(summary.takeoff_position)?;
    let from_lat = value_at(channels, Channel::Latitude, t)?;
    let from_lon = value_at(channels, Channel::Longitude, t)?;
    let (north, east) = (lat - from_lat, (lon - from_lon) * lat.to_radians().cos());
    // Degrees, about three meters
    (north.hypot(east) > 3e-5).then(|| east.atan2(north) as f32)
}

/// The horizon and the headings around it, the north and the way home on its edge, [`DIAL`]
/// points from the origin to the edge. `back` is under the headings.
pub fn dial(drawing: &mut Drawing, stands: &Stands, back: impl Into<Color>) {
    let &Stands {
        roll,
        pitch,
        yaw,
        home,
    } = stands;
    const MIDDLE: [f32; 2] = [0.0; 2];
    let lower = |angle: f32| angle / (PI / 4.0) * DISC;
    let horizon = lower(pitch).clamp(-0.9 * DISC, 0.9 * DISC);
    drawing.disc(MIDDLE, RIM, back);
    let disc = Op::ClipDisc {
        at: MIDDLE,
        radius: DISC,
    };
    let rolled = Op::Place {
        at: MIDDLE,
        turn: -roll,
        scale: 1.0,
    };
    drawing.within(disc, |drawing| {
        drawing.within(rolled, |drawing| {
            drawing.rect(Rect::new(-60.0, -60.0, 120.0, 60.0 + horizon), SKY);
            drawing.rect(Rect::new(-60.0, horizon, 120.0, 60.0), LAND);
            let line = Stroke::new(WHITE.opacity(0.95), 1.5);
            drawing.segment([-60.0, horizon], [60.0, horizon], line);
            // 15 degrees above it and under it
            let line = Stroke::new(WHITE.opacity(0.55), 1.0);
            for y in [horizon - lower(PI / 12.0), horizon + lower(PI / 12.0)] {
                drawing.segment([-6.0, y], [6.0, y], line);
            }
        });
    });
    // The aircraft, which stays level, and what is ahead of it
    let (tip, foot) = (-DISC + 1.5, -DISC + 8.0);
    drawing.shape(vec![[0.0, tip], [-4.0, foot], [4.0, foot]], WHITE);
    let wing = Stroke::new(AIRCRAFT, 2.5).round();
    drawing.segment([-17.0, 0.0], [-7.0, 0.0], wing);
    drawing.segment([7.0, 0.0], [17.0, 0.0], wing);
    drawing.disc(MIDDLE, 2.0, AIRCRAFT);
    let Some(yaw) = yaw else { return };
    // Around, turning as it does: ahead is up
    for index in 0..24 {
        let (sin, cos) = (index as f32 * TAU / 24.0 - yaw).sin_cos();
        let long = if index % 6 == 0 { 5.0 } else { 2.5 };
        let (from, to) = (RIM - 1.5 - long, RIM - 1.5);
        let stroke = Stroke::new(Tint::Ink.opacity(0.5), 1.0);
        drawing.segment([sin * from, -cos * from], [sin * to, -cos * to], stroke);
    }
    let on_rim = |bearing: f32| {
        let (sin, cos) = (bearing - yaw).sin_cos();
        [sin * RIM, -cos * RIM]
    };
    let paper = Tint::Pair([0xffffff, 0x16181d]);
    mark(drawing, "N", on_rim(0.0), MARK, [Tint::Ink, paper]);
    if let Some(home) = home {
        home_mark(drawing, on_rim(home), MARK);
    }
}

fn mark(
    drawing: &mut Drawing,
    letter: &str,
    [x, y]: [f32; 2],
    radius: f32,
    [back, ink]: [Tint; 2],
) {
    drawing.disc([x, y], radius, back);
    let font = Font::new(Face::Sans, 700, 9.0);
    drawing.write(Written::new(letter, [x, y + 0.5], ink).font(font));
}

/// The home point, as the map marks it
pub fn home_mark(drawing: &mut Drawing, at: [f32; 2], radius: f32) {
    mark(drawing, "H", at, radius, [HOME, BLACK]);
}

/// How wide [`tilt`] is
pub const TILT: f32 = 60.0;

/// How far the camera looks down, in degrees, on a scale from 30° up to straight down: `ink` is
/// that of the scale, `back` is under the value
pub fn tilt(
    drawing: &mut Drawing,
    [left, top]: [f32; 2],
    height: f32,
    pitch: Option<f64>,
    ink: Tint,
    back: Tint,
) {
    let x = left + TILT - 10.0;
    let y = |degrees: f32| top + height * ((30.0 - degrees) / 120.0);
    for index in 0..=12 {
        let long = if index % 3 == 0 { 7.0 } else { 4.0 };
        let at = y(30.0 - index as f32 * 10.0);
        let stroke = Stroke::new(ink.opacity(0.8), 1.5);
        drawing.segment([x - long, at], [x + long, at], stroke);
    }
    let Some(pitch) = pitch else { return };
    let at = y((pitch as f32).clamp(-90.0, 30.0));
    drawing.disc([x, at], 6.0, ink);
    drawing.round_rect(Rect::new(left, at - 9.0, 34.0, 18.0), 5.0, back);
    let read = Written::new(format!("{pitch:.0}°"), [left + 17.0, at + 0.5], Tint::Ink);
    drawing.write(read.font(Font::NUMBERS));
}

/// The attitude at a time, with its values under it
pub fn draw(read: &Read, t: f64, w: f32, h: f32) -> Drawing {
    /// Of the values under it
    const VALUES: f32 = 44.0;
    const GAP: f32 = 14.0;
    let flight = read.channels.flight;
    let mut drawing = Drawing::default();
    let [Some(roll), Some(pitch), yaw] = flight.attitude_at(t) else {
        let at = [w / 2.0, h / 2.0];
        drawing.write(Written::new("No attitude at this time", at, Tint::Soft));
        return drawing;
    };
    let has_gimbal = flight.has(Channel::Gimbal(Angle::Pitch));
    let beside = if has_gimbal { TILT + GAP } else { 0.0 };
    let room = (w - beside - 16.0).min(h - VALUES - 12.0);
    let size = room.clamp(40.0, 300.0);
    let left = (w - size - beside) / 2.0;
    let middle = (h - VALUES) / 2.0;
    let stands = Stands {
        roll: roll.to_radians() as f32,
        pitch: pitch.to_radians() as f32,
        yaw: yaw.map(|yaw| yaw.to_radians() as f32),
        home: home(read.channels, t),
    };
    let place = Op::Place {
        at: [left + size / 2.0, middle],
        turn: 0.0,
        scale: size / 2.0 / DIAL,
    };
    drawing.within(place, |drawing| dial(drawing, &stands, Tint::Control));
    if has_gimbal {
        let height = (size * 0.8).max(40.0);
        let at = [left + size + GAP, middle - height / 2.0];
        let gimbal = flight.value_at(Channel::Gimbal(Angle::Pitch), t);
        let gimbal = gimbal.filter(|v| v.is_finite());
        tilt(&mut drawing, at, height, gimbal, Tint::Ink, Tint::Control);
    }

    let mut values = vec![("Pitch", degrees(pitch)), ("Roll", degrees(roll))];
    if let Some(yaw) = yaw {
        let heading = yaw.round().rem_euclid(360.0);
        values.push(("Heading", format!("{heading:03.0}°")));
    }
    // Not far from each other in a wide panel
    let step = (w / values.len() as f32).min(110.0);
    let first = (w - step * (values.len() - 1) as f32) / 2.0;
    for (index, (name, value)) in values.into_iter().enumerate() {
        let (x, y) = (first + index as f32 * step, h - 24.0);
        let font = Font::new(Face::Mono, 500, 13.0);
        let value = Written::new(value, [x, y], Tint::Ink).font(font);
        drawing.write(value.standing());
        drawing.write(Written::new(name, [x, y + 14.0], Tint::Soft).standing());
    }
    drawing
}

/// Without a sign on 0
fn degrees(value: f64) -> String {
    match (value * 10.0).round() / 10.0 {
        0.0 => "0.0°".to_owned(),
        value => format!("{value:.1}°"),
    }
}

#[cfg(test)]
mod tests {
    use super::degrees;

    #[test]
    fn a_zero_has_no_sign() {
        assert_eq!(degrees(-0.02), "0.0°");
        assert_eq!(degrees(-12.34), "-12.3°");
    }
}
