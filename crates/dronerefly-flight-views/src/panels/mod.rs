//! The panels, what a view shows of the flight. A panel reads the session and asks for commands;
//! it never changes the session itself nor talks to another panel.

use dronerefly_model::{Angle, Channel, FlightLog};

use crate::theme;
use crate::ui::icons::Icon;

pub(crate) mod attitude;
pub mod charts;
pub(crate) mod details;
#[cfg(test)]
mod drawings;
pub(crate) mod events;
pub mod frames;
pub use events::kind_label as event_label;
pub use events::text as event_text;
pub mod analyser;
pub mod map;
pub(crate) mod proximity;
mod pyramid;
pub(crate) mod scene;
pub(crate) mod snapshots;
mod states;
pub(crate) mod sticks;
pub(crate) mod tuning;
mod view;
pub use view::{View, ViewId};

/// A panel. Saved by its id (`map`, `chart_height`), never by its place in the enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Pane {
    Map,
    Chart(charts::Chart),
    Attitude,
    Sticks,
    /// The obstacles around the aircraft, from above
    Proximity,
    Events,
    /// The images the log holds
    Snapshots,
    Details,
    /// The batteries' sections of the details, beside their charts
    BatteryDetails,
    /// The frames of the log as a table
    Frames,
    /// The frequencies of any channel, as Blackbox Explorer's analyser shows them
    Analyser,
    /// How the gyro answers a step of its setpoint, on each axis
    StepResponse,
    /// Saved by a newer version, or no longer there: for the host to drop
    Unknown,
}

impl Pane {
    pub fn title(self) -> &'static str {
        match self {
            Pane::Map => "Map",
            Pane::Chart(chart) => chart.title(),
            Pane::Attitude => "Attitude",
            Pane::Sticks => "Sticks",
            Pane::Proximity => "Proximity",
            Pane::Events => "Events",
            Pane::Snapshots => "Snapshots",
            Pane::Details => "Details",
            Pane::BatteryDetails => "Battery details",
            Pane::Frames => "Frames",
            Pane::Analyser => "Spectrum analyzer",
            Pane::StepResponse => "Step response",
            Pane::Unknown => "Unknown",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Pane::Map => Icon::Map,
            Pane::Chart(charts::Chart::States) => Icon::Lanes,
            Pane::Chart(_) => Icon::Chart,
            Pane::Attitude => Icon::Aircraft,
            Pane::Sticks => Icon::Sticks,
            Pane::Proximity => Icon::Proximity,
            Pane::Events => Icon::List,
            Pane::Snapshots => Icon::Image,
            Pane::Details => Icon::Info,
            Pane::BatteryDetails => Icon::Battery,
            Pane::Frames => Icon::Table,
            Pane::Analyser | Pane::StepResponse => Icon::Chart,
            Pane::Unknown => Icon::Warning,
        }
    }

    /// The id it is saved by
    pub fn id(self) -> String {
        match self {
            Pane::Map => "map".into(),
            Pane::Chart(chart) => format!("chart_{}", chart.id()),
            Pane::Attitude => "attitude".into(),
            Pane::Sticks => "sticks".into(),
            Pane::Proximity => "proximity".into(),
            Pane::Events => "events".into(),
            Pane::Snapshots => "snapshots".into(),
            Pane::Details => "details".into(),
            Pane::BatteryDetails => "battery_details".into(),
            Pane::Frames => "frames".into(),
            Pane::Analyser => "analyser".into(),
            Pane::StepResponse => "step_response".into(),
            Pane::Unknown => "unknown".into(),
        }
    }

    /// Whether the flight has something to show in it: the catalog shows the others disabled
    pub fn has_data(self, flight: Option<&FlightLog>) -> bool {
        match (self, flight) {
            (Pane::Chart(chart), Some(flight)) => chart.has_data(flight),
            (Pane::Sticks, Some(flight)) => sticks::has_sticks(flight),
            (Pane::Proximity, Some(flight)) => proximity::has_obstacles(flight),
            (Pane::Map, Some(flight)) => has_positions(flight),
            (Pane::Snapshots, Some(flight)) => !flight.media().is_empty(),
            (Pane::Attitude, Some(flight)) => [Angle::Roll, Angle::Pitch]
                .into_iter()
                .any(|angle| flight.has(Channel::Attitude(angle))),
            (Pane::StepResponse, Some(flight)) => tuning::has_data(flight),
            _ => true,
        }
    }
}

/// Whether the flight has a position somewhere: a map without one shows nothing of it
fn has_positions(flight: &FlightLog) -> bool {
    flight
        .series(Channel::Latitude)
        .is_some_and(|latitudes| latitudes.iter().any(|v| v.is_finite() && v != 0.0))
}

impl From<String> for Pane {
    fn from(id: String) -> Self {
        let others = [
            Pane::Map,
            Pane::Attitude,
            Pane::Sticks,
            Pane::Proximity,
            Pane::Events,
            Pane::Snapshots,
            Pane::Details,
            Pane::BatteryDetails,
            Pane::Frames,
            Pane::Analyser,
            Pane::StepResponse,
        ];
        others
            .into_iter()
            .chain(charts::Chart::all().map(Pane::Chart))
            .find(|pane| pane.id() == id)
            .unwrap_or(Pane::Unknown)
    }
}

impl From<Pane> for String {
    fn from(pane: Pane) -> Self {
        pane.id()
    }
}

/// The color of the panels' tab bar, lighter than a wash: the open tab, of the content's color,
/// stands out just enough. The open tab has it too, to flow into the bar
pub fn bar_color() -> egui::Color32 {
    theme::over(theme::wash().gamma_multiply(0.6), theme::bg())
}

/// Why a panel of a host's catalog, or a switch of the map's layers, is disabled
pub const NO_DATA: &str = "No data in this flight";

/// Points between a panel's edges and its content: inside what scrolls, for a list
pub const PANEL_MARGIN: i8 = 12;
