//! Carries out on a Canvas 2D the orders of the drawings that every host shares.

use std::f64::consts::TAU;

use dronerefly_flight_drawing::paint::{Align, Color, Drawing, Op, Rect, Rgba, Stroke, Written};
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

/// A canvas and its size on the page
pub struct Canvas {
    context: CanvasRenderingContext2d,
    pub size: [f32; 2],
    /// What it has
    shown: Option<(Drawing, Look)>,
}

/// What a drawing is shown with: its size, how many pixels to a point, and whether it is dark
type Look = ([f32; 2], f64, bool);

impl Canvas {
    pub fn new(canvas: &HtmlCanvasElement) -> Result<Canvas, JsError> {
        let context = canvas.get_context("2d").ok().flatten();
        let context = context.and_then(|context| context.dyn_into().ok());
        Ok(Canvas {
            context: context.ok_or_else(|| JsError::new("no canvas"))?,
            size: [0.0; 2],
            shown: None,
        })
    }

    /// Once the page gave it a size, even the same one: it is empty again
    pub fn resize(&mut self, size: [f32; 2]) {
        self.size = size;
        self.shown = None;
    }

    /// Draws it in place of what it has, `ratio` pixels to a point
    pub fn show(&mut self, drawing: Drawing, dark: bool, ratio: f64) -> Result<(), JsValue> {
        let shown = Some((drawing, (self.size, ratio, dark)));
        if self.shown != shown {
            self.clear(ratio)?;
            self.shown = shown;
            if let Some((drawing, _)) = &self.shown {
                draw(&self.context, drawing, dark)?;
            }
        }
        Ok(())
    }

    fn clear(&self, ratio: f64) -> Result<(), JsValue> {
        let c = &self.context;
        let [w, h] = self.size.map(f64::from);
        c.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0)?;
        c.clear_rect(0.0, 0.0, w, h);
        Ok(())
    }
}

/// A canvas where little moves over a drawing that stays: the drawing is kept as an image, rather
/// than its long lines drawn again at each frame
pub struct Layered<K> {
    pub canvas: Canvas,
    /// Out of the page, and what it was drawn for
    under: Canvas,
    of: Option<(K, Look)>,
}

impl<K: PartialEq> Layered<K> {
    pub fn new(canvas: &HtmlCanvasElement) -> Result<Layered<K>, JsError> {
        let under = canvas.clone_node().ok();
        let under = under.and_then(|node| node.dyn_into().ok());
        let under: HtmlCanvasElement = under.ok_or_else(|| JsError::new("no canvas"))?;
        Ok(Layered {
            canvas: Canvas::new(canvas)?,
            under: Canvas::new(&under)?,
            of: None,
        })
    }

    /// Draws `over` above what `under` gives, which is asked again only for another `of`
    pub fn show(
        &mut self,
        of: K,
        under: impl FnOnce() -> Drawing,
        over: Drawing,
        dark: bool,
        ratio: f64,
    ) -> Result<(), JsValue> {
        let look = (self.canvas.size, ratio, dark);
        let of = Some((of, look));
        let page = self.canvas.context.canvas();
        let image = self.under.context.canvas();
        let (Some(page), Some(image)) = (page, image) else {
            return Ok(());
        };
        if page.width() == 0 || page.height() == 0 {
            return Ok(());
        }
        let is_same = self.of == of;
        if !is_same {
            image.set_width(page.width());
            image.set_height(page.height());
            self.under.resize(self.canvas.size);
            self.under.show(under(), dark, ratio)?;
            self.of = of;
        }
        let over = Some((over, look));
        if is_same && self.canvas.shown == over {
            return Ok(());
        }
        self.canvas.clear(ratio)?;
        let c = &self.canvas.context;
        c.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)?;
        c.draw_image_with_html_canvas_element(&image, 0.0, 0.0)?;
        c.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0)?;
        self.canvas.shown = over;
        match &self.canvas.shown {
            Some((over, _)) => draw(c, over, dark),
            None => Ok(()),
        }
    }
}

pub fn css(color: Color, dark: bool) -> String {
    let Rgba([r, g, b], opacity) = color.rgba(dark);
    format!("rgba({r},{g},{b},{opacity})")
}

fn stroked(c: &CanvasRenderingContext2d, stroke: &Stroke, dark: bool) -> Result<(), JsValue> {
    c.set_stroke_style_str(&css(stroke.color, dark));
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

fn filled(c: &CanvasRenderingContext2d, color: Color, dark: bool) {
    c.set_fill_style_str(&css(color, dark));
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

fn write(c: &CanvasRenderingContext2d, written: &Written, dark: bool) -> Result<(), JsValue> {
    c.set_font(&written.font.css());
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
        c.set_stroke_style_str(&css(halo, dark));
        c.set_line_width(3.0);
        c.stroke_text(text, x, y)?;
    }
    c.set_fill_style_str(&css(written.color, dark));
    c.fill_text(text, x, y)
}

fn draw(c: &CanvasRenderingContext2d, drawing: &Drawing, dark: bool) -> Result<(), JsValue> {
    c.set_line_join("round");
    for op in &drawing.0 {
        match op {
            Op::Rect { rect, radius, fill } => {
                round(c, rect, *radius)?;
                filled(c, *fill, dark);
            }
            Op::Edge {
                rect,
                radius,
                stroke,
            } => {
                round(c, rect, *radius)?;
                stroked(c, stroke, dark)?;
            }
            Op::Line { points, stroke } => {
                through(c, points);
                stroked(c, stroke, dark)?;
            }
            Op::Loop { points, stroke } => {
                through(c, points);
                c.close_path();
                stroked(c, stroke, dark)?;
            }
            Op::Shape { points, fill } => {
                through(c, points);
                filled(c, *fill, dark);
            }
            Op::Dot {
                at,
                radius,
                fill,
                edge,
            } => {
                arc(c, *at, *radius, [0.0, TAU])?;
                filled(c, *fill, dark);
                if let Some(edge) = edge {
                    stroked(c, edge, dark)?;
                }
            }
            Op::Arc {
                at,
                radius,
                angles,
                stroke,
            } => {
                arc(c, *at, *radius, angles.map(f64::from))?;
                stroked(c, stroke, dark)?;
            }
            Op::Text(written) => write(c, written, dark)?,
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
