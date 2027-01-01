//! The charts of a flight on the Canvas 2D of a page, and its map on the GPU. All it does is to
//! carry out the orders and to pass on the events: `index.html` beside it makes the canvases and
//! listens to them.
#![cfg(target_arch = "wasm32")]

mod map;

use std::sync::Arc;

use dronerefly_flight_display::{Chart, ChartOptions, Curves, Units};
use dronerefly_flight_drawing::chart::{across, Lines, Read, Room};
use dronerefly_flight_drawing::hands::{is_on_playhead, Act, Hands, Input};
use dronerefly_flight_drawing::paint::{Align, Color, Drawing, Op, Rgba, Stroke, Tint, TEXT};
use dronerefly_model::{Channel, Flight};
use dronerefly_session::{Channels, Session};
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

/// A flight and its clock, which all its charts read
#[wasm_bindgen]
pub struct Viewer {
    flight: Arc<Flight>,
    curves: Curves,
    session: Session,
    range: (f64, f64),
    pointed: Option<f64>,
}

#[wasm_bindgen]
pub struct View {
    context: CanvasRenderingContext2d,
    lines: Lines,
    hidden: Vec<Channel>,
    hands: Hands,
    room: Room,
}

#[wasm_bindgen]
impl Viewer {
    #[wasm_bindgen(constructor)]
    pub fn new(refly: &[u8]) -> Result<Viewer, JsError> {
        let flight = Arc::new(dronerefly_format::read(refly)?);
        let mut curves = Curves::default();
        curves.prepare(&flight, None);
        let mut session = Session::new();
        session.set_flight(flight.clone());
        Ok(Viewer {
            range: (0.0, flight.end()),
            curves,
            session,
            pointed: None,
            flight,
        })
    }

    /// The ids of the charts it has lines for
    pub fn charts(&self) -> Vec<String> {
        let charts = Chart::LINES.iter().filter(|c| c.has_data(&self.flight));
        charts.map(|chart| chart.id().to_owned()).collect()
    }

    pub fn view(&self, chart: &str, canvas: &HtmlCanvasElement) -> Result<View, JsError> {
        let chart = Chart::LINES.into_iter().find(|c| c.id() == chart);
        let chart = chart.ok_or_else(|| JsError::new("no such chart"))?;
        let context = canvas.get_context("2d").ok().flatten();
        let context = context.and_then(|context| context.dyn_into().ok());
        Ok(View {
            context: context.ok_or_else(|| JsError::new("no canvas"))?,
            lines: Lines::new(chart, &ChartOptions::default(), &self.read()),
            hidden: Vec::new(),
            hands: Hands::default(),
            room: Room {
                w: 0.0,
                h: 0.0,
                times: true,
            },
        })
    }

    fn read(&self) -> Read<'_> {
        Read {
            channels: Channels {
                flight: &self.flight,
                ground: None,
            },
            curves: &self.curves,
            range: self.range,
            units: Units::METRIC,
        }
    }

    pub fn toggle(&mut self) {
        match self.session.is_playing() {
            true => self.session.pause(),
            false => self.session.play(),
        }
    }

    pub fn tick(&mut self, seconds: f64) -> bool {
        self.session.tick(seconds);
        self.session.is_playing()
    }

    #[wasm_bindgen(getter)]
    pub fn playhead(&self) -> f64 {
        self.session.playhead()
    }

    #[wasm_bindgen(getter)]
    pub fn range(&self) -> Vec<f64> {
        vec![self.range.0, self.range.1]
    }

    fn act(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Seek(t) => {
                    self.pointed = None;
                    self.session.seek(t);
                }
                Act::Show(from, to) => self.range = (from, to),
                Act::Point(t) => self.pointed = t,
            }
        }
    }
}

#[wasm_bindgen]
impl View {
    pub fn title(&self) -> String {
        self.lines.chart.title().to_owned()
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        (self.room.w, self.room.h) = (w, h);
    }

    /// The lines: a name, a color and a value each
    pub fn legend(&self, viewer: &Viewer, dark: bool) -> Vec<String> {
        let t = viewer.pointed.unwrap_or(viewer.playhead());
        let read = viewer.read();
        let lines = self.lines.traces.iter();
        lines
            .flat_map(|line| {
                let ink = css(Tint::Of(line.color).into(), dark);
                [line.name.clone(), ink, self.lines.value(line, &read, t)]
            })
            .collect()
    }

