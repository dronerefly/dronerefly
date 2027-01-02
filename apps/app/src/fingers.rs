//! Two fingers on a touch screen, which only tells where each one is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use dronerefly_flight_drawing::hands::{Two, spread};
use nsh_core::prelude::*;
use nsh_core::{PinchEvent, PointerType, TouchEvent, TouchPhase};

/// Milliseconds after the first finger within which a second one makes a gesture of two: what the
/// first one did wasn't meant
const TOGETHER: f64 = 400.0;

/// Whether two fingers have the view: what one of them does is left aside until both are lifted
#[derive(Clone, Default)]
pub struct Fingers(Rc<Cell<bool>>);

impl Fingers {
    pub fn are_two(&self) -> bool {
        self.0.get()
    }

    /// Hears the pinches of a touchpad only: Safari tells of one too for two fingers on a touch
    /// screen, which are followed one by one
    pub fn on_touchpad(
        &self,
        pinch: impl Fn(&PinchEvent) + 'static,
    ) -> impl Fn(&PinchEvent) + 'static {
        let fingers = self.clone();
        move |event| {
            if !fingers.are_two() {
                pinch(event);
            }
        }
    }
}

/// What two fingers do, from where they went down
type Follows = Box<dyn FnMut(Two)>;

struct Gesture {
    ids: [u32; 2],
    follows: Follows,
}

/// Follows two fingers over `view`. `begin` is told where they went down, and whether both did
/// together; what it gives is told each of their moves.
pub fn two_fingers(
    view: View,
    fingers: &Fingers,
    begin: impl Fn(Two, bool) -> Follows + 'static,
) -> View {
    let held = fingers.0.clone();
    let gesture = RefCell::new(None::<Gesture>);
    let first = Cell::new(f64::NEG_INFINITY);
    view.on_touch(move |event: &TouchEvent| {
        let points: Vec<_> = event
            .points
            .iter()
            .filter(|point| point.pointer_type == PointerType::Touch)
            .map(|point| (point.id, [point.location.x.0, point.location.y.0], point))
            .collect();
        match event.phase {
            TouchPhase::Start => match points.as_slice() {
                [_] => first.set(event.timestamp),
                [(a, from, one), (b, to, other)] => {
                    held.set(true);
                    let at_once = one.changed && other.changed;
                    let together = at_once || event.timestamp - first.get() < TOGETHER;
                    *gesture.borrow_mut() = Some(Gesture {
                        ids: [*a, *b],
                        follows: begin([*from, *to], together),
                    });
                }
                _ => {}
            },
            TouchPhase::Move => {
                if let Some(gesture) = gesture.borrow_mut().as_mut() {
                    let at = gesture.ids.map(|id| {
                        let point = points.iter().find(|(other, ..)| *other == id);
                        point.map(|(_, at, _)| *at)
                    });
                    if let [Some(a), Some(b)] = at {
                        (gesture.follows)([a, b]);
                    }
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                *gesture.borrow_mut() = None;
                if points.iter().all(|(.., point)| point.changed) {
                    held.set(false);
                }
            }
        }
    })
}

/// Numbers the fingers of the page from zero up. Safari numbers them below it on an iPhone, and NSH
/// takes them all for finger 0: two of them are then one, which is never lifted.
#[cfg(target_arch = "wasm32")]
pub fn number_from_zero() {
    use js_sys::{Object, Reflect};
    use wasm_bindgen::prelude::*;

    let Some(window) = web_sys::window() else {
        return;
    };
    let number = JsValue::from("pointerId");
    let renamed = Closure::<dyn Fn(JsValue)>::new(move |event: JsValue| {
        let id = Reflect::get(&event, &number)
            .ok()
            .and_then(|id| id.as_f64());
        if let Some(id) = id.filter(|id| *id < 0.0) {
            let with = Object::new();
            // The same bits: two of them stay apart
            let id = JsValue::from(id as i64 as u32);
            drop(Reflect::set(&with, &"value".into(), &id));
            Object::define_property(event.unchecked_ref::<Object>(), &number, &with);
        }
    });
    // On their way down, before NSH hears them
    for name in ["pointerdown", "pointermove", "pointerup", "pointercancel"] {
        let heard = renamed.as_ref().unchecked_ref();
        drop(window.add_event_listener_with_callback_and_bool(name, heard, true));
    }
    renamed.forget();
}
