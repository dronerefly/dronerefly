//! Carries out on a Canvas 2D the orders of the drawings that every host shares.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;

use dronerefly_flight_drawing::paint::{
    Align, Color, Drawing, Face, Font, Op, Rect, Stroke, Written,
};
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, FontFace, FontFaceDescriptors};

use crate::colors::Colors;

/// Of the names, on the map too
pub const INTER: &[u8] =
    include_bytes!("../../../dronerefly-flight-views/assets/fonts/Inter-Variable.ttf");
const MONO: &[u8] =
    include_bytes!("../../../dronerefly-flight-views/assets/fonts/GeistMono-Variable.ttf");

/// The fonts under names of our own, for those of the page to stay as they are
fn css(font: Font) -> String {
    let face = match font.face {
        Face::Sans => "'DroneRefly Sans', sans-serif",
        Face::Mono => "'DroneRefly Mono', monospace",
    };
    format!("{} {}px {face}", font.weight, font.size)
}

/// Gives the page the fonts of the views: without them, they are written in those of the system
pub async fn load_fonts() -> Result<(), JsValue> {
    let document = web_sys::window().and_then(|window| window.document());
    let document = document.ok_or("no document")?;
    for (name, bytes) in [("DroneRefly Sans", INTER), ("DroneRefly Mono", MONO)] {
        let descriptors = FontFaceDescriptors::new();
        descriptors.set_weight("100 900");
        let bytes = Uint8Array::from(bytes);
        let face = FontFace::new_with_js_u8_array_and_descriptors(name, &bytes, &descriptors)?;
        JsFuture::from(face.load()?).await?;
        document.fonts().add(&face)?;
    }
    Ok(())
}

/// How wide a text is in a font: each asked once of the browser
pub fn measure(c: &CanvasRenderingContext2d, font: Font, text: &str) -> f32 {
    thread_local! {
        static WIDTHS: RefCell<HashMap<(String, u16, u32), f32>> = RefCell::default();
    }
    if font.face == Face::Mono {
        return font.width(text);
    }
    WIDTHS.with_borrow_mut(|widths| {
        // The texts that change are numbers, but some are of the flight
        if widths.len() > 1000 {
            widths.clear();
        }
        let key = (text.to_owned(), font.weight, font.size.to_bits());
        *widths.entry(key).or_insert_with(|| {
            c.set_font(&css(font));
            c.measure_text(text).map_or(0.0, |m| m.width() as f32)
        })
    })
}

/// The colors a drawing is shown with
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub colors: Colors,
    pub dark: bool,
}

impl Look {
    fn css(&self, color: Color) -> String {
        self.colors.css(color, self.dark)
    }
}

fn stroked(c: &CanvasRenderingContext2d, stroke: &Stroke, look: Look) -> Result<(), JsValue> {
    c.set_stroke_style_str(&look.css(stroke.color));
    c.set_line_width(stroke.width.into());
    c.set_line_cap(if stroke.is_round { "round" } else { "butt" });
    let dashes = js_sys::Array::new();
    if let Some(dash) = stroke.dash {
        dashes.push(&dash.into());
    }
    c.set_line_dash(&dashes)?;
    c.stroke();
    Ok(())
}

fn filled(c: &CanvasRenderingContext2d, color: Color, look: Look) {
    c.set_fill_style_str(&look.css(color));
    c.fill();
}

fn through(c: &CanvasRenderingContext2d, points: &[[f32; 2]]) {
    c.begin_path();
    for [x, y] in points {
        // The first one moves there
        c.line_to((*x).into(), (*y).into());
    }
}

fn round(c: &CanvasRenderingContext2d, rect: &Rect, radius: f32) -> Result<(), JsValue> {
    let [x, y, w, h] = [rect.x, rect.y, rect.w, rect.h].map(f64::from);
    c.begin_path();
    c.round_rect_with_f64(x, y, w, h, radius.into())
}

fn arc(
    c: &CanvasRenderingContext2d,
    at: [f32; 2],
    radius: f32,
    [from, to]: [f64; 2],
) -> Result<(), JsValue> {
    c.begin_path();
    c.arc(at[0].into(), at[1].into(), radius.into(), from, to)
}

fn write(c: &CanvasRenderingContext2d, written: &Written, look: Look) -> Result<(), JsValue> {
    c.set_font(&css(written.font));
    c.set_text_baseline(if written.stands {
        "alphabetic"
    } else {
        "middle"
    });
    c.set_text_align(match written.align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    });
    let (text, [x, y]) = (&written.text, written.at.map(f64::from));
    if let Some(halo) = written.halo {
        c.set_stroke_style_str(&look.css(halo));
        c.set_line_width(3.0);
        c.stroke_text(text, x, y)?;
    }
    c.set_fill_style_str(&look.css(written.color));
    c.fill_text(text, x, y)
}

pub fn draw(c: &CanvasRenderingContext2d, drawing: &Drawing, look: Look) -> Result<(), JsValue> {
    c.set_line_join("round");
    for op in &drawing.0 {
        match op {
            Op::Rect { rect, radius, fill } => {
                round(c, rect, *radius)?;
                filled(c, *fill, look);
            }
            Op::Edge {
                rect,
                radius,
                stroke,
            } => {
                round(c, rect, *radius)?;
                stroked(c, stroke, look)?;
            }
            Op::Line { points, stroke } => {
                through(c, points);
                stroked(c, stroke, look)?;
            }
            Op::Loop { points, stroke } => {
                through(c, points);
                c.close_path();
                stroked(c, stroke, look)?;
            }
            Op::Shape { points, fill } => {
                through(c, points);
                filled(c, *fill, look);
            }
            Op::Dot {
                at,
                radius,
                fill,
                edge,
            } => {
                arc(c, *at, *radius, [0.0, TAU])?;
                filled(c, *fill, look);
                if let Some(edge) = edge {
                    stroked(c, edge, look)?;
                }
            }
            Op::Arc {
                at,
                radius,
                angles,
                stroke,
            } => {
                arc(c, *at, *radius, angles.map(f64::from))?;
                stroked(c, stroke, look)?;
            }
            Op::Text(written) => write(c, written, look)?,
            Op::Clip { rect, radius } => {
                c.save();
                round(c, rect, *radius)?;
                c.clip();
            }
            Op::ClipDisc { at, radius } => {
                c.save();
                arc(c, *at, *radius, [0.0, TAU])?;
                c.clip();
            }
            Op::Place { at, turn, scale } => {
                c.save();
                c.translate(at[0].into(), at[1].into())?;
                c.rotate((*turn).into())?;
                c.scale((*scale).into(), (*scale).into())?;
            }
            Op::Back => c.restore(),
        }
    }
    Ok(())
}
