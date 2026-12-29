//! The attitude of the aircraft: the horizon and the headings around it, as over the map, beside
//! how far its camera looks down.

use std::f32::consts::{PI, TAU};
use std::rc::Rc;

use dronerefly_model::{Angle, Channel, Flight};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap};
use nsh_core::prelude::*;

use super::{painted, rect, segment};
use crate::look::{self, CANVAS_FONT, CONTROL, INK};
use crate::player::Player;

/// Of the dial, its marks included
pub const DIAL: f32 = 48.0;
/// Of the horizon, of what is around it, and of the marks on its edge
const DISC: f32 = 32.0;
const RIM: f32 = 41.0;
const MARK: f32 = 7.0;
/// Of the home point, as on the land
const HOME: u32 = 0xffb93d;
/// The aircraft on the horizon, the same in both themes
const AIRCRAFT: u32 = 0xff6166;

pub fn has_attitude(flight: &Flight) -> bool {
    [Angle::Pitch, Angle::Roll]
        .iter()
        .all(|angle| flight.has(Channel::Attitude(*angle)))
}

/// How the aircraft stands, in radians
pub struct Stands {
    pub roll: f32,
    pub pitch: f32,
    /// None where the log doesn't tell
    pub yaw: Option<f32>,
    /// Where home is, clockwise from the north; none too near to tell
    pub home: Option<f32>,
}

/// The horizon and the headings around it, the north and the way home on its edge: around the
/// painter's origin, [`DIAL`] points from it to the edge. `back` is under the headings.
pub fn dial(p: Painter, stands: &Stands, back: AdaptiveColor) -> Painter {
    let &Stands {
        roll,
        pitch,
        yaw,
        home,
    } = stands;
    let lower = |angle: f32| angle / (PI / 4.0) * DISC;
    let horizon = lower(pitch).clamp(-0.9 * DISC, 0.9 * DISC);
    let white = rgb(0xffffff).to_hsla();
    let mut p = p
        .fill_color(color(back))
        .begin_path()
        .arc(0.0, 0.0, RIM, 0.0, TAU)
        .fill()
        .save()
        .begin_path()
        .arc(0.0, 0.0, DISC, 0.0, TAU)
        .clip()
        .rotate(Radians(-roll))
        .fill_color(rgb(0x3f74b5).to_hsla())
        .fill_rect(-60.0, -60.0, 120.0, 60.0 + horizon)
        .fill_color(rgb(0x76583a).to_hsla())
        .fill_rect(-60.0, horizon, 120.0, 60.0)
        .stroke_color(white.opacity(0.95))
        .line_width(1.5);
    p = segment(p, [-60.0, horizon], [60.0, horizon])
        .stroke_color(white.opacity(0.55))
        .line_width(1.0);
    // 15 degrees above it and under it
    for y in [horizon - lower(PI / 12.0), horizon + lower(PI / 12.0)] {
        p = segment(p, [-6.0, y], [6.0, y]);
    }
    // The aircraft, which stays level, and what is ahead of it
    p = p
        .restore()
        .save()
        .fill_color(white)
        .begin_path()
        .move_to(0.0, -DISC + 1.5)
        .line_to(-4.0, -DISC + 8.0)
        .line_to(4.0, -DISC + 8.0)
        .close_path()
        .fill()
        .stroke_color(rgb(AIRCRAFT).to_hsla())
        .line_width(2.5)
        .line_cap(LineCap::Round);
    p = segment(p, [-17.0, 0.0], [-7.0, 0.0]);
    p = segment(p, [7.0, 0.0], [17.0, 0.0])
        .restore()
        .fill_color(rgb(AIRCRAFT).to_hsla())
        .begin_path()
        .arc(0.0, 0.0, 2.0, 0.0, TAU)
        .fill();
    let Some(yaw) = yaw else { return p };
    // Around, turning as it does: ahead is up
    p = p.stroke_color(color(INK).opacity(0.5)).line_width(1.0);
    for index in 0..24 {
        let (sin, cos) = (index as f32 * TAU / 24.0 - yaw).sin_cos();
        let long = if index % 6 == 0 { 5.0 } else { 2.5 };
        let (from, to) = (RIM - 1.5 - long, RIM - 1.5);
        p = segment(p, [sin * from, -cos * from], [sin * to, -cos * to]);
    }
    let on_rim = |bearing: f32| {
        let (sin, cos) = (bearing - yaw).sin_cos();
        [sin * RIM, -cos * RIM]
    };
    let paper = AdaptiveColor::rgb(0xffffff, 0x16181d);
    p = mark(p, "N", on_rim(0.0), MARK, [color(INK), color(paper)]);
    match home {
        Some(home) => home_mark(p, on_rim(home), MARK),
        None => p,
    }
}

