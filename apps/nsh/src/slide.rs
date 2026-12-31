//! The list at the side of the window: it slides out of it and back, and its edge is pulled to make
//! it wider or narrower, down to closed.

use std::cell::Cell;
use std::rc::Rc;

use nsh_core::prelude::*;

use crate::look::ACCENT;
use crate::phone::is_phone;
use crate::settings::{ListWidth, settings};

/// Milliseconds to go from one end to the other
const TIME: f32 = 200.0;
/// How wide it is at first, in points
pub const WIDTH: u16 = 288;
/// Pulled under this, it closes
const SNAP: f32 = 90.0;
const LEAST: f32 = 140.0;
const WIDEST: f32 = 560.0;
/// What it leaves to the flight
const REST: f32 = 520.0;
/// What its edge is pulled by
const GRIP: f32 = 6.0;
/// Milliseconds between the two presses of a double click, at most
const DOUBLE_CLICK: f64 = 300.0;

fn within(width: f32) -> f32 {
    width.clamp(LEAST, (window().width.0 - REST).clamp(LEAST, WIDEST))
}

/// The width of the list while its edge is pulled: only what it ends at is kept
#[derive(Default)]
struct Pulled(Option<u16>);

fn pulled() -> Signal<Pulled> {
    untracked(global::<Pulled>)
}

pub fn width() -> f32 {
    if is_phone() {
        return window().width.0;
    }
    let now = pulled().with(|pulled| pulled.0);
    within(f32::from(
        now.unwrap_or_else(|| settings().list_width.get().0),
    ))
}

/// Goes to 1 while `is` holds and back to 0, at the pace of all that slides
pub fn share(is: impl Fn() -> bool + 'static) -> Signal<f32> {
    let end = move || if is() { 1.0_f32 } else { 0.0 };
    let gone = signal(untracked(&end));
    effect(move || {
        let to = end();
        let from = gone.get_untracked();
        if from == to {
            return;
        }
        let still = untracked(reduce_motion);
        // It ends with this effect, when it goes the other way before its end
        spawn(async move {
            if !still {
                let start = next_frame().await;
                loop {
                    let spent = next_frame().await.duration_since(start).as_secs_f32();
                    let t = spent * 1000.0 / TIME;
                    if t >= 1.0 {
                        break;
                    }
                    gone.set(from + (to - from) * eased(t));
                }
            }
            gone.set(to);
        });
    });
    gone
}

/// Slides `panel` behind the edge of the window when it isn't `open`, or as much as `left` tells.
/// What is beside takes the room as it is left: it is laid out at each frame, never stretched.
pub fn slide(open: Signal<bool>, left: Memo<f32>, panel: impl IntoElement) -> View {
    let opened = share(move || open.get());
    let shown = computed(move || opened.get() * (1.0 - left.get()));
    let inner = view()
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(move || px(width()))
        .child(panel);
    let clip = view()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .style_when(move || shown.get() == 0.0, |s| s.hidden())
        .child(inner);
    view()
        .flex_none()
        .w(move || px((width() * shown.get()).round()))
        .child(clip)
        .child(grip(open).style_when(move || left.get() > 0.0, |s| s.hidden()))
}

/// Slides a row of that height up behind what is over it, as much as `left` tells
pub fn slide_up(height: f32, left: impl Fn() -> f32 + Clone + 'static, row: View) -> View {
    let gone = left.clone();
    view()
        .flex_none()
        .h(move || px((height * (1.0 - left())).round()))
        .overflow_hidden()
        .style_when(move || gone() == 1.0, |s| s.hidden())
        .child(view().absolute().left_0().right_0().bottom_0().child(row))
}

/// Fast at first, slow at its end
fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The edge of the list: a drag sets its width, or closes it, and a double click gives it back the
/// width it had at first
fn grip(open: Signal<bool>) -> View {
    let (kept, pulled) = (settings().list_width, pulled());
    let from = Rc::new(Cell::new(0.0_f32));
    let start = from.clone();
    let pressed = Cell::new(f64::NEG_INFINITY);
    let held = signal(false);
    let end = move || {
        let to = pulled.with_untracked(|pulled| pulled.0);
        batch(|| {
            held.set(false);
            pulled.set(Pulled(None));
            // Closed, it opens again as wide as it was
            if let (Some(width), true) = (to, open.get_untracked()) {
                kept.set(ListWidth(width));
            }
        });
    };
    let line = view()
        .w(px(2.0))
        .h_full()
        .group_hover(|s| s.bg(ACCENT))
        .style_when(move || held.get(), |s| s.bg(ACCENT));
    view()
        .test_id("list-edge")
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .justify_end()
        .w(px(GRIP))
        .flex_row()
        .group()
        .cursor(Cursor::ColResize)
        // It stays under the pointer when the panel closes, to open it again
        .style_when(move || !open.get() && !held.get(), |s| s.hidden())
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            held.set(true);
            start.set(untracked(width));
            let last = pressed.replace(event.timestamp);
            if event.timestamp - last < DOUBLE_CLICK {
                kept.set(ListWidth::default());
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = event.gesture.delta.x.0;
            if by == 0.0 && pulled.with_untracked(|pulled| pulled.0.is_none()) {
                return;
            }
            let to = from.get() + by;
            let opens = to >= SNAP;
            batch(|| {
                if opens {
                    let width = untracked(|| within(to)).round() as u16;
                    pulled.set(Pulled(Some(width)));
                }
                if open.get_untracked() != opens {
                    open.set(opens);
                }
            });
        })
        .on_responder_release(move |_: &ResponderEvent| end())
        .on_responder_terminate(move |_: &ResponderEvent| end())
        .child(line)
}
