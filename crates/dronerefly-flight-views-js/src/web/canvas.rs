//! What a canvas hears: its pointers, its wheel and its keys, its size and whether it is on screen.
//! The viewer takes nothing of the page but its canvases.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{
    Event, HtmlCanvasElement, IntersectionObserver, IntersectionObserverEntry, KeyboardEvent,
    MouseEvent, PointerEvent, ResizeObserver, TouchEvent, WheelEvent,
};

use super::page::{with_page, Canvas};
use super::state::State;
use super::view::Pointer;
use super::wake;
use crate::input;
use crate::options::Wheel;

/// What listens to a canvas, until it is unmounted
pub struct Listeners {
    listener: Closure<dyn FnMut(Event)>,
    resize: ResizeObserver,
    visible: IntersectionObserver,
    _observers: [Closure<dyn FnMut(js_sys::Array)>; 2],
}

const EVENTS: [&str; 10] = [
    "pointerdown",
    "pointermove",
    "pointerup",
    "pointercancel",
    "pointerleave",
    "touchstart",
    "touchmove",
    "wheel",
    "keydown",
    "contextmenu",
];

impl Listeners {
    pub fn new(element: &HtmlCanvasElement, viewer: u32, view: u32) -> Result<Self, JsValue> {
        let listener = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            let heard = with_page(|page| {
                let is_mac = page.mac;
                let slot = page.slot(viewer)?;
                let state = &mut slot.state;
                let canvas = slot.canvases.iter_mut().find(|c| c.id == view)?;
                hear(canvas, state, &event, is_mac).then(|| slot.all_due())
            });
            if heard.flatten().is_some() {
                wake::soon();
            }
        });
        let options = web_sys::AddEventListenerOptions::new();
        // The scroll of the page is cancelled
        options.set_passive(false);
        for name in EVENTS {
            element.add_event_listener_with_callback_and_add_event_listener_options(
                name,
                listener.as_ref().unchecked_ref(),
                &options,
            )?;
        }
        let resized = Closure::<dyn FnMut(js_sys::Array)>::new(move |_| {
            due(viewer, view, None);
        });
        let shown = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            let last = entries.iter().last();
            let entry = last.and_then(|e| e.dyn_into::<IntersectionObserverEntry>().ok());
            if let Some(entry) = entry {
                due(viewer, view, Some(entry.is_intersecting()));
            }
        });
        let resize = ResizeObserver::new(resized.as_ref().unchecked_ref())?;
        resize.observe(element);
        let visible = IntersectionObserver::new(shown.as_ref().unchecked_ref())?;
        visible.observe(element);
        if !element.has_attribute("tabindex") {
            element.set_tab_index(0);
        }
        Ok(Listeners {
            listener,
            resize,
            visible,
            _observers: [resized, shown],
        })
    }

    /// Leaves the canvas as it was
    pub fn remove(&self, element: &HtmlCanvasElement) {
        let listener = self.listener.as_ref().unchecked_ref();
        for name in EVENTS {
            let _ = element.remove_event_listener_with_callback(name, listener);
        }
        self.resize.disconnect();
        self.visible.disconnect();
        let style = element.style();
        let _ = style.remove_property("touch-action");
        let _ = style.remove_property("cursor");
    }
}

/// A canvas drawn again: resized, or shown or hidden
fn due(viewer: u32, view: u32, visible: Option<bool>) {
    let shown = with_page(|page| {
        let canvas = page.slot(viewer)?.canvas(view)?;
        if let Some(visible) = visible {
            canvas.visible = visible;
        }
        canvas.due = true;
        Some(canvas.visible)
    });
    if shown.flatten() == Some(true) {
        wake::soon();
    }
}

/// Where the pointer is in the canvas, in points
fn place(canvas: &Canvas, event: &MouseEvent) -> [f32; 2] {
    let rect = canvas.element.get_bounding_client_rect();
    // As the browser gives them, in fractions of a point: web-sys rounds them to whole points,
    // two pixels on a Retina screen, and a slow drag then moved the map by jumps
    let exact = |name: &str, whole: i32| {
        let value = js_sys::Reflect::get(event, &name.into()).ok();
        let value = value.and_then(|value| value.as_f64());
        value.unwrap_or(f64::from(whole))
    };
    let x = exact("clientX", event.client_x()) - rect.left();
    let y = exact("clientY", event.client_y()) - rect.top();
    [x as f32, y as f32]
}

