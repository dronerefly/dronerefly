//! What a canvas shows, and what the pointer does in it.

use dronerefly_flight_display::{Chart, ChartOptions};
use dronerefly_flight_drawing::hands::Input;
use dronerefly_flight_drawing::paint::{Drawing, Face, Font, Op, Rect, Tint, Written};
use dronerefly_flight_drawing::{attitude, proximity, sticks};
use wasm_bindgen::prelude::*;
use web_sys::CanvasRenderingContext2d;

use super::along::Along;
use super::gpu::Gpu;
use super::map::Map;
use super::paint::{draw, Look};
use super::state::State;
use crate::options::{Kind, Options};

const NO_DATA: &str = "No data in this flight";

/// How a view is seen: its size in points, and the pixels of one
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub size: [f32; 2],
    pub density: f32,
}

/// An event of the pointer, where it is in the view
#[derive(Debug, Clone, Copy)]
pub struct Pointer {
    pub id: i32,
    pub at: [f32; 2],
    /// In milliseconds
    pub time: f64,
    pub is_touch: bool,
    /// With another button than the first, or a key held
    pub turns: bool,
}

/// The pointers down in a view
#[derive(Default)]
pub struct Down {
    pub all: Vec<(i32, [f32; 2])>,
    /// Two were, until none is
    pub were_two: bool,
}

impl Down {
    pub fn two(&self) -> Option<[[f32; 2]; 2]> {
        match self.all[..] {
            [(_, a), (_, b)] => Some([a, b]),
            _ => None,
        }
    }

    /// Where a pointer that is down was, once it moved
    pub fn go(&mut self, pointer: &Pointer) -> Option<[f32; 2]> {
        let mut all = self.all.iter_mut();
        let (_, at) = all.find(|(id, _)| *id == pointer.id)?;
        Some(std::mem::replace(at, pointer.at))
    }

    fn lift(&mut self, id: i32) -> bool {
        let before = self.all.len();
        self.all.retain(|(of, _)| *of != id);
        before != self.all.len()
    }
}

/// What a canvas shows, of its kind
pub enum What {
    Map(Box<Map>),
    /// A chart, or the states
    Along(Box<Along>),
    /// Nothing is done in it
    Still(Kind),
}

pub struct View {
    pub kind: Kind,
    what: What,
    down: Down,
    /// What lies over its image, or all of it
    over: Option<(Drawing, Look)>,
}

impl View {
    pub fn new(kind: Kind, id: u32) -> View {
        View {
            kind,
            what: match kind {
                Kind::Map => What::Map(Box::new(Map::new(id))),
                Kind::Chart | Kind::States => What::Along(Box::default()),
                kind => What::Still(kind),
            },
            down: Down::default(),
            over: None,
        }
    }

    pub fn map(&mut self) -> Option<&mut Map> {
        match &mut self.what {
            What::Map(map) => Some(map),
            _ => None,
        }
    }

    /// The options are others
    pub fn renew(&mut self) {
        match &mut self.what {
            What::Map(map) => map.renew(),
            What::Along(along) => along.renew(),
            What::Still(_) => {}
        }
    }

    /// Empty again, as a canvas that was given a size
    pub fn clear(&mut self) {
        self.over = None;
    }

