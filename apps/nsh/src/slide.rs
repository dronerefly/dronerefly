//! The panels at the sides of the window: they slide out of it and back, and their edge is pulled
//! to make them wider or narrower, down to closed.

use std::cell::Cell;
use std::rc::Rc;

use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::look::ACCENT;
use crate::settings::settings;

/// Milliseconds to go from one end to the other
const TIME: f32 = 200.0;
/// Pulled under this, a panel closes
const SNAP: f32 = 90.0;
const WIDEST: f32 = 560.0;
/// What the panels leave to the flight between them
const REST: f32 = 520.0;
/// What its edge is pulled by
const GRIP: f32 = 6.0;
/// Milliseconds between the two presses of a double click, at most
const DOUBLE_CLICK: f64 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Of the flights listed
    Left,
    /// Of what is told about one
    Right,
}

/// How wide the panels are, in points
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widths {
    pub left: u16,
    pub right: u16,
}

impl Default for Widths {
    fn default() -> Widths {
        Widths {
            left: 288,
            right: 336,
        }
    }
}

impl Edge {
    fn of(self, widths: Widths) -> u16 {
        match self {
            Edge::Left => widths.left,
            Edge::Right => widths.right,
        }
    }

    fn set(self, widths: &mut Widths, width: u16) {
        match self {
            Edge::Left => widths.left = width,
            Edge::Right => widths.right = width,
        }
    }

    const fn least(self) -> f32 {
        match self {
            Edge::Left => 140.0,
            Edge::Right => 180.0,
        }
    }

    fn within(self, width: f32) -> f32 {
        let most = (window().width.0 - REST).clamp(self.least(), WIDEST);
        width.clamp(self.least(), most)
    }
}

/// The width of a panel while its edge is pulled: only what it ends at is kept
#[derive(Default)]
struct Pulled(Option<(Edge, u16)>);

fn pulled() -> Signal<Pulled> {
    untracked(global::<Pulled>)
}

pub fn width(edge: Edge) -> f32 {
    let now = pulled().with(|pulled| pulled.0.filter(|(of, _)| *of == edge));
    let width = now.map_or_else(|| edge.of(settings().widths.get()), |(_, width)| width);
    edge.within(f32::from(width))
}

/// A panel that slides behind its edge of the window when it isn't `open`, or has nothing to say.
/// What is beside takes the room as it is left: it is laid out at each frame, never stretched.
pub fn slide(
    edge: Edge,
    open: Signal<bool>,
    says: impl Fn() -> bool + 'static,
    panel: impl IntoElement,
) -> View {
    let shows = computed(move || open.get() && says());
    let share = |shown: bool| if shown { 1.0_f32 } else { 0.0 };
    let shown = signal(untracked(|| share(shows.get())));
    effect(move || {
        let to = share(shows.get());
        let from = shown.get_untracked();
        if from == to {
            return;
        }
        let still = untracked(reduce_motion);
        // It ends with this effect, when it goes the other way before its end
        spawn(async move {
            if !still {
                let start = next_frame().await;
                loop {
                    let gone = next_frame().await.duration_since(start).as_secs_f32();
                    let t = gone * 1000.0 / TIME;
                    if t >= 1.0 {
                        break;
                    }
                    shown.set(from + (to - from) * eased(t));
                }
            }
            shown.set(to);
        });
    });
    let inner = view()
        .absolute()
        .top_0()
        .bottom_0()
        .w(move || px(width(edge)))
        .child(panel);
    let clip = view()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .style_when(move || shown.get() == 0.0, |s| s.hidden())
        .child(match edge {
            Edge::Left => inner.right_0(),
            Edge::Right => inner.left_0(),
        });
    view()
        .flex_none()
        .w(move || px((width(edge) * shown.get()).round()))
        .child(clip)
        .child(grip(edge, open, shows))
}

/// Fast at first, slow at its end
fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The edge of a panel: a drag sets its width, or closes it, and a double click gives it back the
/// width it had at first
fn grip(edge: Edge, open: Signal<bool>, shows: Memo<bool>) -> View {
    let (kept, pulled) = (settings().widths, pulled());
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
            if let (Some((_, width)), true) = (to, open.get_untracked()) {
                kept.update(|widths| edge.set(widths, width));
            }
        });
    };
    let line = view()
        .w(px(2.0))
        .h_full()
        .group_hover(|s| s.bg(ACCENT))
        .style_when(move || held.get(), |s| s.bg(ACCENT));
    let grip = view()
        .test_id(match edge {
            Edge::Left => "list-edge",
            Edge::Right => "info-edge",
        })
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(GRIP))
        .flex_row()
        .group()
        .cursor(Cursor::ColResize)
        // It stays under the pointer when the panel closes, to open it again
        .style_when(move || !shows.get() && !held.get(), |s| s.hidden())
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            held.set(true);
            start.set(untracked(|| width(edge)));
            let last = pressed.replace(event.timestamp);
            if event.timestamp - last < DOUBLE_CLICK {
                let first = edge.of(Widths::default());
                kept.update(|widths| edge.set(widths, first));
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = event.gesture.delta.x.0;
            if by == 0.0 && pulled.with_untracked(|pulled| pulled.0.is_none()) {
                return;
            }
            let to = match edge {
                Edge::Left => from.get() + by,
                Edge::Right => from.get() - by,
            };
            let opens = to >= SNAP;
            batch(|| {
                if opens {
                    let width = untracked(|| edge.within(to)).round() as u16;
                    pulled.set(Pulled(Some((edge, width))));
                }
                if open.get_untracked() != opens {
                    open.set(opens);
                }
            });
        })
        .on_responder_release(move |_: &ResponderEvent| end())
        .on_responder_terminate(move |_: &ResponderEvent| end())
        .child(line);
    match edge {
        Edge::Left => grip.right_0().justify_end(),
        Edge::Right => grip.left_0(),
    }
}
