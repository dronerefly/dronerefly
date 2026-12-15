//! What the user did on the map since the last frame, read from egui at one place: the scene
//! moves its camera from this alone.

use egui::{PointerButton, Rect, Response, Ui};

/// What a drag does
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    /// The first button alone: the land follows the pointer
    Pan,
    /// Another button, or the first with Shift, Ctrl or Cmd: the view turns and tilts
    Turn,
}

/// The user's moves on the view in a frame, and when
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gestures {
    /// The time, in seconds
    pub now: f64,
    /// The time since the last frame, in seconds: a tenth at most
    pub dt: f32,
    /// A drag going on: what it does, and how far it went since the last frame, in points right
    /// and down
    pub drag: Option<(Drag, [f32; 2])>,
    /// Whether a drag was let go
    pub released: bool,
    /// A step of the wheel or of a pinch: how many times farther the view goes, nearer under 1
    pub zoom: Option<f32>,
    /// Where the pointer is over the view, in points from its top left corner
    pub pointer: Option<[f32; 2]>,
    /// Whether the view was clicked twice
    pub double_click: bool,
}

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
