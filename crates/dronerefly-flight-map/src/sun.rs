//! The sun over a flight.

use dronerefly_map::Sun;
use dronerefly_model::Flight;

/// Where the sun was over the flight at `playhead` seconds into it: at its takeoff, or its
/// home; none without its date or place
pub fn sun(flight: &Flight, playhead: f64) -> Option<Sun> {
    let start = flight.start?;
    let summary = &flight.summary;
    let [lat, lon] = summary.takeoff_position.or(summary.home_position)?;
    let unix = start.as_millisecond() as f64 / 1000.0 + playhead;
    Some(Sun::at(unix, lat, lon))
}