/// Whether something of it is to be drawn again, in this view or in the others
fn hear(canvas: &mut Canvas, state: &mut State, event: &Event, is_mac: bool) -> bool {
    let name = event.type_();
    // The menu of a right click, or of Ctrl and a click on a Mac, would end the drag that turns
    // the map. First, as browsers give it as a pointer's event.
    if name == "contextmenu" {
        event.prevent_default();
        return false;
    }
    if let Some(pointer) = event.dyn_ref::<PointerEvent>() {
        return point(canvas, state, &name, pointer);
    }
    if let Some(wheel) = event.dyn_ref::<WheelEvent>() {
        return turn(canvas, state, wheel, is_mac);
    }
    if let Some(key) = event.dyn_ref::<KeyboardEvent>() {
        return press(canvas, state, key);
    }
    if let Some(touch) = event.dyn_ref::<TouchEvent>() {
        // Two fingers are the view's, where one scrolls the page
        if touch.touches().length() > 1 && canvas.view.zooms() && touch.cancelable() {
            touch.prevent_default();
        }
    }
    false
}

fn press(canvas: &mut Canvas, state: &mut State, key: &KeyboardEvent) -> bool {
    let name = key.key();
    if name == "Escape" {
        return canvas.view.escape();
    }
    let command = key.ctrl_key() || key.meta_key();
    let shortcut = input::shortcut(&name, key.shift_key(), key.alt_key(), command);
    match shortcut {
        Some(shortcut) if state.settings.shortcuts => {
            // The page doesn't scroll under a viewer played with Space
            key.prevent_default();
            state.run(shortcut);
            true
        }
        _ => false,
    }
}

fn turn(canvas: &mut Canvas, state: &mut State, wheel: &WheelEvent, is_mac: bool) -> bool {
    let at = place(canvas, wheel);
    let is_held = wheel.ctrl_key() || wheel.meta_key();
    let mode = wheel.delta_mode();
    let by = [wheel.delta_x(), wheel.delta_y()].map(|by| input::points(by, mode));
    let zooms = canvas.options.wheel().takes(is_held);
    if canvas.view.wheel(state, at, by, (is_held, zooms)) {
        canvas.hint = None;
        wheel.prevent_default();
        return true;
    }
    // Left to the page, as the host asked: it scrolls, and the view tells how to zoom
    if !zooms && canvas.options.wheel() == Wheel::Modifier && state.session.flight().is_some() {
        let text = match is_mac {
            true => "Use Cmd + scroll to zoom",
            false => "Use Ctrl + scroll to zoom",
        };
        canvas.hint = Some((wake::now(), text));
        return true;
    }
    false
}

fn point(canvas: &mut Canvas, state: &mut State, name: &str, event: &PointerEvent) -> bool {
    if !canvas.view.zooms() {
        return false;
    }
    let is_moved = event.shift_key() || event.ctrl_key() || event.meta_key();
    let pointer = Pointer {
        id: event.pointer_id(),
        at: place(canvas, event),
        time: event.time_stamp(),
        is_touch: event.pointer_type() == "touch",
        turns: is_moved || event.buttons() > 1,
    };
    match name {
        "pointerdown" => {
            // It was heard
            canvas.hint = None;
            // A drag goes on out of the canvas. The browser gives it the focus by itself, for the
            // keys, without the ring of one reached by them
            let _ = canvas.element.set_pointer_capture(pointer.id);
            canvas.view.press(state, &pointer);
        }
        "pointermove" => {
            if let Some(cursor) = canvas.view.go(state, &canvas.options, &pointer) {
                canvas.point(cursor);
            }
        }
        "pointerup" | "pointercancel" => {
            let is_cancelled = name == "pointercancel";
            let options = &mut canvas.options;
            canvas.changed |= canvas.view.lift(state, options, &pointer, is_cancelled);
        }
        _ => canvas.view.leave(state),
    }
    true
}
