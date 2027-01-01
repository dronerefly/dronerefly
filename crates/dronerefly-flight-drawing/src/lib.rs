//! The views of a flight as drawing orders, and what the pointer does in them. A host carries the
//! orders out on its canvas and passes on its events: all the rest is here, the same everywhere.

use dronerefly_model::Channel;
use dronerefly_session::Channels;

pub mod attitude;
pub mod chart;
pub mod hands;
pub mod legend;
pub mod map;
pub mod over;
pub mod paint;
pub mod proximity;
pub mod states;
pub mod sticks;
pub mod thrust;
pub mod time;

/// The value of a channel, where the log has one
pub fn value_at(channels: Channels<'_>, channel: Channel, t: f64) -> Option<f64> {
    channels.value_at(channel, t).filter(|v| v.is_finite())
}
