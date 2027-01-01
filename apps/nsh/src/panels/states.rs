//! The states of the flight as lanes along the time.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_drawing::chart::times;
use dronerefly_flight_drawing::paint::Drawing;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;
use nsh_core::{PointerType, TouchEvent, TouchPhase};

use super::canvas::draw;
use super::{Across, moves_time_or, painted, rect, segment};
use crate::look::{self, ACCENT, CANVAS_FONT, INK};
use crate::player::Player;

const LEFT: f32 = 92.0;
const RIGHT: f32 = 12.0;
const TIMES: f32 = 18.0;
/// Of a lane: under the least, its names can't be read, and the lanes scroll instead
const LEAST: f32 = 24.0;
const MOST: f32 = 38.0;

/// The height of each lane, and how far down they scroll, in a panel of this height
fn heights(count: usize, h: f32) -> (f32, f32) {
    let room = (h - TIMES).max(0.0);
    let height = (room / count.max(1) as f32).clamp(LEAST, MOST);
    (height, (height * count as f32 - room).max(0.0))
}

fn across(player: &Player, width: f32) -> Across {
    let (from, to) = player.range.get();
    Across {
        left: LEFT,
        right: (width - RIGHT).max(LEFT + 1.0),
        from,
        to,
    }
}

pub fn states(player: &Rc<Player>) -> View {
    let (base, over, of) = (player.clone(), player.clone(), player.clone());
    let (width, tall) = (signal(0.0_f32), signal(0.0_f32));
    // How far the lanes are scrolled
    let down = signal(0.0_f32);
    let count = player.curves().lanes.len();
    let area = view()
        .flex_1()
        .test_id("lanes")
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| {
            width.set(b.size.width.0);
            tall.set(b.size.height.0);
        })
        .child(painted(move |w, h| lanes(&base, w, h, down.get())))
        .child(
            painted(move |w, h| {
                let across = across(&over, w);
                let mut p = Painter::new();
                for (t, ink, width) in [
                    (over.pointed.get(), look::ink_3(), 1.0),
                    (Some(over.playhead.get()), ACCENT, 1.5),
                ] {
                    if let Some(t) = t.filter(|t| (across.from..=across.to).contains(t)) {
                        let x = across.x(t);
                        p = p.stroke_color(color(ink)).line_width(width);
                        p = segment(p, [x, 0.0], [x, h - TIMES]);
                    }
                }
                p
            })
            .pointer_events(PointerEvents::None),
        );
    let across = move || across(&of, width.get_untracked());
    let drawn = moves_time_or(area, player, across, move |event| {
        let (_, most) = heights(count, tall.get_untracked());
        let by = event.delta.points(px(20.0));
        let zooms = event.modifiers.ctrl || event.modifiers.cmd;
        if most == 0.0 || zooms || by.x.0.abs() > by.y.0.abs() {
            return false;
        }
        // From where it is drawn: the panel may be higher since
        let now = down.get_untracked().min(most);
        down.set((now + by.y.0).clamp(0.0, most));
        true
    });
    // A finger scrolls them too, there is no wheel
    let last = Cell::new(None::<f32>);
    view()
        .flex_1()
        .on_touch(move |event: &TouchEvent| {
            let at = match (event.phase, event.points.as_slice()) {
                (TouchPhase::Start | TouchPhase::Move, [point])
                    if point.pointer_type == PointerType::Touch =>
                {
                    Some(point.page.y.0)
                }
                _ => None,
            };
            let (_, most) = heights(count, tall.get_untracked());
            if let (Some(before), Some(now)) = (last.replace(at), at)
                && most > 0.0
            {
                let from = down.get_untracked().min(most);
                down.set((from + before - now).clamp(0.0, most));
            }
        })
        .child(drawn)
}

fn lanes(player: &Player, w: f32, h: f32, down: f32) -> Painter {
    let across = across(player, w);
    let lanes = &player.curves().lanes;
    let (height, most) = heights(lanes.len(), h);
    let down = down.min(most);
    let mut p = Painter::new()
        .text_baseline(CanvasTextBaseline::Middle)
        .save()
        .begin_path()
        .rect(rect(0.0, 0.0, w, h - TIMES))
        .clip();
    for (index, lane) in lanes.iter().enumerate() {
        let (top, tall) = (index as f32 * height + 2.0 - down, height - 4.0);
        if top + tall < 0.0 || top > h - TIMES {
            continue;
        }
        let middle = top + tall / 2.0;
        p = p
            .font(CANVAS_FONT)
            .text_align(CanvasTextAlign::Left)
            .fill_color(color(look::ink_2()))
            .fill_text(lane.name, 12.0, middle);
        for span in &lane.spans {
            if span.to <= across.from || span.from >= across.to {
                continue;
            }
            let left = across.x(span.from.max(across.from));
            let right = across.x(span.to.min(across.to));
            p = strip(
                p,
                [left, top, right - left, tall],
                color(look::state(span.shade, &span.label)),
                &span.label,
            );
        }
    }
    p = p.restore();
    if most > 0.0 {
        // Where the lanes are, among all of them
        let room = h - TIMES;
        let shown = room / (room + most);
        p = p.fill_color(color(look::ink_4())).fill_rect(
            w - 6.0,
            down / (room + most) * room,
            3.0,
            shown * room,
        );
    }
    let mut drawing = Drawing::default();
    times(across, h - 7.0, &mut drawing);
    draw(p, &drawing)
}

/// A state from its start to its end, named where there is room
pub fn strip(p: Painter, [x, y, w, h]: [f32; 4], ink: Hsla, label: &str) -> Painter {
    let w = (w - 1.0).max(1.0);
    let p = p
        .fill_color(ink.opacity(0.34))
        .fill_rect(x, y, w, h)
        .fill_color(ink)
        .fill_rect(x, y + h - 2.0, w, 2.0);
    if w < 24.0 {
        return p;
    }
    p.save()
        .begin_path()
        .rect(rect(x, y, w - 4.0, h))
        .clip()
        .font(CANVAS_FONT)
        .text_align(CanvasTextAlign::Left)
        .fill_color(color(INK))
        .fill_text(label, x + 6.0, y + h / 2.0 - 0.5)
        .restore()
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
