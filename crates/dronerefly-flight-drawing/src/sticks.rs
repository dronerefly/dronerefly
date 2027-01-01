//! The two sticks of the remote controller, with where they were just before.

use dronerefly_flight_display::sticks::{axes, name, StickMode};
use dronerefly_model::Flight;

use crate::paint::{Drawing, Stroke, Tint, Written};

/// Seconds behind the sticks
const TRAIL: f64 = 2.0;
/// Their positions behind are read at the same times from a frame to the next, multiples of this,
/// so that the line stays still as it goes
const STEP: f64 = 0.02;
/// Of a line of text under a stick
const LINE: f32 = 18.0;
/// The room of the longest text under a stick, on one line
const READ: f32 = 156.0;

pub fn draw(flight: &Flight, mode: StickMode, t: f64, w: f32, h: f32) -> Drawing {
    let radius = |under: f32| {
        let radius = ((h - under - 22.0) / 2.0).min(w / 4.0 - 16.0);
        radius.clamp(12.0, 84.0)
    };
    // By the room and not by the values, which change as it plays
    let apart = radius(LINE) + 16.0;
    let in_one = apart * 2.0 >= READ && w / 2.0 - apart >= READ / 2.0;
    let under = if in_one { LINE } else { 2.0 * LINE };
    let radius = radius(under);
    let y = (h - under) / 2.0 + 2.0;
    let mut drawing = Drawing::default();
    let sides = [w / 2.0 - radius - 16.0, w / 2.0 + radius + 16.0];
    for (side, x) in sides.into_iter().enumerate() {
        drawing.circle([x, y], radius, Stroke::new(Tint::Line, 1.5));
        let line = Stroke::new(Tint::Line, 1.0);
        drawing.segment([x - radius, y], [x + radius, y], line);
        drawing.segment([x, y - radius], [x, y + radius], line);
        let value = |t: f64| axes(flight, t.max(0.0), mode)?[side];
        // The gate is round here: a corner is on its edge
        let at = |[right, up]: [f32; 2]| {
            let by = radius * 0.86 / right.hypot(up).max(1.0);
            [x + right * by, y - up * by]
        };
        let from = (t - TRAIL).max(0.0);
        let (first, last) = ((from / STEP).ceil() as u32, (t / STEP).floor() as u32);
        let trail: Vec<_> = std::iter::once(from)
            .chain((first..=last).map(|k| f64::from(k) * STEP))
            .chain([t])
            .filter_map(value)
            .map(at)
            .collect();
        if trail.len() > 1 {
            drawing.line(trail, Stroke::new(Tint::Accent.opacity(0.35), 2.0).round());
        }
        let now = value(t);
        if let Some(at) = now.map(at) {
            drawing.disc(at, (radius * 0.1).max(5.0), Tint::Accent);
        }
        let [right, up] = mode.axes()[side];
        let percent = |axis: usize| match now {
            // Without a sign on 0
            Some(axes) => format!("{}%", (axes[axis] * 100.0).round() as i32),
            None => "–".to_owned(),
        };
        let (up, right) = ((name(up), percent(1)), (name(right), percent(0)));
        let lines = match in_one {
            true => vec![format!(
                "{} {}, {} {}",
                up.0,
                up.1,
                right.0.to_lowercase(),
                right.1
            )],
            false => vec![
                format!("{} {}", up.0, up.1),
                format!("{} {}", right.0, right.1),
            ],
        };
        for (index, read) in lines.into_iter().enumerate() {
            let at = [x, y + radius + 17.0 + index as f32 * LINE];
            drawing.write(Written::new(read, at, Tint::Soft).standing());
        }
    }
    drawing
}
