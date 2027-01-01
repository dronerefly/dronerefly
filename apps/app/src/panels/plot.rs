//! What the drawings that are not along the time share: their axes, their names, what is under
//! the pointer.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_drawing::chart::round;
use dronerefly_flight_drawing::time::Held;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::{pinched, rect, segment, wheeled};
use crate::fingers::{Fingers, Two, two_fingers};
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

    /// The lines of the values on both sides, and what they are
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
            p = segment(p, [x, self.top], [x, self.bottom]);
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

/// The least shown of a drawing, as a share of the whole
const LEAST: f64 = 0.02;

/// A part of what goes from 0 to an end, within it: none for all of it
fn part(from: f64, to: f64, end: f64) -> Option<(f64, f64)> {
    let span = (to - from).max(end * LEAST);
    let from = from.clamp(0.0, (end - span).max(0.0));
    (span < end).then_some((from, from + span))
}

/// The same part of what ends elsewhere, all of it if it has none of the part
fn cut(part: Option<(f64, f64)>, end: f64) -> (f64, f64) {
    match part {
        Some((from, to)) if from < end => (from, to.min(end)),
        _ => (0.0, end),
    }
}

/// The part shown of what goes from 0 to an end across a drawing, all of it at first
#[derive(Clone, Copy)]
pub struct Zoomed(Signal<Option<(f64, f64)>>);

impl Zoomed {
    pub fn new() -> Zoomed {
        Zoomed(signal(None))
    }

    pub fn within(&self, end: f64) -> (f64, f64) {
        cut(self.0.get(), end)
    }

    fn show(&self, from: f64, to: f64, end: f64) {
        self.0.set(part(from, to, end));
    }

    /// Shows more or less of it, `at` staying where it is
    fn zoom(&self, factor: f64, at: f64, end: f64) {
        let (from, to) = untracked(|| self.within(end));
        // At the least already: it would only move
        if factor < 1.0 && to - from <= end * LEAST * 1.001 {
            return;
        }
        self.show(at - (at - from) * factor, at + (to - at) * factor, end);
    }

    /// The wheel or a pinch shows less or more of it, a drag moves it if it `is_dragged`, a double
    /// click shows it all. `at` tells what is at a place across, and how much of it a point is.
    pub fn moves(
        self,
        view: View,
        end: f64,
        is_dragged: bool,
        at: impl Fn(f32) -> (f64, f64) + Clone + 'static,
    ) -> View {
        /// Milliseconds between the two presses of a double click, at most
        const DOUBLE: f64 = 300.0;
        let (at_wheel, at_pinch, at_drag) = (at.clone(), at.clone(), at.clone());
        let fingers = Fingers::default();
        let alone = fingers.clone();
        let view = two_fingers(view, &fingers, move |two, _| {
            let shown = untracked(|| self.within(end));
            // Where what is shown starts and ends, from what is at a place
            let (first, point) = at(0.0);
            let side = |value: f64| ((value - first) / point) as f32;
            let across = |two: Two| two.map(|[x, _]| x);
            let held = Held::new(across(two), [side(shown.0), side(shown.1)], shown);
            Box::new(move |now| {
                let (from, to) = held.shows(across(now));
                self.show(from, to, end);
            })
        });
        let view = view
            .on_wheel(move |event: &WheelEvent| {
                let by = event.delta.points(px(20.0));
                let (at, point) = at_wheel(event.position.x.0);
                if by.x.0.abs() > by.y.0.abs() {
                    let (from, to) = untracked(|| self.within(end));
                    let by = f64::from(by.x.0) * point;
                    self.show(from + by, to + by, end);
                } else {
                    self.zoom(wheeled(event), at, end);
                }
            })
            .on_pinch(move |event: &PinchEvent| {
                let (at, _) = at_pinch(event.position.x.0);
                self.zoom(pinched(event), at, end);
            });
        if !is_dragged {
            return view;
        }
        let pressed = Cell::new(f64::NEG_INFINITY);
        let grabbed = Rc::new(Cell::new(0.0_f32));
        let last = grabbed.clone();
        view.claim_touches(TouchClaim::on_start())
            .on_responder_grant(move |event: &ResponderEvent| {
                if fingers.are_two() {
                    return;
                }
                let last = pressed.replace(event.timestamp);
                if event.timestamp - last < DOUBLE {
                    self.0.set(None);
                }
                grabbed.set(event.location.x.0);
            })
            .on_responder_move(move |event: &ResponderEvent| {
                let x = event.location.x.0;
                let by = f64::from(last.replace(x) - x) * at_drag(x).1;
                if alone.are_two() {
                    return;
                }
                let (from, to) = untracked(|| self.within(end));
                self.show(from + by, to + by, end);
            })
    }
}

/// The line over a drawing, of its names and its figures: on more lines without room
pub fn figures() -> View {
    view()
        .flex_row()
        .flex_wrap()
        .flex_none()
        .items_center()
        .min_h(px(22.0))
        .px(px(9.0))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_shown_stays_within_the_whole() {
        assert_eq!(part(100.0, 600.0, 1000.0), Some((100.0, 600.0)));
        assert_eq!(part(-50.0, 450.0, 1000.0), Some((0.0, 500.0)));
        assert_eq!(part(900.0, 1100.0, 1000.0), Some((800.0, 1000.0)));
        assert_eq!(part(500.0, 501.0, 1000.0), Some((500.0, 520.0)));
        assert_eq!(part(-10.0, 1200.0, 1000.0), None);
        // Of another channel, logged less often
        assert_eq!(cut(Some((400.0, 800.0)), 500.0), (400.0, 500.0));
        assert_eq!(cut(Some((400.0, 800.0)), 300.0), (0.0, 300.0));
    }
}
