//! The page: its GPU, its viewers and their canvases, and the frame that draws them.

use std::cell::RefCell;

use dronerefly_flight_drawing::paint::{Face, Font, Op, Rect, Tint, Written};
use dronerefly_map::TileServer;
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, MediaQueryList};

use super::canvas::Listeners;
use super::gpu::{was_lost, Gpu};
use super::paint::measure;
use super::state::State;
use super::view::{Room, View};
use super::wake;
use crate::options::{self, Kind, Options};
use crate::settings::{Backend, Checked};

/// Milliseconds between the frames of the playback: under a 60th of a second, so that the next one
/// is on the screen's next frame at 60 Hz, and on its second at 120 Hz. The log has ten values a
/// second: more frames between them would only cost
const PLAYED: f64 = 14.0;

/// Milliseconds the hint of the zoom is shown, the last of them fading
const HINT_SHOWN: f64 = 1500.0;
const HINT_FADE: f64 = 300.0;

/// A view in a canvas
pub struct Canvas {
    pub id: u32,
    pub element: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    pub view: View,
    pub options: Options,
    /// Since when, and in which words, it tells how to zoom: the wheel was left to the page
    pub hint: Option<(f64, &'static str)>,
    /// In pixels
    size: [u32; 2],
    /// Whether some of it is on screen
    pub visible: bool,
    /// Whether it must be drawn again
    pub due: bool,
    /// Whether the user changed its options: it raises `change`
    pub changed: bool,
    cursor: &'static str,
    touch: &'static str,
    listeners: Option<Listeners>,
}

impl Canvas {
    pub fn point(&mut self, cursor: &'static str) {
        if cursor != self.cursor {
            self.cursor = cursor;
            let _ = self.element.style().set_property("cursor", cursor);
        }
    }

    fn set_options(&mut self, options: Options) {
        self.options = options;
        self.view.renew();
        self.due = true;
    }

    /// How to zoom, over the view darkened a little: as pages that embed a map tell it
    fn hint(&mut self, [w, h]: [f32; 2], now: f64) -> Vec<Op> {
        let Some((since, text)) = self.hint else {
            return Vec::new();
        };
        let left = (HINT_SHOWN - (now - since)) / HINT_FADE;
        if left <= 0.0 {
            self.hint = None;
            return Vec::new();
        }
        wake::ask(self.id, 1000.0 / 30.0);
        let opacity = left.min(1.0) as f32;
        let font = Font::new(Face::Sans, 400, 14.0);
        let wide = measure(&self.context, font, text) + 28.0;
        let plate = Rect::new((w - wide) / 2.0, h / 2.0 - 17.0, wide, 34.0);
        let fill = |rect, radius, fill| Op::Rect { rect, radius, fill };
        let dim = Tint::Pair([0; 2]).opacity(0.45 * opacity);
        let text = Written::new(text, [w / 2.0, h / 2.0], Tint::Ink.opacity(opacity));
        vec![
            fill(Rect::new(0.0, 0.0, w, h), 0.0, dim),
            fill(plate, 8.0, Tint::Panel.opacity(0.92 * opacity)),
            Op::Text(text.font(font)),
        ]
    }

    fn draw(&mut self, gpu: &mut Gpu, state: &mut State, now: f64) {
        let (width, height) = (self.element.client_width(), self.element.client_height());
        if width <= 0 || height <= 0 {
            return;
        }
        let density = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()) as f32;
        let pixels = |points: i32| ((points as f32 * density).round() as u32).clamp(1, gpu.most);
        let size = [pixels(width), pixels(height)];
        if size != self.size {
            self.element.set_width(size[0]);
            self.element.set_height(size[1]);
            self.size = size;
            self.view.clear();
        }
        let room = Room {
            size: [width as f32, height as f32],
            density,
        };
        let hint = self.hint(room.size, now);
        let (c, options) = (&self.context, &self.options);
        if let Err(error) = self.view.draw(c, gpu, state, options, (room, now), hint) {
            web_sys::console::error_1(&error);
        }
        let touch = self.view.touch_action(&self.options);
        if touch != self.touch {
            self.touch = touch;
            let _ = self.element.style().set_property("touch-action", touch);
        }
    }
}

impl Drop for Canvas {
    /// Leaves the canvas as it was given
    fn drop(&mut self) {
        if let Some(listeners) = self.listeners.take() {
            listeners.remove(&self.element);
        }
    }
}

