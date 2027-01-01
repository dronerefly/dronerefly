//! The small views of a flight, and what lies over its map: nothing is done in them.

use dronerefly_flight_display::sticks::{has_sticks, StickMode};
use dronerefly_flight_display::Units;
use dronerefly_flight_drawing::map::choices::Layer;
use dronerefly_flight_drawing::map::traffic;
use dronerefly_flight_drawing::over::{self, Part};
use dronerefly_flight_drawing::{attitude, proximity, sticks, thrust};
use dronerefly_model::Rotor;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use super::canvas::{css, Canvas};
use super::map::MapView;
use super::Viewer;

enum What {
    Attitude,
    Sticks,
    Proximity,
    Thrust(Vec<Rotor>),
    Over(Layer),
    /// The bars of a part of the status
    Bars(Part),
}

#[wasm_bindgen]
pub struct Panel {
    canvas: Canvas,
    what: What,
}

#[wasm_bindgen]
impl Panel {
    pub fn resize(&mut self, w: f32, h: f32) {
        self.canvas.resize([w, h]);
    }

    /// Nothing for what lies over a map: the map draws it
    pub fn draw(&mut self, viewer: &Viewer, dark: bool, ratio: f64) -> Result<(), JsValue> {
        let [w, h] = self.canvas.size;
        let (read, flight, t) = (viewer.read(), &viewer.flight, viewer.playhead());
        let drawing = match &self.what {
            What::Attitude => attitude::draw(&read, t, w, h),
            What::Sticks => sticks::draw(flight, StickMode::default(), t, w, h),
            What::Proximity => proximity::draw(flight, read.units, t, w, h),
            What::Thrust(rotors) => thrust::draw(flight, rotors, t, w, h),
            What::Bars(part) => {
                let told = part.told(read.channels, read.curves, t);
                over::bars(told.and_then(|told| told.level).unwrap_or(0.0), h)
            }
            What::Over(_) => return Ok(()),
        };
        self.canvas.show(drawing, dark, ratio)
    }
}

#[wasm_bindgen]
impl Viewer {
    /// The names of the small views it has something for
    pub fn panels(&self) -> Vec<String> {
        let flight = &self.flight;
        let all = [
            ("Attitude", attitude::has_attitude(flight)),
            ("Sticks", has_sticks(flight)),
            ("Proximity", proximity::has_obstacles(flight)),
            ("Thrust", thrust::has_thrust(flight)),
        ];
        let has = all.into_iter().filter(|(_, has)| *has);
        has.map(|(name, _)| name.to_owned()).collect()
    }

    pub fn panel(&self, name: &str, canvas: &HtmlCanvasElement) -> Result<Panel, JsError> {
        let what = match name {
            "Attitude" => What::Attitude,
            "Sticks" => What::Sticks,
            "Proximity" => What::Proximity,
            "Thrust" => What::Thrust(thrust::rotors(&self.flight)),
            _ => return Err(JsError::new("no such view")),
        };
        let canvas = Canvas::new(canvas)?;
        Ok(Panel { canvas, what })
    }

    /// The bars of a part of the status
    pub fn bars(&self, part: usize, canvas: &HtmlCanvasElement) -> Result<Panel, JsError> {
        Ok(Panel {
            canvas: Canvas::new(canvas)?,
            what: What::Bars(self.parts()[part]),
        })
    }

    fn parts(&self) -> Vec<Part> {
        let read = self.read();
        Part::of(read.channels, read.curves)
    }

    /// The parts of the status: the color of a dot, a name, a text and whether it has bars, each
    /// empty without. All are for a part that has nothing to tell.
    pub fn status(&self, dark: bool) -> Vec<String> {
        let (read, t) = (self.read(), self.playhead());
        let parts = self.parts().into_iter().flat_map(|part| {
            let Some(told) = part.told(read.channels, read.curves, t) else {
                return [const { String::new() }; 4];
            };
            [
                told.dot.map(|dot| css(dot, dark)).unwrap_or_default(),
                part.name().unwrap_or_default().to_owned(),
                told.text.unwrap_or_default(),
                told.level.map(|_| "bars".to_owned()).unwrap_or_default(),
            ]
        });
        parts.collect()
    }

    /// The charge left, and the time it gives
    pub fn charge(&self) -> Vec<String> {
        over::charge_told(self.read().channels, self.playhead()).into()
    }
}

#[wasm_bindgen]
impl MapView {
    /// What lies over the map at a time: it depends on its room, and on what the log has
    pub fn layers(&self, viewer: &Viewer) -> Vec<String> {
        let (channels, t) = (viewer.read().channels, viewer.playhead());
        let [w, h] = self.viewport.size;
        let layers = Layer::OVER.into_iter().filter(|layer| {
            layer.is_in(channels)
                && over::has_room(*layer, (w, h))
                && over::is_told(channels, *layer, t)
                && self.choices.display.shows(*layer)
        });
        layers.map(|layer| layer.name().to_owned()).collect()
    }

    /// A layer by its name, on a canvas over the map
    pub fn over(&self, name: &str, canvas: &HtmlCanvasElement) -> Result<Panel, JsError> {
        let mut layers = Layer::OVER.into_iter().chain([Layer::Traffic]);
        let layer = layers.find(|layer| layer.name() == name);
        Ok(Panel {
            canvas: Canvas::new(canvas)?,
            what: What::Over(layer.ok_or_else(|| JsError::new("no such layer"))?),
        })
    }

    pub fn draw_over(
        &self,
        panel: &mut Panel,
        viewer: &Viewer,
        dark: bool,
        ratio: f64,
    ) -> Result<(), JsValue> {
        let What::Over(layer) = panel.what else {
            return Ok(());
        };
        let [w, h] = panel.canvas.size;
        let (channels, t) = (viewer.read().channels, viewer.playhead());
        let drawing = match layer {
            Layer::Battery => over::charge(channels, t, w, h),
            Layer::Attitude => over::attitude(channels, t, w, h),
            Layer::Sticks => over::sticks(channels, StickMode::default(), t, w, h),
            Layer::Gimbal => over::gimbal(channels, t, over::on_land(self.scene.is_pale()), w, h),
            Layer::Legend => {
                let track = &self.scene.track;
                let level = track.at(t).and_then(|value| track.level(value));
                over::legend(level, w, h)
            }
            Layer::Traffic => traffic::draw(&self.around, Units::METRIC, w, h),
            _ => return Ok(()),
        };
        panel.canvas.show(drawing, dark, ratio)
    }

    /// The figures there is room for: a name, a value and a unit each
    pub fn figures(&self, viewer: &Viewer) -> Vec<String> {
        let (read, t) = (viewer.read(), viewer.playhead());
        let [w, h] = self.viewport.size;
        let figures = over::figures(read.channels, &self.choices.display, (w, h));
        let told = figures.into_iter().flat_map(|figure| {
            let (value, unit) = over::figure(read.channels, read.units, figure, t);
            [figure.name().to_owned(), value, unit.to_owned()]
        });
        told.collect()
    }

    /// What the colors of the track tell, then their ends
    pub fn legend(&self) -> Vec<String> {
        let track = &self.scene.track;
        let Some([low, high]) = over::legend_ends(track, Units::METRIC) else {
            return Vec::new();
        };
        vec![track.drawn_by.label().to_owned(), low, high]
    }
}
