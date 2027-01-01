//! All that lies over the map, laid out on one canvas, for a host that has nothing else: the status
//! of the aircraft, its figures and the buttons that move the view. What it shows is its host's to
//! choose, with menus of its own.

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::sticks::StickMode;
use dronerefly_model::BatteryChannel;

use super::choices::{battery, has, Display, Layer};
use super::scene::Scene;
use super::traffic::{self, Spotted};
use crate::attitude::{DIAL, TILT};
use crate::chart::Read;
use crate::legend::Measure;
use crate::over::{self, has_room, is_told, on_land, Part, INK, RED};
use crate::paint::{Align, Drawing, Face, Font, Op, Rect, Stroke, Tint, Written};

const NAME: Font = Font::new(Face::Sans, 400, 12.0);
const STRONG: Font = Font::new(Face::Sans, 500, 12.0);
const SMALL: Font = Font::new(Face::Sans, 400, 11.0);
const UNIT: Font = Font::new(Face::Sans, 400, 10.5);
const CREDITS: Font = Font::new(Face::Sans, 400, 10.0);
const FIGURE: Font = Font::new(Face::Mono, 400, 12.0);
const LARGE: Font = Font::new(Face::Mono, 400, 14.0);
const ENDS: Font = Font::new(Face::Mono, 400, 10.0);

/// From the edges of the map
const EDGE: f32 = 10.0;
const GLASS: f32 = 10.0;
const BUTTON: f32 = 30.0;
/// The same, under a finger
const TOUCHED: f32 = 40.0;

/// The buttons of the view a host leaves to the user
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    pub zoom: bool,
    pub fit: bool,
    pub dimension: bool,
    pub compass: bool,
}

impl Default for Controls {
    fn default() -> Controls {
        Controls {
            zoom: true,
            fit: true,
            dimension: true,
            compass: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    ZoomIn,
    ZoomOut,
    Fit,
    Dimension,
    North,
}

impl Button {
    pub fn name(self) -> &'static str {
        match self {
            Button::ZoomIn => "Zoom in",
            Button::ZoomOut => "Zoom out",
            Button::Fit => "Fit flight",
            Button::Dimension => "Toggle 3D",
            Button::North => "Reset to north",
        }
    }
}

/// What lies over the map, and where what can be pressed is
#[derive(Debug, Default, PartialEq)]
pub struct Laid {
    pub drawing: Drawing,
    places: Vec<(Rect, Button)>,
}

impl Laid {
    /// The button at a place
    pub fn at(&self, at: [f32; 2]) -> Option<Button> {
        let found = self.places.iter().find(|(place, _)| place.holds(at));
        found.map(|(_, button)| *button)
    }
}

/// What a map has over it at a time
pub struct Hud<'a> {
    pub read: &'a Read<'a>,
    pub t: f64,
    pub size: (f32, f32),
    pub scene: &'a Scene,
    pub display: &'a Display,
    pub controls: Controls,
    pub sticks: StickMode,
    pub around: &'a [Spotted],
    /// Where the pointer is
    pub pointed: Option<[f32; 2]>,
    /// The user has fingers: larger buttons
    pub touched: bool,
}

