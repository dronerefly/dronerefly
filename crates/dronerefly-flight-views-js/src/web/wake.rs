//! When the next frame is drawn: on the screen's next frame for what is due now, after a delay
//! for what egui asked later, never with nothing to draw.
//!
//! egui asks for its repaints while it runs a view, the page then borrowed: what is asked is kept
//! here, apart from the page.

use std::cell::RefCell;

use egui::ViewportId;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// A frame asked this close is drawn on the next frame of the screen, in milliseconds
const NOW: f64 = 2.0;

#[derive(Default)]
struct Wakes {
    /// What each viewport asked for, by when, in milliseconds of `performance.now()`
    asked: Vec<(ViewportId, f64)>,
    /// Whether the screen's next frame is asked for
    frame: bool,
    /// The timer asked for the first delay, and when it ends
    timer: Option<(i32, f64)>,
    /// What runs a frame: set once by the page
    draw: Option<Closure<dyn FnMut()>>,
    timeout: Option<Closure<dyn FnMut()>>,
}

thread_local! {
    static WAKES: RefCell<Wakes> = RefCell::default();
}

pub fn now() -> f64 {
    let window = web_sys::window().expect("a window");
    window.performance().map_or(0.0, |p| p.now())
}

/// Gives what draws a frame: once
pub fn install(draw: impl FnMut() + 'static) {
    let timeout = Closure::<dyn FnMut()>::new(|| {
        WAKES.with_borrow_mut(|wakes| wakes.timer = None);
        frame();
    });
    WAKES.with_borrow_mut(|wakes| {
        wakes.draw = Some(Closure::new(draw));
        wakes.timeout = Some(timeout);
    });
}

/// A frame for this viewport in `delay` milliseconds
pub fn ask(viewport: ViewportId, delay: f64) {
    let at = now() + delay;
    WAKES.with_borrow_mut(
        |wakes| match wakes.asked.iter_mut().find(|(id, _)| *id == viewport) {
            Some((_, when)) => *when = when.min(at),
            None => wakes.asked.push((viewport, at)),
        },
    );
    plan();
}

/// A frame as soon as the screen draws, for what isn't of a viewport: input, a resize
pub fn soon() {
    frame();
}

/// The viewports due in the frame starting at `now`, taken out
pub fn due(now: f64) -> Vec<ViewportId> {
    WAKES.with_borrow_mut(|wakes| {
        let (due, later) = wakes.asked.drain(..).partition(|(_, at)| *at <= now + NOW);
        wakes.asked = later;
        wakes.frame = false;
        due.into_iter().map(|(id, _)| id).collect()
    })
}

/// Asks the screen's next frame, or a timer for the first of what is asked later
pub fn plan() {
    let first = WAKES.with_borrow(|wakes| wakes.asked.iter().map(|(_, at)| *at).reduce(f64::min));
    let Some(first) = first else { return };
    let now = now();
    if first <= now + NOW {
        frame();
        return;
    }
    WAKES.with_borrow_mut(|wakes| {
        if wakes.frame || wakes.timer.is_some_and(|(_, at)| at <= first) {
            return;
        }
        let window = web_sys::window().expect("a window");
        if let Some((timer, _)) = wakes.timer.take() {
            window.clear_timeout_with_handle(timer);
        }
        let Some(timeout) = &wakes.timeout else {
            return;
        };
        let callback = timeout.as_ref().unchecked_ref();
        let delay = (first - now).ceil() as i32;
        if let Ok(timer) =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(callback, delay)
        {
            wakes.timer = Some((timer, first));
        }
    });
}

fn frame() {
    WAKES.with_borrow_mut(|wakes| {
        if wakes.frame {
            return;
        }
        let Some(draw) = &wakes.draw else { return };
        let window = web_sys::window().expect("a window");
        if window
            .request_animation_frame(draw.as_ref().unchecked_ref())
            .is_ok()
        {
            wakes.frame = true;
        }
    });
}
