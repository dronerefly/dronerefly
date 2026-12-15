//! What the user did on the map since the last frame, read from egui at one place: the map's
//! view moves its camera from this alone.

use dronerefly_map::{Drag, Gestures};
use egui::{PointerButton, Rect, Response, Ui};

/// The user's moves on the view in `rect`, whose clicks and drags are `response`'s
pub fn read(ui: &Ui, response: &Response, rect: Rect) -> Gestures {
    let (now, dt, modifier, scroll, pinch) = ui.input(|i| {
        (
            i.time,
            i.stable_dt.min(0.1),
            i.modifiers.shift || i.modifiers.ctrl || i.modifiers.command,
            i.smooth_scroll_delta.y,
            i.zoom_delta(),
        )
    });
    let by = |button| response.dragged_by(button);
    let drag = if by(PointerButton::Secondary) || by(PointerButton::Middle) {
        Some(Drag::Turn)
    } else if by(PointerButton::Primary) {
        Some(if modifier { Drag::Turn } else { Drag::Pan })
    } else {
        None
    };
    let delta = response.drag_delta();
    let factor = (-scroll * 0.002).exp() / pinch;
    Gestures {
        now,
        dt,
        drag: drag.map(|drag| (drag, [delta.x, delta.y])),
        released: response.drag_stopped(),
        zoom: (response.hovered() && factor != 1.0).then_some(factor),
        pointer: response
            .hover_pos()
            .map(|at| at - rect.min)
            .map(|at| [at.x, at.y]),
        double_click: response.double_clicked(),
    }
}