impl Hud<'_> {
    pub fn lay(&self, measure: Measure) -> Laid {
        let mut laid = Laid::default();
        let (w, h) = self.size;
        let (channels, display) = (self.read.channels, self.display);
        let drawing = &mut laid.drawing;
        if display.shows(Layer::Traffic) {
            let planes = traffic::draw(self.around, self.read.units, w, h);
            put(drawing, [0.0; 2], planes);
        }
        let shows = |layer: Layer| {
            layer.is_in(channels)
                && has_room(layer, self.size)
                && display.shows(layer)
                && is_told(channels, layer, self.t)
        };
        let has_charge = shows(Layer::Battery);
        if has_charge {
            self.charge(drawing);
        }
        let top = if has_charge { 34.0 } else { EDGE };
        if shows(Layer::Status) {
            self.status(drawing, top, measure);
        }
        let figures = over::figures(channels, display, self.size);
        let told = self.figures(drawing, &figures, measure);
        if shows(Layer::Attitude) {
            let side = 2.0 * DIAL + 4.0;
            let dial = over::attitude(channels, self.t, side, side);
            put(drawing, [6.0, h - 14.0 - side], dial);
        }
        if shows(Layer::Sticks) {
            let bottom = if figures.is_empty() { 20.0 } else { 72.0 };
            let sticks = over::sticks(channels, self.sticks, self.t, 120.0, 54.0);
            put(drawing, [w / 2.0 - 60.0, h - bottom - 54.0], sticks);
        }
        if shows(Layer::Gimbal) {
            let ink = on_land(self.scene.is_pale());
            let scale = over::gimbal(channels, self.t, ink, TILT + 10.0, 150.0);
            put(drawing, [w - 58.0 - TILT, h / 2.0 - 75.0], scale);
        }
        if shows(Layer::Legend) {
            self.legend(drawing);
        }
        self.credits(drawing, measure);
        self.buttons(&mut laid, top, told);
        laid
    }

    fn button(&self) -> f32 {
        if self.touched {
            TOUCHED
        } else {
            BUTTON
        }
    }

    fn charge(&self, drawing: &mut Drawing) {
        let (w, _) = self.size;
        let channels = self.read.channels;
        drawing.rect(Rect::new(0.0, 0.0, w, 24.0), Tint::Pane);
        let [charge, left] = over::charge_told(channels, self.t);
        let mut right = w - 12.0;
        if has(channels, battery(BatteryChannel::RemainingFlightTime)) {
            let at = Written::new(left, [right, 12.0], INK.opacity(0.7));
            drawing.write(at.align(Align::Right).font(FIGURE));
            right -= 37.0 + 9.0;
        }
        let at = Written::new(charge, [right, 12.0], INK);
        drawing.write(at.align(Align::Right).font(FIGURE));
        right -= 30.0 + 9.0;
        let bar = over::charge(channels, self.t, (right - 12.0).max(1.0), 24.0);
        put(drawing, [12.0, 0.0], bar);
    }

    fn status(&self, drawing: &mut Drawing, top: f32, measure: Measure) {
        const PAD: f32 = 12.0;
        const GAP: f32 = 7.0;
        let Read {
            channels, curves, ..
        } = *self.read;
        // Beside the buttons: the last ones are left out where there is no room
        let most = self.size.0 - 2.0 * EDGE - self.button() - 10.0;
        let middle = top + 15.0;
        let mut inside = Drawing::default();
        let mut wide = 0.0;
        for part in Part::of(channels, curves) {
            let Some(told) = part.told(channels, curves, self.t) else {
                continue;
            };
            let mut x = EDGE + wide + PAD;
            let mut drawn = Drawing::default();
            if wide > 0.0 {
                let line = Stroke::new(INK.opacity(0.12), 1.0);
                let at = EDGE + wide;
                drawn.segment([at, top + 1.0], [at, top + 29.0], line);
            }
            if let Some(dot) = told.dot {
                drawn.disc([x + 4.0, middle], 4.0, dot);
                x += 8.0 + GAP;
            }
            if let Some(name) = part.name() {
                left(&mut drawn, name, [x, middle], NAME, INK.opacity(0.68));
                x += measure(NAME, name) + GAP;
            }
            if let Some(text) = &told.text {
                let (font, ink) = match part {
                    Part::Mode => (STRONG, INK),
                    Part::Recording => (FIGURE, RED),
                    _ => (FIGURE, INK),
                };
                left(&mut drawn, text, [x, middle], font, ink);
                x += measure(font, text) + GAP;
            }
            if let Some(level) = told.level {
                put(&mut drawn, [x, middle - 6.0], over::bars(level, 12.0));
                x += 20.0 + GAP;
            }
            let end = x - GAP + PAD - EDGE;
            if end > most {
                break;
            }
            wide = end;
            inside.0.extend(drawn.0);
        }
        if wide > 0.0 {
            glass(drawing, Rect::new(EDGE, top, wide, 30.0), GLASS);
            drawing.0.extend(inside.0);
        }
    }

    /// Returns where they end at the right
    fn figures(&self, drawing: &mut Drawing, figures: &[MapValue], measure: Measure) -> f32 {
        if figures.is_empty() {
            return 0.0;
        }
        let (w, h) = self.size;
        let Read {
            channels, units, ..
        } = *self.read;
        let cells = figures.iter().map(|figure| {
            let (value, unit) = over::figure(channels, units, *figure, self.t);
            let long = measure(LARGE, &value);
            let told = long + 1.0 + measure(UNIT, unit);
            let wide = told.max(measure(SMALL, figure.name()));
            ((wide + 14.0).max(66.0), figure.name(), value, unit, told)
        });
        let cells: Vec<_> = cells.collect();
        let wide: f32 = cells.iter().map(|cell| cell.0).sum::<f32>() + 8.0;
        let (mut x, top) = ((w - wide) / 2.0, h - 20.0 - 46.0);
        glass(drawing, Rect::new(x, top, wide, 46.0), GLASS);
        x += 4.0;
        for (index, (cell, name, value, unit, told)) in cells.into_iter().enumerate() {
            if index > 0 {
                let line = Stroke::new(INK.opacity(0.12), 1.0);
                drawing.segment([x, top + 6.0], [x, top + 40.0], line);
            }
            let middle = x + cell / 2.0;
            let named = Written::new(name, [middle, top + 13.0], INK.opacity(0.68));
            drawing.write(named.font(SMALL));
            let (from, foot) = (middle - told / 2.0, top + 35.0);
            let after = from + told - measure(UNIT, unit);
            let value = Written::new(value, [from, foot], INK).standing();
            drawing.write(value.align(Align::Left).font(LARGE));
            let unit = Written::new(unit, [after, foot], INK.opacity(0.6)).standing();
            drawing.write(unit.align(Align::Left).font(UNIT));
            x += cell;
        }
        x + 4.0
    }

    fn legend(&self, drawing: &mut Drawing) {
        let track = &self.scene.track;
        let Some([low, high]) = over::legend_ends(track, self.read.units) else {
            return;
        };
        let (w, h) = self.size;
        let room = Rect::new(w - EDGE - 150.0, h - 20.0 - 44.0, 150.0, 44.0);
        glass(drawing, room, GLASS);
        let (x, y) = (room.x + 10.0, room.y + 30.0);
        let name = track.drawn_by.label();
        let name = Written::new(name, [x + 65.0, room.y + 13.0], INK.opacity(0.68));
        drawing.write(name.font(SMALL));
        let [before, after] = [&low, &high].map(|end| ENDS.width(end) + 6.0);
        left(drawing, &low, [x, y], ENDS, INK);
        let end = Written::new(high, [x + 130.0, y], INK);
        drawing.write(end.align(Align::Right).font(ENDS));
        let level = track.at(self.t).and_then(|value| track.level(value));
        let bar = over::legend(level, (130.0 - before - after).max(6.0), 15.0);
        put(drawing, [x + before, y - 7.5], bar);
    }

    /// Whom the tiles are owed to, as much as there is room for
    fn credits(&self, drawing: &mut Drawing, measure: Measure) {
        let (w, h) = self.size;
        let credits = self.scene.credits();
        let ink = on_land(self.scene.is_pale()).opacity(0.8);
        let (align, x) = match measure(CREDITS, &credits) > w - 16.0 {
            true => (Align::Left, 8.0),
            false => (Align::Right, w - 8.0),
        };
        let text = Written::new(credits, [x, h - 9.0], ink);
        drawing.write(text.align(align).font(CREDITS));
    }

    /// Down the right side, no lower than the figures that end at `told` when they go under them
    fn buttons(&self, laid: &mut Laid, top: f32, told: f32) {
        let side = self.button();
        let (w, h) = self.size;
        let x = w - EDGE - side;
        let has = self.controls;
        // Two fingers do the same as the first and the last ones
        let is_low = self.touched && h < 400.0;
        let groups: [(bool, &[Button]); 4] = [
            (has.zoom && !is_low, &[Button::ZoomIn, Button::ZoomOut]),
            (has.fit, &[Button::Fit]),
            (has.dimension, &[Button::Dimension]),
            (has.compass && !is_low, &[Button::North]),
        ];
        let bottom = if told > x { h - 72.0 } else { h - 20.0 };
        let mut y = top;
        for (_, buttons) in groups.iter().filter(|(shown, _)| *shown) {
            let tall = side * buttons.len() as f32;
            if y + tall > bottom {
                break;
            }
            let round = match buttons {
                [Button::North] => side / 2.0,
                _ => GLASS,
            };
            glass(&mut laid.drawing, Rect::new(x, y, side, tall), round);
            for (index, button) in buttons.iter().enumerate() {
                let room = Rect::new(x, y + side * index as f32, side, side);
                if index > 0 {
                    let line = Stroke::new(INK.opacity(0.12), 1.0);
                    laid.drawing.segment([x, room.y], [x + side, room.y], line);
                }
                if self.pointed.is_some_and(|at| room.holds(at)) {
                    laid.drawing.round_rect(room, round, INK.opacity(0.1));
                }
                let middle = [x + side / 2.0, room.y + side / 2.0];
                let drawing = &mut laid.drawing;
                match button {
                    Button::Dimension => {
                        let name = if self.scene.is_flat() { "3D" } else { "2D" };
                        let font = Font::new(Face::Sans, 600, 12.0);
                        drawing.write(Written::new(name, middle, INK).font(font));
                    }
                    Button::North => {
                        let needle = over::compass(self.scene.heading(), side, side);
                        put(drawing, [x, room.y], needle);
                    }
                    button => sign(drawing, *button, middle),
                }
                laid.places.push((room, *button));
            }
            y += tall + 6.0;
        }
    }
}

