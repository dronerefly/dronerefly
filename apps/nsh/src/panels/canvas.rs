//! Carries out on a canvas of NSH the orders of the drawings that every host shares.

use std::f32::consts::TAU;

use dronerefly_flight_drawing::paint::{
    Align, Color, Drawing, Op, Rect, Rgba, Stroke, Tint, Written,
};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::prelude::*;

use super::{painted, rect};

pub fn adaptive(tint: Tint) -> AdaptiveColor {
    let [light, dark] = tint.both().map(|Rgba([r, g, b], opacity)| {
        let color = u32::from_be_bytes([0, r, g, b]);
        rgb(color).to_hsla().opacity(opacity)
    });
    AdaptiveColor::new(light, dark)
}

pub fn tinted(of: Color) -> AdaptiveColor {
    adaptive(of.tint).opacity(of.opacity)
}

/// In the theme shown, followed
fn ink(of: Color) -> Hsla {
    color(tinted(of))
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

fn round(p: Painter, rect: Rect, radius: f32) -> Painter {
    match radius {
        0.0 => p.begin_path().rect(room(rect)),
        _ => p.begin_path().round_rect(room(rect), px(radius)),
    }
}

fn disc(p: Painter, [x, y]: [f32; 2], radius: f32) -> Painter {
    p.begin_path().arc(x, y, radius, 0.0, TAU)
}

fn write(p: Painter, written: &Written) -> Painter {
    let align = match written.align {
        Align::Left => CanvasTextAlign::Left,
        Align::Center => CanvasTextAlign::Center,
        Align::Right => CanvasTextAlign::Right,
    };
    let line = match written.stands {
        true => CanvasTextBaseline::Alphabetic,
        false => CanvasTextBaseline::Middle,
    };
    let (text, [x, y]) = (&written.text, written.at);
    let p = p
        .font(&written.font.css())
        .text_align(align)
        .text_baseline(line);
    let p = match written.halo {
        Some(halo) => p
            .stroke_color(ink(halo))
            .line_width(3.0)
            .stroke_text(text, x, y),
        None => p,
    };
    p.fill_color(ink(written.color)).fill_text(text, x, y)
}

/// A view painted with a drawing, for its width and its height
pub fn drawn(drawing: impl Fn(f32, f32) -> Drawing + 'static) -> View {
    painted(move |w, h| draw(Painter::new(), &drawing(w, h)))
}

pub fn draw(p: Painter, drawing: &Drawing) -> Painter {
    let p = p.line_join(LineJoin::Round);
    drawing.0.iter().fold(p, |p, op| match op {
        Op::Rect { rect, radius, fill } => {
            let p = p.fill_color(ink(*fill));
            match radius {
                0.0 => p.fill_rect(rect.x, rect.y, rect.w, rect.h),
                _ => round(p, *rect, *radius).fill(),
            }
        }
        Op::Edge {
            rect,
            radius,
            stroke,
        } => stroked(round(p, *rect, *radius), stroke),
        Op::Line { points, stroke } => stroked(through(p, points), stroke),
        Op::Loop { points, stroke } => stroked(through(p, points).close_path(), stroke),
        Op::Shape { points, fill } => through(p, points)
            .close_path()
            .fill_color(ink(*fill))
            .fill(),
        Op::Dot {
            at,
            radius,
            fill,
            edge,
        } => {
            let p = disc(p, *at, *radius).fill_color(ink(*fill)).fill();
            match edge {
                Some(edge) => stroked(p, edge),
                None => p,
            }
        }
        Op::Arc {
            at: [x, y],
            radius,
            angles: [from, to],
            stroke,
        } => stroked(p.begin_path().arc(*x, *y, *radius, *from, *to), stroke),
        Op::Text(written) => write(p, written),
        Op::Clip { rect, radius } => round(p.save(), *rect, *radius).clip(),
        Op::ClipDisc { at, radius } => disc(p.save(), *at, *radius).clip(),
        Op::Place {
            at: [x, y],
            turn,
            scale,
        } => p
            .save()
            .translate(*x, *y)
            .rotate(Radians(*turn))
            .scale(*scale, *scale),
        Op::Back => p.restore(),
    })
}
