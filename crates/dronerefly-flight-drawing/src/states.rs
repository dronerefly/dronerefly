//! The states of the flight as lanes along the time.

use dronerefly_flight_display::states::Lane;

use crate::chart::times;
use crate::paint::{state, Align, Color, Drawing, Rect, Stroke, Tint, Written};
use crate::time::Across;

/// As wide as the longest name of a lane
const LEFT: f32 = 122.0;
const RIGHT: f32 = 12.0;
const TIMES: f32 = 18.0;
/// Of a lane: under the least, its names can't be read, and the lanes scroll instead
const LEAST: f32 = 24.0;
const MOST: f32 = 38.0;

/// The height of each lane, and how far down they scroll, in a view of this height
pub fn heights(count: usize, h: f32) -> (f32, f32) {
    let room = (h - TIMES).max(0.0);
    let height = (room / count.max(1) as f32).clamp(LEAST, MOST);
    (height, (height * count as f32 - room).max(0.0))
}

/// The times across the lanes of a view `w` wide
pub fn across(w: f32, (from, to): (f64, f64)) -> Across {
    Across {
        left: LEFT,
        right: (w - RIGHT).max(LEFT + 1.0),
        from,
        to,
    }
}

/// The playhead, and the time under the pointer, over the lanes
pub fn cursor(across: Across, h: f32, playhead: f64, pointed: Option<f64>) -> Drawing {
    let mut drawing = Drawing::default();
    let lines = [
        (pointed, Stroke::new(Tint::Faint, 1.0)),
        (Some(playhead), Stroke::new(Tint::Accent, 1.5)),
    ];
    for (t, stroke) in lines {
        if let Some(t) = t.filter(|t| (across.from..=across.to).contains(t)) {
            let x = across.x(t);
            drawing.segment([x, 0.0], [x, h - TIMES], stroke);
        }
    }
    drawing
}

/// The lanes, scrolled `down`
pub fn draw(lanes: &[Lane], across: Across, w: f32, h: f32, down: f32) -> Drawing {
    let (height, most) = heights(lanes.len(), h);
    let down = down.min(most);
    let mut drawing = Drawing::default();
    drawing.clipped(Rect::new(0.0, 0.0, w, h - TIMES), |drawing| {
        for (index, lane) in lanes.iter().enumerate() {
            let (top, tall) = (index as f32 * height + 2.0 - down, height - 4.0);
            if top + tall < 0.0 || top > h - TIMES {
                continue;
            }
            let name = Written::new(lane.name, [12.0, top + tall / 2.0], Tint::Soft);
            drawing.write(name.align(Align::Left));
            for span in &lane.spans {
                if span.to <= across.from || span.from >= across.to {
                    continue;
                }
                let left = across.x(span.from.max(across.from));
                let right = across.x(span.to.min(across.to));
                let room = Rect::new(left, top, right - left, tall);
                strip(drawing, room, state(span.shade, &span.label), &span.label);
            }
        }
    });
    if most > 0.0 {
        // Where the lanes are, among all of them
        let room = h - TIMES;
        let shown = room / (room + most);
        let top = down / (room + most) * room;
        drawing.rect(Rect::new(w - 6.0, top, 3.0, shown * room), Tint::Off);
    }
    times(across, h - 7.0, &mut drawing);
    drawing
}

/// A state from its start to its end, named where there is room
pub fn strip(drawing: &mut Drawing, room: Rect, ink: Tint, label: &str) {
    let Rect { x, y, w, h } = room;
    let w = (w - 1.0).max(1.0);
    drawing.rect(Rect::new(x, y, w, h), ink.opacity(0.34));
    drawing.rect(Rect::new(x, y + h - 2.0, w, 2.0), Color::from(ink));
    if w < 24.0 {
        return;
    }
    drawing.clipped(Rect::new(x, y, w - 4.0, h), |drawing| {
        let name = Written::new(label, [x + 6.0, y + h / 2.0 - 0.5], Tint::Ink);
        drawing.write(name.align(Align::Left));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lanes_scroll_rather_than_get_too_thin() {
        assert_eq!(heights(4, 418.0), (MOST, 0.0));
        assert_eq!(heights(10, 318.0), (30.0, 0.0));
        assert_eq!(heights(10, 118.0), (LEAST, 140.0));
        assert_eq!(heights(0, 118.0), (MOST, 0.0));
    }
}