/// The sign of a button, around its middle
fn sign(drawing: &mut Drawing, button: Button, [x, y]: [f32; 2]) {
    let stroke = Stroke::new(INK, 1.5).round();
    let mut line = |points: &[[f32; 2]]| {
        let points = points.iter().map(|[a, b]| [x + a, y + b]);
        drawing.line(points.collect(), stroke);
    };
    match button {
        Button::ZoomIn => {
            line(&[[-5.0, 0.0], [5.0, 0.0]]);
            line(&[[0.0, -5.0], [0.0, 5.0]]);
        }
        Button::ZoomOut => line(&[[-5.0, 0.0], [5.0, 0.0]]),
        Button::Fit => {
            for [a, b] in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
                line(&[[6.0 * a, 2.5 * b], [6.0 * a, 6.0 * b], [2.5 * a, 6.0 * b]]);
            }
        }
        Button::Dimension | Button::North => {}
    }
}

fn left(
    drawing: &mut Drawing,
    text: &str,
    at: [f32; 2],
    font: Font,
    ink: impl Into<crate::paint::Color>,
) {
    drawing.write(Written::new(text, at, ink).align(Align::Left).font(font));
}

/// Another drawing, from a place
fn put(drawing: &mut Drawing, at: [f32; 2], other: Drawing) {
    let place = Op::Place {
        at,
        turn: 0.0,
        scale: 1.0,
    };
    drawing.within(place, |drawing| drawing.0.extend(other.0));
}

fn outline(drawing: &mut Drawing, rect: Rect, radius: f32, stroke: Stroke) {
    drawing.0.push(Op::Edge {
        rect,
        radius,
        stroke,
    });
}

fn glass(drawing: &mut Drawing, rect: Rect, radius: f32) {
    drawing.round_rect(rect, radius, Tint::Pane);
    outline(drawing, rect, radius, Stroke::new(Tint::Line, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_found_where_it_is() {
        let laid = Laid {
            places: vec![(Rect::new(0.0, 10.0, 30.0, 30.0), Button::Fit)],
            ..Laid::default()
        };
        assert_eq!(laid.at([20.0, 20.0]), Some(Button::Fit));
        assert_eq!(laid.at([20.0, 50.0]), None);
    }
}
