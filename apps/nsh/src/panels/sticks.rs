//! The two sticks of the remote controller, with where they were just before.

use std::f32::consts::TAU;
use std::rc::Rc;

use dronerefly_flight_display::sticks::{axes, name};
use nsh_core::canvas::{CanvasTextAlign, LineCap, LineJoin};
use nsh_core::prelude::*;

use super::{painted, segment};
use crate::look::{self, ACCENT, CANVAS_FONT, line};
use crate::player::Player;
use crate::settings::settings;

/// Seconds behind the sticks
const TRAIL: f64 = 2.0;
/// Their positions behind are read at the same times from a frame to the next, multiples of this,
/// so that the line stays still as it goes
const STEP: f64 = 0.02;

pub fn sticks(player: &Rc<Player>) -> View {
    let player = player.clone();
    painted(move |w, h| {
        let t = player.read_at();
        let mode = settings().sticks.get();
        let radius = ((h - 40.0) / 2.0).min(w / 4.0 - 16.0).clamp(12.0, 84.0);
        let y = (h - 18.0) / 2.0 + 2.0;
        let mut p = Painter::new();
        for (side, x) in [w / 2.0 - radius - 16.0, w / 2.0 + radius + 16.0]
            .into_iter()
            .enumerate()
        {
            p = p
                .stroke_color(color(line()))
                .line_width(1.5)
                .begin_path()
                .arc(x, y, radius, 0.0, TAU)
                .stroke()
                .line_width(1.0);
            p = segment(p, [x - radius, y], [x + radius, y]);
            p = segment(p, [x, y - radius], [x, y + radius]);
            let value = |t: f64| axes(&player.flight, t.max(0.0), mode)?[side];
            // The gate is round here: a corner is on its edge
            let at = |[right, up]: [f32; 2]| {
                let by = radius * 0.86 / right.hypot(up).max(1.0);
                (x + right * by, y - up * by)
            };
            let from = (t - TRAIL).max(0.0);
            let (first, last) = ((from / STEP).ceil() as u32, (t / STEP).floor() as u32);
            let trail: Vec<_> = std::iter::once(from)
                .chain((first..=last).map(|k| f64::from(k) * STEP))
                .chain([t])
                .filter_map(value)
                .map(at)
                .collect();
            if let Some((first, rest)) = trail.split_first() {
                p = p
                    .stroke_color(color(ACCENT).opacity(0.35))
                    .line_width(2.0)
                    .line_cap(LineCap::Round)
                    .line_join(LineJoin::Round)
                    .begin_path()
                    .move_to(first.0, first.1);
                p = rest.iter().fold(p, |p, to| p.line_to(to.0, to.1)).stroke();
            }
            let now = value(t);
            if let Some((x, y)) = now.map(at) {
                p = p
                    .fill_color(color(ACCENT))
                    .begin_path()
                    .arc(x, y, (radius * 0.1).max(5.0), 0.0, TAU)
                    .fill();
            }
            let [right, up] = mode.axes()[side];
            let percent = |axis: usize| match now {
                // Without a sign on 0
                Some(axes) => format!("{}%", (axes[axis] * 100.0).round() as i32),
                None => "–".to_owned(),
            };
            let read = format!(
                "{} {}, {} {}",
                name(up),
                percent(1),
                name(right).to_lowercase(),
                percent(0)
            );
            p = p
                .font(CANVAS_FONT)
                .text_align(CanvasTextAlign::Center)
                .fill_color(color(look::ink_2()))
                .fill_text(&read, x, y + radius + 17.0);
        }
        p
    })
}