/// A viewer and its canvases
pub struct Slot {
    pub id: u32,
    pub state: State,
    pub canvases: Vec<Canvas>,
    /// What hears its events: `(type, value)`
    pub listener: Option<js_sys::Function>,
    /// Its settings, as JavaScript last set them
    pub settings: Value,
}

impl Slot {
    /// Every canvas drawn on the next frame: what they all show changed
    pub fn all_due(&mut self) {
        for canvas in &mut self.canvases {
            canvas.due = true;
        }
        wake::soon();
    }

    pub fn canvas(&mut self, id: u32) -> Option<&mut Canvas> {
        self.canvases.iter_mut().find(|canvas| canvas.id == id)
    }

    /// The options of a view as they are now
    pub fn read(&self, id: u32) -> Option<Value> {
        let canvas = self.canvases.iter().find(|canvas| canvas.id == id)?;
        Some(canvas.options.read())
    }

    /// Options given over those of a view: why not, for the host. Never a `change`.
    pub fn set_options(&mut self, id: u32, given: &Value) -> Result<(), String> {
        let canvas = self.canvas(id).ok_or("this view was unmounted")?;
        let kind = canvas.view.kind;
        let current = canvas.options.read();
        let options = options::check(kind, &options::over(kind, &current, given)?)?;
        canvas.set_options(options);
        wake::soon();
        Ok(())
    }

    fn tell(&self, out: &mut Vec<Out>, name: &'static str, value: impl Into<JsValue>) {
        if let Some(listener) = &self.listener {
            out.push((listener.clone(), name, value.into()));
        }
    }

    /// What happened since the last time, as JavaScript hears it: whether something did
    fn emit(&mut self, out: &mut Vec<Out>) -> bool {
        let changes = self.state.session.changes();
        let session = &self.state.session;
        if changes.flight {
            let name = match session.flight() {
                Some(_) => "opened",
                None => "closed",
            };
            self.tell(out, name, JsValue::NULL);
        }
        if changes.playhead {
            self.tell(out, "time", session.playhead());
        }
        if changes.playing {
            self.tell(out, "playing", session.is_playing());
        }
        if changes.speed {
            self.tell(out, "speed", session.speed());
        }
        if changes.selection {
            self.tell(out, "selection", selection(&self.state));
        }
        if changes.ground && session.ground().is_some() {
            self.tell(out, "updated", JsValue::NULL);
        }
        !changes.is_empty()
    }

    /// The options the user changed in the views: `change`, with the view's id and its options
    fn changes(&mut self, out: &mut Vec<Out>) {
        let mut told = Vec::new();
        for canvas in &mut self.canvases {
            if std::mem::take(&mut canvas.changed) {
                let options = to_js(&canvas.options.read());
                told.push(js_sys::Array::of2(&canvas.id.into(), &options));
            }
        }
        for change in told {
            self.tell(out, "change", change);
        }
    }
}

/// `[from, to]`, or null
pub fn selection(state: &State) -> JsValue {
    let selection = state.session.selection();
    selection.map_or(JsValue::NULL, |range| {
        js_sys::Array::of2(&range.start.into(), &range.end.into()).into()
    })
}

