//! How a flight is shown, whatever draws it: the units, the values as text, the charts with their
//! lines, their scales and their zones. It knows no UI framework: it says what to draw, a host
//! draws it.

pub mod chart;
pub mod curves;
pub mod format;
pub mod hue;
mod pyramid;
pub mod states;
pub mod units;
pub mod window;

pub use chart::{Chart, ChartOptions, LineSpec, LineStyle, Tone, ValueRange, Zone};
pub use curves::Curves;
pub use hue::{Hue, Shade};
pub use units::Units;
