//! Carries out on a canvas of NSH the orders of the drawings that every host shares.

use dronerefly_flight_drawing::paint::{Align, Color, Drawing, Op, Rect, Rgba, Stroke, Tint};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use super::rect;
use crate::look::CANVAS_MONO;

pub fn adaptive(tint: Tint) -> AdaptiveColor {
    let [light, dark] = tint.both().map(|Rgba([r, g, b], opacity)| {
        let color = u32::from_be_bytes([0, r, g, b]);
        rgb(color).to_hsla().opacity(opacity)
    });
    AdaptiveColor::new(light, dark)
}

/// In the theme shown, followed
fn ink(of: Color) -> Hsla {
    color(adaptive(of.tint)).opacity(of.opacity)
}

fn stroked(p: Painter, stroke: &Stroke) -> Painter {
    let cap = match stroke.is_round {
        true => LineCap::Round,
        false => LineCap::Butt,
    };
    let p = p
        .stroke_color(ink(stroke.color))
        .line_width(stroke.width)
        .line_cap(cap);
    match stroke.dash {
        Some(dash) => p.line_dash(&[px(dash), px(dash)]).stroke().line_dash(&[]),
        None => p.stroke(),
    }
}

fn through(p: Painter, points: &[[f32; 2]]) -> Painter {
    let mut p = p.begin_path();
    for (index, [x, y]) in points.iter().enumerate() {
        p = match index {
            0 => p.move_to(*x, *y),
            _ => p.line_to(*x, *y),
        };
    }
    p
}

fn room(of: Rect) -> Bounds<Points> {
    rect(of.x, of.y, of.w, of.h)
}

pub fn draw(p: Painter, drawing: &Drawing) -> Painter {
    let p = p
        .font(CANVAS_MONO)
        .text_baseline(CanvasTextBaseline::Middle)
        .line_join(LineJoin::Round);
    drawing.0.iter().fold(p, |p, op| match op {
        Op::Rect { rect, fill } => p
            .fill_color(ink(*fill))
            .fill_rect(rect.x, rect.y, rect.w, rect.h),
        Op::Line { points, stroke } => stroked(through(p, points), stroke),
        Op::Shape { points, fill } => through(p, points)
            .close_path()
            .fill_color(ink(*fill))
            .fill(),
        Op::Dot {
            at: [x, y],
            radius,
            fill,
            edge,
        } => {
            let p = p
                .begin_path()
                .arc(*x, *y, *radius, 0.0, std::f32::consts::TAU)
                .fill_color(ink(*fill))
                .fill();
            stroked(p, edge)
        }
        Op::Text {
            text,
            at: [x, y],
            align,
            color,
        } => {
            let align = match align {
                Align::Left => CanvasTextAlign::Left,
                Align::Center => CanvasTextAlign::Center,
                Align::Right => CanvasTextAlign::Right,
            };
            p.text_align(align)
                .fill_color(ink(*color))
                .fill_text(text, *x, *y)
        }
        Op::Clip(rect) => p.save().begin_path().rect(room(*rect)).clip(),
        Op::Unclip => p.restore(),
    })
}
