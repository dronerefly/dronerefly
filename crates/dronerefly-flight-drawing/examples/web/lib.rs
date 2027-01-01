//! The views of a flight on the Canvas 2D of a page, and its map on the GPU. All it does is to
//! carry out the orders and to pass on the events: `index.html` beside it makes the canvases and
//! listens to them.
#![cfg(target_arch = "wasm32")]

mod canvas;
mod map;
mod panel;

use std::sync::Arc;

use dronerefly_flight_display::{Chart, ChartOptions, Curves, Units};
use dronerefly_flight_drawing::chart::{Lines, Read, Room};
use dronerefly_flight_drawing::hands::{is_on_playhead, Act, Hands, Input};
use dronerefly_flight_drawing::paint::Tint;
use dronerefly_flight_drawing::states;
use dronerefly_flight_drawing::time::Across;
use dronerefly_model::{Channel, Flight};
use dronerefly_session::{Channels, Session};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use canvas::{css, Layered};

/// A flight and its clock, which all its charts read
#[wasm_bindgen]
pub struct Viewer {
    flight: Arc<Flight>,
    curves: Curves,
    session: Session,
    range: (f64, f64),
    pointed: Option<f64>,
}

/// What is along the time in a view
enum Along {
    Lines(Lines),
    States,
}

/// A chart, or the states of the flight
#[wasm_bindgen]
pub struct View {
    /// Drawn again for another time shown, or other lines hidden
    canvas: Layered<((f64, f64), Vec<Channel>)>,
    along: Along,
    hidden: Vec<Channel>,
    hands: Hands,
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

    /// The ids of the charts it has something for
    pub fn charts(&self) -> Vec<String> {
        let charts = Chart::LINES.iter().chain(&[Chart::States]);
        let charts = charts.filter(|c| c.has_data(&self.flight));
        charts.map(|chart| chart.id().to_owned()).collect()
    }

    pub fn view(&self, chart: &str, canvas: &HtmlCanvasElement) -> Result<View, JsError> {
        let along = match Chart::LINES.into_iter().find(|c| c.id() == chart) {
            Some(chart) => {
                let options = ChartOptions::default();
                Along::Lines(Lines::new(chart, &options, &self.read()))
            }
            None if chart == Chart::States.id() => Along::States,
            None => return Err(JsError::new("no such chart")),
        };
        Ok(View {
            canvas: Layered::new(canvas)?,
            along,
            hidden: Vec::new(),
            hands: Hands::default(),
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
        let chart = match &self.along {
            Along::Lines(lines) => lines.chart,
            Along::States => Chart::States,
        };
        chart.title().to_owned()
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        self.canvas.canvas.resize([w, h]);
    }

    /// The lines: a name, a color and a value each
    pub fn legend(&self, viewer: &Viewer, dark: bool) -> Vec<String> {
        let Along::Lines(lines) = &self.along else {
            return Vec::new();
        };
        let t = viewer.pointed.unwrap_or(viewer.playhead());
        let read = viewer.read();
        let told = lines.traces.iter().flat_map(|line| {
            let ink = css(Tint::Of(line.color).into(), dark);
            [line.name.clone(), ink, lines.value(line, &read, t)]
        });
        told.collect()
    }

    /// Hides a line, or shows it again
    pub fn toggle(&mut self, index: usize) {
        let Along::Lines(lines) = &self.along else {
            return;
        };
        let channel = lines.traces[index].channel;
        match self.hidden.iter().position(|hidden| *hidden == channel) {
            Some(at) => _ = self.hidden.remove(at),
            None => self.hidden.push(channel),
        }
    }

    pub fn draw(&mut self, viewer: &Viewer, dark: bool, ratio: f64) -> Result<(), JsValue> {
        let [w, h] = self.canvas.canvas.size;
        let across = self.across(viewer);
        let (read, hidden) = (viewer.read(), &self.hidden);
        let (playhead, pointed) = (viewer.playhead(), viewer.pointed);
        let room = Room { w, h, times: true };
        let over = match &self.along {
            Along::Lines(lines) => lines.cursor(&read, hidden, room, playhead, pointed),
            Along::States => states::cursor(across, h, playhead, pointed),
        };
        let under = || match &self.along {
            Along::Lines(lines) => lines.draw(&read, hidden, room),
            Along::States => states::draw(&read.curves.lanes, across, w, h, 0.0),
        };
        let of = (viewer.range, hidden.clone());
        self.canvas.show(of, under, over, dark, ratio)
    }

    fn across(&self, viewer: &Viewer) -> Across {
        let [w, _] = self.canvas.canvas.size;
        match &self.along {
            Along::Lines(lines) => lines.across(w, viewer.range),
            Along::States => states::across(w, viewer.range),
        }
    }

    fn take(&mut self, viewer: &mut Viewer, input: Input) {
        let across = self.across(viewer);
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
        is_on_playhead(x, self.across(viewer), viewer.playhead())
    }

    pub fn leave(&mut self, viewer: &mut Viewer) {
        self.take(viewer, Input::Leave);
    }
}
