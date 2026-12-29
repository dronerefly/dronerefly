//! The states of the flight as lanes along the time.

use std::rc::Rc;

use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::chart::write_times;
use super::{Across, moves_time, painted, rect, segment};
use crate::look::{self, ACCENT, CANVAS_FONT, INK};
use crate::player::Player;

const LEFT: f32 = 92.0;
const RIGHT: f32 = 12.0;
const TIMES: f32 = 18.0;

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
    let width = signal(0.0_f32);
    let area = view()
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(painted(move |w, h| lanes(&base, w, h)))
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
    moves_time(area, player, move || across(&of, width.get_untracked()))
}

fn lanes(player: &Player, w: f32, h: f32) -> Painter {
    let across = across(player, w);
    let lanes = &player.curves().lanes;
    let height = ((h - TIMES) / lanes.len().max(1) as f32).clamp(16.0, 38.0);
    let mut p = Painter::new()
        .text_baseline(CanvasTextBaseline::Middle)
        .save()
        .begin_path()
        .rect(rect(0.0, 0.0, w, h - TIMES))
        .clip();
    for (index, lane) in lanes.iter().enumerate() {
        let (top, tall) = (index as f32 * height + 2.0, height - 4.0);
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
    write_times(p.restore(), across, h - 7.0)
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
