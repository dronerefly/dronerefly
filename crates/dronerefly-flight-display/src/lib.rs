//! How a flight is shown, whatever draws it: the units, the values as text, the charts with their
//! lines, their scales and their zones. It knows no UI framework: it says what to draw, a host
//! draws it.

pub mod analysis;
pub mod chart;
pub mod curves;
pub mod details;
pub mod events;
pub mod format;
pub mod hue;
pub mod map_value;
mod pyramid;
pub mod states;
pub mod step;
pub mod sticks;
pub mod table;
pub mod track;
pub mod units;
pub mod window;

pub use chart::{Chart, ChartOptions, LineSpec, LineStyle, Tone, ValueRange, Zone};
pub use curves::Curves;
pub use hue::{Hue, Shade};
pub use units::{Length, Speed, Units};
