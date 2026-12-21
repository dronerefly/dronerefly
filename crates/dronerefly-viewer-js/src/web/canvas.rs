//! The input of a canvas: its pointer, wheel, keys and focus as egui's events, its size and
//! whether it is on screen. The viewer takes nothing of the page but its canvases.

use egui::{Event, Modifiers, PointerButton, Pos2, TouchDeviceId, TouchId, TouchPhase};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, IntersectionObserver, MouseEvent, ResizeObserver};

use super::page::{with_page, Canvas};
use super::wake;
use crate::input;
use crate::options::Wheel;

type Listener = Closure<dyn FnMut(web_sys::Event)>;

/// What listens to a canvas, until it is unmounted
pub struct Listeners {
    events: Vec<(&'static str, Listener)>,
    resize: ResizeObserver,
    visible: IntersectionObserver,
    _observers: [Closure<dyn FnMut(js_sys::Array)>; 2],
}

/// What a canvas listens to
const EVENTS: [&str; 13] = [
    "pointerdown",
    "pointermove",
    "pointerup",
    "pointercancel",
    "pointerleave",
    "wheel",
    "keydown",
    "keyup",
    "paste",
    "copy",
    "focus",
    "blur",
    "contextmenu",
];

impl Listeners {
    pub fn new(element: &HtmlCanvasElement, viewer: u32, view: u32) -> Result<Self, JsValue> {
        let mut events = Vec::new();
        for name in EVENTS {
            let listener = Listener::new(move |event: web_sys::Event| {
                let handled = with_page(|page| {
                    let mac = page.mac;
                    let canvas = page.canvas(viewer, view)?;
                    handle(canvas, name, &event, mac);
                    canvas.due = true;
                    Some(())
                });
                if handled.flatten().is_some() {
                    wake::soon();
                }
            });
            let options = web_sys::AddEventListenerOptions::new();
            // The wheel's scroll of the page is cancelled
            options.set_passive(false);
            element.add_event_listener_with_callback_and_add_event_listener_options(
                name,
                listener.as_ref().unchecked_ref(),
                &options,
            )?;
            events.push((name, listener));
        }
        let resized = Closure::<dyn FnMut(js_sys::Array)>::new(move |_| {
            due(viewer, view, None);
        });
        let shown = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            let last = entries.iter().last();
            let entry = last.and_then(|e| e.dyn_into::<web_sys::IntersectionObserverEntry>().ok());
            if let Some(entry) = entry {
                due(viewer, view, Some(entry.is_intersecting()));
            }
        });
        let resize = ResizeObserver::new(resized.as_ref().unchecked_ref())?;
        resize.observe(element);
        let visible = IntersectionObserver::new(shown.as_ref().unchecked_ref())?;
        visible.observe(element);
        let style = element.style();
        // The fingers move the views, not the page
        style.set_property("touch-action", "none")?;
        if !element.has_attribute("tabindex") {
            element.set_tab_index(0);
        }
        Ok(Listeners {
            events,
            resize,
            visible,
            _observers: [resized, shown],
        })
    }

    /// Leaves the canvas as it was
    pub fn remove(&self, element: &HtmlCanvasElement) {
        for (name, listener) in &self.events {
            let _ = element
                .remove_event_listener_with_callback(name, listener.as_ref().unchecked_ref());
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
        let canvas = page.canvas(viewer, view)?;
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

/// Tells egui the modifiers held, when they change
fn hold(canvas: &mut Canvas, modifiers: Modifiers) {
    if canvas.input.modifiers != modifiers {
        canvas.input.modifiers = modifiers;
        canvas.input.events.push(Event::ModifiersChanged(modifiers));
    }
}

fn modifiers(event: &MouseEvent, mac: bool) -> Modifiers {
    input::modifiers(
        event.alt_key(),
        event.ctrl_key(),
        event.shift_key(),
        event.meta_key(),
        mac,
    )
}

/// Where the pointer is in the canvas, in points
fn position(canvas: &Canvas, event: &MouseEvent) -> Pos2 {
    let rect = canvas.element.get_bounding_client_rect();
    // As the browser gives them, in fractions of a point: web-sys rounds them to whole points,
    // two pixels on a Retina screen, and a slow drag then moved the map by jumps
    let exact = |name: &str, whole: i32| {
        js_sys::Reflect::get(event, &name.into())
            .ok()
            .and_then(|value| value.as_f64())
            .unwrap_or(f64::from(whole))
    };
    let x = exact("clientX", event.client_x()) - rect.left();
    let y = exact("clientY", event.client_y()) - rect.top();
    Pos2::new(x as f32, y as f32)
}

/// An event of the browser as egui's
fn handle(canvas: &mut Canvas, name: &str, event: &web_sys::Event, mac: bool) {
    // The menu of a right click, or of Ctrl and a click on a Mac, would end the drag that turns
    // the map. First, as browsers give it as a pointer's event.
    if name == "contextmenu" {
        event.prevent_default();
        return;
    }
    if let Some(pointer) = event.dyn_ref::<web_sys::PointerEvent>() {
        return handle_pointer(canvas, name, pointer, mac);
    }
    if let Some(wheel) = event.dyn_ref::<web_sys::WheelEvent>() {
        let Some(unit) = input::wheel_unit(wheel.delta_mode()) else {
            return;
        };
        // Left to the page, as the host asked: it scrolls, and the view tells how to zoom
        if !canvas.wheel.takes(wheel.ctrl_key() || wheel.meta_key()) {
            if canvas.wheel == Wheel::Modifier {
                let text = if mac {
                    "Use Cmd + scroll to zoom"
                } else {
                    "Use Ctrl + scroll to zoom"
                };
                canvas.zoom_hint = Some((wake::now(), text));
            }
            return;
        }
        canvas.zoom_hint = None;
        let modifiers = modifiers(wheel, mac);
        let (dx, dy) = (wheel.delta_x() as f32, wheel.delta_y() as f32);
        let event = if wheel.ctrl_key() && !canvas.input.modifiers.ctrl {
            // A pinch on a trackpad: the browser says Ctrl is down, but it isn't
            Event::Zoom(input::pinch(dy))
        } else {
            Event::MouseWheel {
                unit,
                delta: -egui::vec2(dx, dy),
                modifiers,
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            }
        };
        canvas.input.events.push(event);
        wheel.prevent_default();
        return;
    }
    if let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() {
        let modifiers = input::modifiers(
            key.alt_key(),
            key.ctrl_key(),
            key.shift_key(),
            key.meta_key(),
            mac,
        );
        hold(canvas, modifiers);
        let name_of_key = key.key();
        let pressed = name == "keydown";
        if let Some(egui_key) = input::key(&name_of_key) {
            canvas.input.events.push(Event::Key {
                key: egui_key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            });
            if input::taken(egui_key) && !modifiers.command {
                key.prevent_default();
            }
        }
        if pressed {
            if let Some(text) = input::text(&name_of_key, modifiers) {
                canvas.input.events.push(Event::Text(text.to_owned()));
            }
        }
        return;
    }
    match name {
        "paste" => {
            let clipboard = event.dyn_ref::<web_sys::ClipboardEvent>();
            let data = clipboard.and_then(|e| e.clipboard_data());
            if let Some(text) = data.and_then(|data| data.get_data("text").ok()) {
                canvas.input.events.push(Event::Paste(text));
                event.prevent_default();
            }
        }
        "copy" => canvas.input.events.push(Event::Copy),
        "focus" => canvas.input.events.push(Event::WindowFocused(true)),
        "blur" => {
            hold(canvas, Modifiers::NONE);
            canvas.input.events.push(Event::WindowFocused(false));
        }
        _ => {}
    }
}

fn handle_pointer(canvas: &mut Canvas, name: &str, event: &web_sys::PointerEvent, mac: bool) {
    let pos = position(canvas, event);
    let modifiers = modifiers(event, mac);
    hold(canvas, modifiers);
    let touch = event.pointer_type() == "touch";
    // The hint of the zoom gone at once as the map is touched: it was heard
    if name == "pointerdown" {
        canvas.zoom_hint = None;
    }
    let events = &mut canvas.input.events;
    if touch {
        let phase = match name {
            "pointerdown" => Some(TouchPhase::Start),
            "pointermove" => Some(TouchPhase::Move),
            "pointerup" => Some(TouchPhase::End),
            "pointercancel" => Some(TouchPhase::Cancel),
            _ => None,
        };
        if let Some(phase) = phase {
            events.push(Event::Touch {
                device_id: TouchDeviceId(0),
                id: TouchId(event.pointer_id() as u64),
                phase,
                pos,
                force: Some(event.pressure()),
            });
        }
        // The fingers after the first pinch and turn, they don't point
        if !event.is_primary() {
            return;
        }
    }
    match name {
        "pointerdown" => {
            let button = input::button(event.button()).unwrap_or(PointerButton::Primary);
            events.push(Event::PointerMoved(pos));
            events.push(Event::PointerButton {
                pos,
                button,
                pressed: true,
                modifiers,
            });
            // A drag goes on out of the canvas, and the keys come to it
            let _ = canvas.element.set_pointer_capture(event.pointer_id());
            let _ = canvas.element.focus();
            event.prevent_default();
        }
        "pointermove" => events.push(Event::PointerMoved(pos)),
        "pointerup" => {
            let button = input::button(event.button()).unwrap_or(PointerButton::Primary);
            events.push(Event::PointerButton {
                pos,
                button,
                pressed: false,
                modifiers,
            });
            if touch {
                events.push(Event::PointerGone);
            }
        }
        "pointercancel" | "pointerleave" => events.push(Event::PointerGone),
        _ => {}
    }
}
