//! What the user did on the view since the last frame, as its host read it from its own input:
//! the view moves its camera from this alone.

/// What a drag does
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    /// The first button alone: the land follows the pointer
    Pan,
    /// Another button, or the first with Shift, Ctrl or Cmd: the view turns and tilts
    Turn,
}

/// The user's moves on the view in a frame, and when
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Gestures {
    /// The time, in seconds
    pub now: f64,
    /// The time since the last frame, in seconds: a tenth at most
    pub dt: f32,
    /// A drag going on: what it does, and how far it went since the last frame, in points right
    /// and down
    pub drag: Option<(Drag, [f32; 2])>,
    /// Whether the pointer was put down, which stops a pan that goes on by itself
    pub pressed: bool,
    /// Whether a drag was let go
    pub released: bool,
    /// A step of the wheel or of a pinch: how many times farther the view goes, nearer under 1
    pub zoom: Option<f32>,
    /// How much two fingers turned the land since the last frame, in radians clockwise
    pub turn: Option<f32>,
    /// Where the pointer is over the view, in points from its top left corner
    pub pointer: Option<[f32; 2]>,
    /// Whether the view was clicked twice
    pub double_click: bool,
}
