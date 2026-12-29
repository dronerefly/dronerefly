//! What the drawings that are not along the time share: their axes, their names, what is under
//! the pointer.

use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::chart::round;
use super::{rect, segment};
use crate::look::{self, CANVAS_FONT, CANVAS_MONO, Clicked, INK, PANEL, line};

pub const LEFT: f32 = 46.0;
pub const RIGHT: f32 = 10.0;
pub const FOOT: f32 = 18.0;
const TOP: f32 = 4.0;

/// The room of a drawing, and its scales
#[derive(Clone, Copy)]
pub struct Plot {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    across: (f64, f64),
    up: (f64, f64),
}

impl Plot {
    pub fn new(w: f32, h: f32, across: (f64, f64), up: (f64, f64)) -> Plot {
        Plot {
            left: LEFT,
            right: (w - RIGHT).max(LEFT + 1.0),
            top: TOP,
            bottom: (h - FOOT).max(TOP + 1.0),
            across,
            up,
        }
    }

    pub fn x(&self, v: f64) -> f32 {
        let (from, to) = self.across;
        self.left + (self.right - self.left) * ((v - from) / (to - from).max(1e-12)) as f32
    }

    pub fn y(&self, v: f64) -> f32 {
        let (from, to) = self.up;
        self.bottom - (self.bottom - self.top) * ((v - from) / (to - from).max(1e-12)) as f32
    }

    /// The value across at a point
    pub fn t(&self, x: f32) -> f64 {
        let (from, to) = self.across;
        from + (to - from) * f64::from((x - self.left) / (self.right - self.left))
    }

    pub fn has(&self, x: f32) -> bool {
        (self.left..=self.right).contains(&x)
    }

    /// The lines of the values up, and the values on both sides
    pub fn grid(&self, across: impl Fn(f64) -> String, up: impl Fn(f64) -> String) -> Painter {
        let mut p = Painter::new()
            .font(CANVAS_MONO)
            .text_baseline(CanvasTextBaseline::Middle)
            .text_align(CanvasTextAlign::Right)
            .stroke_color(color(line()))
            .fill_color(color(look::ink_3()))
            .line_width(1.0);
        let most = f64::from((self.bottom - self.top) / 34.0);
        for v in round(self.up.0, self.up.1, most) {
            let y = self.y(v);
            p = segment(p, [self.left, y], [self.right, y]);
            if y > self.top + 3.0 {
                p = p.fill_text(&up(v), self.left - 6.0, y);
            }
        }
        p = p.text_align(CanvasTextAlign::Center);
        let most = f64::from((self.right - self.left) / 84.0);
        for v in round(self.across.0, self.across.1, most) {
            let x = self.x(v);
            if x > self.left + 14.0 && x < self.right - 20.0 {
                p = p.fill_text(&across(v), x, self.bottom + FOOT - 7.0);
            }
        }
        p
    }

    /// Until `restore`, nothing goes past the room
    pub fn clip(&self, p: Painter) -> Painter {
        let (w, h) = (self.right - self.left, self.bottom - self.top);
        p.save()
            .begin_path()
            .rect(rect(self.left, self.top, w, h))
            .clip()
    }

    pub fn path(&self, p: Painter, points: impl Iterator<Item = [f64; 2]>) -> Painter {
        let mut p = p.begin_path();
        for (index, [t, v]) in points.enumerate() {
            let (x, y) = (self.x(t), self.y(v));
            p = match index {
                0 => p.move_to(x, y),
                _ => p.line_to(x, y),
            };
        }
        p
    }

    /// The line under the pointer, a dot on each curve, and what they are beside it
    pub fn pointed(
        &self,
        mut p: Painter,
        x: f32,
        title: &str,
        rows: Vec<(AdaptiveColor, String, [f32; 2])>,
    ) -> Painter {
        p = p.stroke_color(color(look::ink_3())).line_width(1.0);
        p = segment(p, [x, self.top], [x, self.bottom]);
        for (ink, _, [x, y]) in &rows {
            p = p
                .fill_color(color(*ink))
                .begin_path()
                .arc(*x, *y, 3.5, 0.0, std::f32::consts::TAU)
                .fill();
        }
        // About, in the font of the numbers
        let longest = rows.iter().map(|row| row.1.chars().count() + 2);
        let longest = longest.chain([title.chars().count()]).max().unwrap_or(0);
        let (w, h) = (longest as f32 * 6.7 + 18.0, rows.len() as f32 * 16.0 + 24.0);
        let left = match x + 10.0 + w > self.right {
            true => x - 10.0 - w,
            false => x + 10.0,
        };
        let top = self.top + 4.0;
        p = p
            .begin_path()
            .round_rect(rect(left, top, w, h), px(5.0))
            .fill_color(color(PANEL))
            .fill()
            .stroke_color(color(line()))
            .stroke()
            .font(CANVAS_MONO)
            .text_align(CanvasTextAlign::Left)
            .text_baseline(CanvasTextBaseline::Middle)
            .fill_color(color(look::ink_2()))
            .fill_text(title, left + 9.0, top + 12.0);
        for (index, (ink, read, _)) in rows.iter().enumerate() {
            let y = top + 28.0 + index as f32 * 16.0;
            p = p
                .fill_color(color(*ink))
                .fill_rect(left + 9.0, y - 1.0, 8.0, 2.0)
                .fill_color(color(INK))
                .fill_text(read, left + 22.0, y);
        }
        p
    }
}

/// Keeps where the pointer is over a drawing
pub fn points(drawn: View, pointed: Signal<Option<f32>>) -> View {
    view()
        .flex_1()
        .overflow_hidden()
        .on_mouse_move(move |event: &MouseEvent| pointed.set(Some(event.position.x.0)))
        .on_mouse_leave(move |_: &MouseEvent| pointed.set(None))
        .child(drawn)
}

/// Why there is nothing to see
pub fn message(w: f32, h: f32, why: &str) -> Painter {
    Painter::new()
        .font(CANVAS_FONT)
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_color(color(look::ink_2()))
        .fill_text(why, w / 2.0, h / 2.0)
}

/// The name of a line and its value, which show and hide it
pub fn legend(
    name: impl Into<SharedString>,
    ink: AdaptiveColor,
    value: impl Fn() -> SharedString + 'static,
    off: impl Fn() -> bool + 'static,
    press: impl Fn() + 'static,
) -> View {
    let name = name.into();
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(5.0))
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .style_when(off, |s| s.opacity(0.45))
        .label(name.clone())
        .on_click(press)
        .child(view().w(px(9.0)).h(px(2.0)).rounded(px(1.0)).bg(ink))
        .child(look::small(name))
        .child(look::mono(value))
}