/// An event for JavaScript, sent once the page is no longer borrowed: its listener may call the
/// viewer back
pub type Out = (js_sys::Function, &'static str, JsValue);

pub struct Page {
    gpu: Gpu,
    pub slots: Vec<Slot>,
    next: u32,
    /// Whether Cmd is the command key
    pub mac: bool,
    system: Option<MediaQueryList>,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Runs `f` with the page: none before the first viewer, nor while a frame runs
pub fn with_page<R>(f: impl FnOnce(&mut Page) -> R) -> Option<R> {
    PAGE.with(|page| page.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn has_page() -> bool {
    PAGE.with(|page| page.try_borrow().is_ok_and(|page| page.is_some()))
}

/// Starts the page with its GPU: once
pub fn start(gpu: Gpu) {
    if has_page() {
        return;
    }
    let window = web_sys::window();
    let agent = window
        .as_ref()
        .and_then(|w| w.navigator().user_agent().ok());
    let query = window.and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok());
    let system = query.flatten();
    if let Some(system) = &system {
        // The theme of the system changed: as long as the page
        let changed = Closure::<dyn FnMut()>::new(|| {
            with_page(|page| page.slots.iter_mut().for_each(Slot::all_due));
        });
        system.set_onchange(Some(changed.as_ref().unchecked_ref()));
        changed.forget();
    }
    let page = Page {
        gpu,
        slots: Vec::new(),
        next: 0,
        mac: agent.is_some_and(|agent| agent.contains("Mac")),
        system,
    };
    PAGE.with(|cell| *cell.borrow_mut() = Some(page));
    wake::install(frame);
}

impl Page {
    /// What the maps are drawn with
    pub fn backend(&self) -> Backend {
        self.gpu.backend
    }

    fn next_id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    pub fn add(&mut self, settings: Value, checked: Checked, elevation: Option<TileServer>) -> u32 {
        let id = self.next_id();
        self.slots.push(Slot {
            id,
            state: State::new(id, checked, elevation),
            canvases: Vec::new(),
            listener: None,
            settings,
        });
        id
    }

    pub fn slot(&mut self, id: u32) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|slot| slot.id == id)
    }

    /// Draws a view in a canvas from the next frame on, with these options over its defaults
    pub fn mount(
        &mut self,
        viewer: u32,
        element: HtmlCanvasElement,
        kind: Kind,
        given: &Value,
    ) -> Result<u32, String> {
        let mut canvases = self.slots.iter().flat_map(|slot| &slot.canvases);
        if canvases.any(|canvas| canvas.element == element) {
            return Err("this canvas already shows a view".into());
        }
        let options = options::check(kind, &options::over(kind, &kind.defaults(), given)?)?;
        let context = element.get_context("2d").ok().flatten();
        let context = context.and_then(|context| context.dyn_into().ok());
        let context = context.ok_or("the canvas has another context")?;
        let id = self.next_id();
        let listeners = Listeners::new(&element, viewer, id).map_err(|e| format!("{e:?}"))?;
        let slot = self.slot(viewer).ok_or("this viewer was destroyed")?;
        slot.canvases.push(Canvas {
            id,
            element,
            context,
            view: View::new(kind, id),
            options,
            hint: None,
            size: [0, 0],
            visible: true,
            due: true,
            changed: false,
            cursor: "",
            touch: "",
            listeners: Some(listeners),
        });
        wake::soon();
        Ok(id)
    }

    pub fn unmount(&mut self, viewer: u32, id: u32) {
        if let Some(slot) = self.slot(viewer) {
            slot.canvases.retain(|canvas| canvas.id != id);
        }
    }

    /// A frame: the time of each viewer, then its views that must be drawn and are on screen
    fn frame(&mut self, now: f64, due: &[u32], out: &mut Vec<Out>) {
        let is_dark = self.system.as_ref().is_some_and(MediaQueryList::matches);
        let is_lost = was_lost();
        self.gpu.begin();
        for slot in &mut self.slots {
            if is_lost {
                let error = js_error("gpu_lost", "the GPU was lost: reload the page");
                slot.tell(out, "error", error);
            }
            slot.state.follow_theme(is_dark);
            if slot.state.advance(now) {
                wake::ask(slot.id, PLAYED);
            }
            let is_changed = slot.emit(out);
            slot.changes(out);
            let Slot {
                state, canvases, ..
            } = slot;
            for canvas in canvases {
                canvas.due |= is_changed || due.contains(&canvas.id);
                if canvas.due && canvas.visible {
                    canvas.due = false;
                    canvas.draw(&mut self.gpu, state, now);
                }
            }
        }
    }
}

/// An error with its code, as the API's
pub fn js_error(code: &str, message: &str) -> JsValue {
    let error = js_sys::Error::new(message);
    let _ = js_sys::Reflect::set(&error, &"code".into(), &code.into());
    error.into()
}

/// JSON as JavaScript's objects, its maps as objects
pub fn to_js(value: &impl serde::Serialize) -> JsValue {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    value.serialize(&serializer).unwrap_or(JsValue::NULL)
}

/// A frame of the page, asked by [`wake`]
fn frame() {
    let now = wake::now();
    let due = wake::due(now);
    let mut out = Vec::new();
    with_page(|page| page.frame(now, &due, &mut out));
    for (listener, name, value) in out {
        let _ = listener.call2(&JsValue::NULL, &name.into(), &value);
    }
    wake::plan();
}