    /// Draws it in a canvas, `more` over it
    pub fn draw(
        &mut self,
        c: &CanvasRenderingContext2d,
        gpu: &mut Gpu,
        state: &mut State,
        options: &Options,
        (room, now): (Room, f64),
        more: Vec<Op>,
    ) -> Result<(), JsValue> {
        let [w, h] = room.size;
        let (look, t) = (state.look(), state.session.playhead());
        let whole = Rect::new(0.0, 0.0, w, h);
        let density = f64::from(room.density);
        let in_points = || c.set_transform(density, 0.0, 0.0, density, 0.0, 0.0);
        let mut over = Drawing::default();
        // What is under it, when it is another than the last one
        let mut under = None;
        if !self.has_data(options, state) {
            over.rect(whole, Tint::Content);
            if state.session.flight().is_some() {
                let font = Font::new(Face::Sans, 400, 12.0);
                let text = Written::new(NO_DATA, [w / 2.0, h / 2.0], Tint::Faint);
                over.write(text.font(font));
            }
        } else {
            match (&mut self.what, state.read()) {
                (What::Map(map), _) => {
                    let Options::Map(of, _) = options else {
                        return Ok(());
                    };
                    in_points()?;
                    let mut back = Drawing::default();
                    back.rect(whole, Tint::Content);
                    draw(c, &back, look)?;
                    over = map.draw(c, gpu, state, of, (room, now));
                    self.over = None;
                }
                (What::Along(along), _) => {
                    let (is_new, drawing) = along.draw(c, state, options, room);
                    (under, over) = (along.image(), drawing);
                    if is_new {
                        self.over = None;
                    }
                }
                (What::Still(kind), Some(read)) => {
                    let (flight, units) = (read.channels.flight, read.units);
                    let drawing = match kind {
                        Kind::Attitude => attitude::draw(&read, t, w, h),
                        Kind::Sticks => sticks::draw(flight, state.settings.stick_mode, t, w, h),
                        _ => proximity::draw(flight, units, t, w, h),
                    };
                    over.rect(whole, Tint::Content);
                    over.0.extend(drawing.0);
                }
                (What::Still(_), None) => {}
            }
        }
        over.0.extend(more);
        let shown = Some((over, look));
        if self.over == shown {
            return Ok(());
        }
        if let Some(image) = under {
            c.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)?;
            c.clear_rect(0.0, 0.0, image.width().into(), image.height().into());
            c.draw_image_with_html_canvas_element(&image, 0.0, 0.0)?;
        }
        in_points()?;
        self.over = shown;
        match &self.over {
            Some((over, look)) => draw(c, over, *look),
            None => Ok(()),
        }
    }

    fn has_data(&self, options: &Options, state: &State) -> bool {
        let Some(flight) = state.session.flight() else {
            return false;
        };
        match (options, &self.what) {
            (Options::Chart(Chart::Lines, ..), _) => true,
            (Options::Chart(chart, ..), _) => chart.has_data(flight),
            (Options::States(_), _) => Kind::States.has_data(flight),
            (_, What::Still(kind)) => kind.has_data(flight),
            _ => Kind::Map.has_data(flight),
        }
    }

    /// Whether something is done in it
    pub fn zooms(&self) -> bool {
        !matches!(self.what, What::Still(_))
    }

    /// What the fingers leave to the page over it
    pub fn touch_action(&self, options: &Options) -> &'static str {
        match &self.what {
            What::Map(_) => options.wheel().touch_action(),
            // They go up and down in the page, but where the lanes do
            What::Along(along) if along.scrolls() => "none",
            What::Along(_) => "pan-y",
            What::Still(_) => "auto",
        }
    }

    pub fn press(&mut self, state: &mut State, pointer: &Pointer) {
        if self.down.all.len() == 2 {
            return;
        }
        self.down.all.push((pointer.id, pointer.at));
        self.down.were_two |= self.down.all.len() == 2;
        match &mut self.what {
            What::Map(map) => map.press(&self.down, pointer),
            What::Along(along) => along.press(state, &self.down, pointer),
            What::Still(_) => {}
        }
    }

    /// The cursor of the pointer where it is, for the ones that hover
    pub fn go(
        &mut self,
        state: &mut State,
        options: &Options,
        pointer: &Pointer,
    ) -> Option<&'static str> {
        let was = self.down.go(pointer);
        match &mut self.what {
            What::Map(map) => map.go(&self.down, options, pointer, was),
            What::Along(along) => along.go(state, &self.down, pointer, was),
            What::Still(_) => None,
        }
    }

    /// Whether the options changed
    pub fn lift(
        &mut self,
        state: &mut State,
        options: &mut Options,
        pointer: &Pointer,
        is_cancelled: bool,
    ) -> bool {
        if !self.down.lift(pointer.id) {
            return false;
        }
        let changed = match &mut self.what {
            What::Map(map) => map.lift(&self.down, options, pointer, is_cancelled),
            What::Along(along) => along.lift(state, options, pointer, is_cancelled),
            What::Still(_) => false,
        };
        self.down.were_two &= !self.down.all.is_empty();
        changed
    }

    pub fn leave(&mut self, state: &mut State) {
        match &mut self.what {
            What::Map(map) => map.leave(),
            What::Along(along) => along.take(state, Input::Leave),
            What::Still(_) => {}
        }
    }

    /// A turn of the wheel in it, by points: whether it takes it, `zooms` or not
    pub fn wheel(
        &mut self,
        state: &mut State,
        at: [f32; 2],
        by: [f32; 2],
        (is_held, zooms): (bool, bool),
    ) -> bool {
        match &mut self.what {
            What::Map(map) => map.wheel(at, by[1], is_held, zooms),
            What::Along(along) => along.wheel(state, at, by, (is_held, zooms)),
            What::Still(_) => false,
        }
    }

    /// Closes what is open over it: whether something was
    pub fn escape(&mut self) -> bool {
        self.map().is_some_and(Map::escape)
    }
}

/// The lines a user hid, or showed again
pub fn toggle(options: &mut ChartOptions, channel: String) {
    if !options.hidden.remove(&channel) {
        options.hidden.insert(channel);
    }
}