    /// Hides a line, or shows it again
    pub fn toggle(&mut self, index: usize) {
        let channel = self.lines.traces[index].channel;
        match self.hidden.iter().position(|hidden| *hidden == channel) {
            Some(at) => _ = self.hidden.remove(at),
            None => self.hidden.push(channel),
        }
    }

    pub fn draw(&self, viewer: &Viewer, dark: bool, ratio: f64) -> Result<(), JsValue> {
        let Room { w, h, .. } = self.room;
        let c = &self.context;
        c.set_transform(ratio, 0.0, 0.0, ratio, 0.0, 0.0)?;
        c.clear_rect(0.0, 0.0, w.into(), h.into());
        let (read, hidden) = (viewer.read(), &self.hidden);
        draw(c, &self.lines.draw(&read, hidden, self.room), dark)?;
        let (playhead, pointed) = (viewer.playhead(), viewer.pointed);
        let cursor = self
            .lines
            .cursor(&read, hidden, self.room, playhead, pointed);
        draw(c, &cursor, dark)
    }

    fn take(&mut self, viewer: &mut Viewer, input: Input) {
        let across = across(self.room.w, viewer.range);
        let (t, end) = (viewer.playhead(), viewer.flight.end());
        viewer.act(self.hands.take(input, across, t, end));
    }

    pub fn press(&mut self, viewer: &mut Viewer, x: f32, at: f64) {
        self.take(viewer, Input::Press { x, at });
    }

    pub fn drag(&mut self, viewer: &mut Viewer, x: f32) {
        self.take(viewer, Input::Drag { x });
    }

    pub fn wheel(&mut self, viewer: &mut Viewer, x: f32, dx: f32, dy: f32, ctrl: bool) {
        let by = [dx, dy];
        self.take(viewer, Input::Wheel { x, by, ctrl });
    }

    pub fn fingers(&mut self, viewer: &mut Viewer, a: f32, b: f32, together: bool) {
        let at = [a, b];
        self.take(viewer, Input::Fingers { at, together });
    }

    pub fn fingers_move(&mut self, viewer: &mut Viewer, a: f32, b: f32) {
        self.take(viewer, Input::FingersMove { at: [a, b] });
    }

    /// Whether the pointer is on the playhead
    pub fn hover(&mut self, viewer: &mut Viewer, x: f32) -> bool {
        self.take(viewer, Input::Hover { x });
        is_on_playhead(x, across(self.room.w, viewer.range), viewer.playhead())
    }

    pub fn leave(&mut self, viewer: &mut Viewer) {
        self.take(viewer, Input::Leave);
    }
}

fn css(color: Color, dark: bool) -> String {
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

fn through(c: &CanvasRenderingContext2d, points: &[[f32; 2]]) {
    c.begin_path();
    for [x, y] in points {
        // The first one moves there
        c.line_to((*x).into(), (*y).into());
    }
}

fn draw(c: &CanvasRenderingContext2d, drawing: &Drawing, dark: bool) -> Result<(), JsValue> {
    c.set_font(&format!("{TEXT}px 'Geist Mono', monospace"));
    c.set_text_baseline("middle");
    c.set_line_join("round");
    for op in &drawing.0 {
        match op {
            Op::Rect { rect, fill } => {
                c.set_fill_style_str(&css(*fill, dark));
                let [x, y, w, h] = [rect.x, rect.y, rect.w, rect.h].map(f64::from);
                c.fill_rect(x, y, w, h);
            }
            Op::Line { points, stroke } => {
                through(c, points);
                stroked(c, stroke, dark)?;
            }
            Op::Shape { points, fill } => {
                through(c, points);
                c.close_path();
                c.set_fill_style_str(&css(*fill, dark));
                c.fill();
            }
            Op::Dot {
                at: [x, y],
                radius,
                fill,
                edge,
            } => {
                let [x, y, radius] = [*x, *y, *radius].map(f64::from);
                c.begin_path();
                c.arc(x, y, radius, 0.0, std::f64::consts::TAU)?;
                c.set_fill_style_str(&css(*fill, dark));
                c.fill();
                stroked(c, edge, dark)?;
            }
            Op::Text {
                text,
                at: [x, y],
                align,
                color,
            } => {
                c.set_text_align(match align {
                    Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                });
                c.set_fill_style_str(&css(*color, dark));
                c.fill_text(text, (*x).into(), (*y).into())?;
            }
            Op::Clip(rect) => {
                let [x, y, w, h] = [rect.x, rect.y, rect.w, rect.h].map(f64::from);
                c.save();
                c.begin_path();
                c.rect(x, y, w, h);
                c.clip();
            }
            Op::Unclip => c.restore(),
        }
    }
    Ok(())
}
