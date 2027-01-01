//! What is along the time: a chart, or the states of the flight.

use dronerefly_flight_drawing::chart::{self, Lines};
use dronerefly_flight_drawing::hands::{is_on_playhead, Hands, Input};
use dronerefly_flight_drawing::legend::Legend;
use dronerefly_flight_drawing::paint::{Drawing, Op, Rect, Tint};
use dronerefly_flight_drawing::states;
use dronerefly_flight_drawing::time::Across;
use dronerefly_model::Channel;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use super::paint::{draw, measure, Look};
use super::state::State;
use super::view::{toggle, Down, Pointer, Room};
use crate::options::Options;

/// Points a finger goes before it says what it does
const TOLD: f32 = 6.0;
/// Milliseconds between two fingers that went down together, at most
const TOGETHER: f64 = 400.0;

/// What the image that stays was drawn for
#[derive(PartialEq)]
struct Key {
    range: (f64, f64),
    down: f32,
    top: f32,
    changes: u32,
    room: Room,
    look: Look,
}

/// What a finger down does, when it doesn't move the playhead
enum Held {
    /// It is over a name of the legend
    Line(Channel),
    /// It scrolls the lanes, from there
    Lanes(f32),
}

#[derive(Default)]
pub struct Along {
    /// Those of the options and of the flight, as of a change
    lines: Option<(u32, Lines)>,
    legend: Legend,
    hands: Hands,
    /// The lines are long to draw: they are kept as an image under the playhead
    under: Option<CanvasRenderingContext2d>,
    of: Option<Key>,
    /// How far down the lanes are scrolled, and may be
    down: f32,
    most: f32,
    width: f32,
    /// When the first finger went down
    first: f64,
    /// A finger that didn't say yet whether it scrolls the page: where and when it went down
    waiting: Option<([f32; 2], f64)>,
    held: Option<Held>,
}

impl Along {
    pub fn renew(&mut self) {
        self.lines = None;
        self.of = None;
    }

    /// Whether its lanes go up and down
    pub fn scrolls(&self) -> bool {
        self.most > 0.0
    }

    fn across(&self, state: &State) -> Across {
        match &self.lines {
            Some((_, lines)) => lines.across(self.width, state.range),
            None => states::across(self.width, state.range),
        }
    }

    pub fn take(&mut self, state: &mut State, input: Input) {
        if state.session.flight().is_none() {
            return;
        }
        let (t, end) = (state.session.playhead(), state.session.end());
        let acts = self.hands.take(input, self.across(state), t, end);
        state.act(acts);
    }

    /// Whether the image under it was drawn again, and what lies over it
    pub fn draw(
        &mut self,
        c: &CanvasRenderingContext2d,
        state: &mut State,
        options: &Options,
        room: Room,
    ) -> (bool, Drawing) {
        let [w, h] = room.size;
        self.width = w;
        let chart = match options {
            Options::Chart(chart, drawn, _) => Some((*chart, drawn)),
            _ => None,
        };
        if let Some((chart, drawn)) = chart {
            let is_old = self
                .lines
                .as_ref()
                .is_none_or(|(of, _)| *of != state.changes);
            if is_old {
                state.prepare(drawn);
                let read = state.read();
                self.lines = read.map(|read| (state.changes, Lines::new(chart, drawn, &read)));
                self.of = None;
            }
        }
        let Some(read) = state.read() else {
            self.legend = Legend::default();
            return (false, Drawing::default());
        };
        let (playhead, pointed) = (state.session.playhead(), state.pointed);
        let mut over = Drawing::default();
        let hidden: Vec<Channel> = match (&self.lines, chart) {
            (Some((_, lines)), Some((_, drawn))) => {
                let measure = |font, text: &str| measure(c, font, text);
                let t = state.read_at();
                self.legend = Legend::new(lines, drawn, &read, t, w, &measure);
                over.0.append(&mut self.legend.drawing.0);
                let all = lines.traces.iter().map(|line| line.channel);
                all.filter(|c| drawn.hidden.contains(&c.id())).collect()
            }
            _ => {
                self.legend = Legend::default();
                let (_, most) = states::heights(read.curves.lanes.len(), h);
                self.most = most;
                self.down = self.down.min(most);
                Vec::new()
            }
        };
        let top = self.legend.height;
        let inner = chart::Room {
            w,
            h: (h - top).max(1.0),
            times: true,
        };
        let across = self.across(state);
        let placed = |drawing: Drawing| {
            let place = Op::Place {
                at: [0.0, top],
                turn: 0.0,
                scale: 1.0,
            };
            [vec![place], drawing.0, vec![Op::Back]].concat()
        };
        over.0.extend(placed(match &self.lines {
            Some((_, lines)) => lines.cursor(&read, &hidden, inner, playhead, pointed),
            None => states::cursor(across, h, playhead, pointed),
        }));
        let key = Key {
            range: state.range,
            down: self.down,
            top,
            changes: state.changes,
            room,
            look: state.look(),
        };
        let is_new = self.of.as_ref() != Some(&key);
        if is_new {
            let mut under = Drawing::default();
            under.rect(Rect::new(0.0, 0.0, w, h), Tint::Content);
            under.0.extend(placed(match &self.lines {
                Some((_, lines)) => lines.draw(&read, &hidden, inner),
                None => states::draw(&read.curves.lanes, across, w, h, self.down),
            }));
            self.keep(c, &under, &key);
            self.of = Some(key);
        }
        (is_new, over)
    }