fn mark(
    p: Painter,
    letter: &str,
    [x, y]: [f32; 2],
    radius: f32,
    [back, ink]: [Hsla; 2],
) -> Painter {
    p.fill_color(back)
        .begin_path()
        .arc(x, y, radius, 0.0, TAU)
        .fill()
        .fill_color(ink)
        .font("700 9px Inter, sans-serif")
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(letter, x, y + 0.5)
}

/// The home point, as the map marks it
pub fn home_mark(p: Painter, at: [f32; 2], radius: f32) -> Painter {
    let colors = [HOME, 0x16181d].map(|ink| rgb(ink).to_hsla());
    mark(p, "H", at, radius, colors)
}

/// How wide [`tilt`] is
pub const TILT: f32 = 60.0;

/// How far the camera looks down, in degrees, on a scale from 30° up to straight down: `ink` is
/// that of the scale, `back` is under the value
pub fn tilt(
    p: Painter,
    [left, top]: [f32; 2],
    height: f32,
    pitch: Option<f64>,
    ink: Hsla,
    back: AdaptiveColor,
) -> Painter {
    let x = left + TILT - 10.0;
    let y = |degrees: f32| top + height * ((30.0 - degrees) / 120.0);
    let mut p = p.stroke_color(ink.opacity(0.8)).line_width(1.5);
    for index in 0..=12 {
        let long = if index % 3 == 0 { 7.0 } else { 4.0 };
        let at = y(30.0 - index as f32 * 10.0);
        p = segment(p, [x - long, at], [x + long, at]);
    }
    let Some(pitch) = pitch else { return p };
    let at = y((pitch as f32).clamp(-90.0, 30.0));
    p.fill_color(ink)
        .begin_path()
        .arc(x, at, 6.0, 0.0, TAU)
        .fill()
        .fill_color(color(back))
        .begin_path()
        .round_rect(rect(left, at - 9.0, 34.0, 18.0), px(5.0))
        .fill()
        .fill_color(color(INK))
        .font("11px 'Geist Mono', monospace")
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(&format!("{pitch:.0}°"), left + 17.0, at + 0.5)
}

pub fn attitude(player: &Rc<Player>) -> View {
    let player = player.clone();
    let has_gimbal = player.flight.has(Channel::Gimbal(Angle::Pitch));
    painted(move |w, h| {
        /// Of the values under it
        const VALUES: f32 = 44.0;
        const GAP: f32 = 14.0;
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
        let beside = if has_gimbal { TILT + GAP } else { 0.0 };
        let room = (w - beside - 16.0).min(h - VALUES - 12.0);
        let size = room.clamp(40.0, 300.0);
        let left = (w - size - beside) / 2.0;
        let middle = (h - VALUES) / 2.0;
        let stands = Stands {
            roll: roll.to_radians() as f32,
            pitch: pitch.to_radians() as f32,
            yaw: yaw.map(|yaw| yaw.to_radians() as f32),
            home: crate::map::home(&player, t),
        };
        let scale = size / 2.0 / DIAL;
        let mut p = p
            .save()
            .translate(left + size / 2.0, middle)
            .scale(scale, scale);
        p = dial(p, &stands, CONTROL).restore();
        if has_gimbal {
            let height = (size * 0.8).max(40.0);
            let at = [left + size + GAP, middle - height / 2.0];
            let gimbal = flight.value_at(Channel::Gimbal(Angle::Pitch), t);
            let gimbal = gimbal.filter(|v| v.is_finite());
            p = tilt(p, at, height, gimbal, color(INK), CONTROL);
        }

        let mut values = vec![("Pitch", degrees(pitch)), ("Roll", degrees(roll))];
        if let Some(yaw) = yaw {
            let heading = yaw.round().rem_euclid(360.0);
            values.push(("Heading", format!("{heading:03.0}°")));
        }
        // Not far from each other in a wide panel
        let step = (w / values.len() as f32).min(110.0);
        let first = (w - step * (values.len() - 1) as f32) / 2.0;
        p = p
            .text_align(CanvasTextAlign::Center)
            .text_baseline(CanvasTextBaseline::Alphabetic);
        for (index, (name, value)) in values.into_iter().enumerate() {
            let (x, y) = (first + index as f32 * step, h - 24.0);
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

#[cfg(test)]
mod tests {
    use super::degrees;

    #[test]
    fn a_zero_has_no_sign() {
        assert_eq!(degrees(-0.02), "0.0°");
        assert_eq!(degrees(-12.34), "-12.3°");
    }
}
