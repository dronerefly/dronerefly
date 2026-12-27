use serde::{Deserialize, Serialize};

use crate::Bounds;

/// The most flights in view whose tracks a map is given
pub const MAX_TRACKS: usize = 200;

/// What is seen of a map
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapView {
    pub bounds: Bounds,
    /// 0 is the world 256 points wide, and each level doubles it
    pub zoom: f64,
}

/// The flights that fit, as a map shows them
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapFlights {
    /// The takeoffs in view, those that would cover each other at this zoom as one. Where they
    /// are depends on the zoom alone, never on what is in view.
    pub clusters: Vec<MapCluster>,
    /// The flights that took off in view, once they are [`MAX_TRACKS`] at most; else none
    pub flights: Vec<MapFlight>,
    /// Around the takeoffs of all the flights that fit, in view or not
    pub bounds: Option<Bounds>,
    /// How many flights that fit have no known takeoff
    pub without_position: u64,
}

/// Takeoffs near each other, or one alone
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapCluster {
    /// The middle of its takeoffs: latitude and longitude
    pub at: [f64; 2],
    pub flights: u64,
    /// Around its takeoffs: with it, [`crate::Query::bounds`] finds its flights
    pub bounds: Bounds,
    /// The flight, when it is alone
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapFlight {
    pub id: String,
    pub takeoff: [f64; 2],
    /// Its shape, an encoded polyline: see [`crate::track`]
    pub track: Option<String>,
    /// "#7dd3fc"
    pub color: Option<String>,
}