    /// Draws what stays in an image of its own, as large as the canvas
    fn keep(&mut self, c: &CanvasRenderingContext2d, drawing: &Drawing, key: &Key) {
        let Some(page) = c.canvas() else { return };
        if self.under.is_none() {
            let made = page.clone_node().ok();
            let canvas = made.and_then(|node| node.dyn_into::<HtmlCanvasElement>().ok());
            let context = canvas.and_then(|canvas| canvas.get_context("2d").ok().flatten());
            self.under = context.and_then(|context| context.dyn_into().ok());
        }
        let Some(under) = &self.under else { return };
        if let Some(canvas) = under.canvas() {
            if [canvas.width(), canvas.height()] != [page.width(), page.height()] {
                canvas.set_width(page.width());
                canvas.set_height(page.height());
            }
        }
        let density = f64::from(key.room.density);
        let _ = under.set_transform(density, 0.0, 0.0, density, 0.0, 0.0);
        let [w, h] = key.room.size.map(f64::from);
        under.clear_rect(0.0, 0.0, w, h);
        let _ = draw(under, drawing, key.look);
    }

    /// The image of what stays
    pub fn image(&self) -> Option<HtmlCanvasElement> {
        self.under.as_ref()?.canvas()
    }

    pub fn press(&mut self, state: &mut State, down: &Down, pointer: &Pointer) {
        if let Some([a, b]) = down.two() {
            // The first finger moved nothing yet: nothing to put back
            let together = self.waiting.is_none() && pointer.time - self.first < TOGETHER;
            let at = [a[0], b[0]];
            (self.waiting, self.held) = (None, None);
            return self.take(state, Input::Fingers { at, together });
        }
        self.first = pointer.time;
        self.held = self.legend.at(pointer.at).map(Held::Line);
        if self.held.is_none() {
            self.waiting = Some((pointer.at, pointer.time));
            if !pointer.is_touch {
                self.tell(state);
            }
        }
    }

    /// The press that waited is one of the playhead
    fn tell(&mut self, state: &mut State) {
        if let Some(([x, _], at)) = self.waiting.take() {
            self.take(state, Input::Press { x, at });
        }
    }

    pub fn go(
        &mut self,
        state: &mut State,
        down: &Down,
        pointer: &Pointer,
        was: Option<[f32; 2]>,
    ) -> Option<&'static str> {
        let [x, y] = pointer.at;
        if was.is_none() {
            if pointer.is_touch {
                return None;
            }
            if self.legend.at(pointer.at).is_some() {
                self.take(state, Input::Leave);
                return Some("pointer");
            }
            self.take(state, Input::Hover { x });
            let t = state.session.playhead();
            return Some(match is_on_playhead(x, self.across(state), t) {
                true => "ew-resize",
                false => "default",
            });
        }
        if let Some(([from, top], _)) = self.waiting {
            let [aside, along] = [(x - from).abs(), (y - top).abs()];
            if self.scrolls() && along >= TOLD && along > aside {
                self.waiting = None;
                self.held = Some(Held::Lanes(y));
            } else if aside < TOLD || aside < along {
                return None;
            } else {
                self.tell(state);
            }
        }
        if let Some([a, b]) = down.two() {
            self.take(state, Input::FingersMove { at: [a[0], b[0]] });
            return None;
        }
        match &mut self.held {
            Some(Held::Lanes(last)) => {
                let by = std::mem::replace(last, y) - y;
                self.scroll(by);
            }
            Some(Held::Line(_)) => {}
            None if !down.were_two => self.take(state, Input::Drag { x }),
            None => {}
        }
        None
    }

    fn scroll(&mut self, by: f32) {
        self.down = (self.down + by).clamp(0.0, self.most);
    }

    pub fn lift(
        &mut self,
        state: &mut State,
        options: &mut Options,
        pointer: &Pointer,
        is_cancelled: bool,
    ) -> bool {
        if is_cancelled {
            self.waiting = None;
        }
        self.tell(state);
        let held = self.held.take();
        let (Some(Held::Line(channel)), Options::Chart(_, drawn, _)) = (held, options) else {
            return false;
        };
        if is_cancelled || self.legend.at(pointer.at) != Some(channel) {
            return false;
        }
        toggle(drawn, channel.id());
        self.renew();
        true
    }

    pub fn wheel(
        &mut self,
        state: &mut State,
        [x, _]: [f32; 2],
        by: [f32; 2],
        (is_held, zooms): (bool, bool),
    ) -> bool {
        if state.session.flight().is_none() || !zooms {
            return false;
        }
        if self.scrolls() && !is_held && by[1].abs() >= by[0].abs() {
            self.scroll(by[1]);
            return true;
        }
        let ctrl = is_held;
        self.take(state, Input::Wheel { x, by, ctrl });
        true
    }
}
