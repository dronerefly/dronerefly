use dronerefly_map::cluster::{clusters, radius};
use dronerefly_map::geo::{mercator, mercator_inverse};
use serde::{Deserialize, Serialize};

use crate::{Bounds, LibraryError};

/// Points between two markers, for neither to cover the other
const APART: f32 = 64.0;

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

/// Whether a takeoff is a place: some logs tell 0° north and 0° east when they have no position, and
/// nobody takes off there
pub fn somewhere([lat, lon]: [f64; 2]) -> bool {
    lat.abs() >= 1e-3 || lon.abs() >= 1e-3
}

/// The takeoffs of all the flights that fit, to be seen on a map. The clusters are those of all of
/// them, then those in view: they stay where they are as the view moves.
pub struct Placed {
    view: MapView,
    /// Those that have one: which flight of those that fit, and where
    places: Vec<(usize, [f64; 2])>,
    without_position: u64,
}

impl Placed {
    /// Always in the same order: the same flights make the same clusters
    pub fn of(takeoffs: impl Iterator<Item = Option<[f64; 2]>>, view: MapView) -> Placed {
        let (mut places, mut without_position) = (Vec::new(), 0);
        for (flight, takeoff) in takeoffs.enumerate() {
            match takeoff.filter(|takeoff| somewhere(*takeoff)) {
                Some(takeoff) => places.push((flight, takeoff)),
                None => without_position += 1,
            }
        }
        Placed {
            view,
            places,
            without_position,
        }
    }

    /// What the map shows, given what tells the id of a flight, and what tells the flight
    pub fn shown(
        self,
        mut id: impl FnMut(usize) -> Result<String, LibraryError>,
        mut flight: impl FnMut(usize, [f64; 2]) -> Result<MapFlight, LibraryError>,
    ) -> Result<MapFlights, LibraryError> {
        let Placed { view, places, .. } = self;
        let around = |places: &mut dyn Iterator<Item = &(usize, [f64; 2])>| {
            Bounds::around(&places.map(|(_, at)| *at).collect::<Vec<_>>())
        };
        let world = places.iter().map(|(_, [lat, lon])| mercator(*lat, *lon));
        let world: Vec<[f64; 2]> = world.map(<[f64; 2]>::from).collect();
        let world_per_point = 1.0 / (256.0 * view.zoom.clamp(0.0, 30.0).exp2());
        let mut shown = Vec::new();
        for cluster in clusters(&world, radius(world_per_point, APART)) {
            let [x, y] = cluster.at;
            let at = <[f64; 2]>::from(mercator_inverse(x, y));
            if !view.bounds.contains(at) {
                continue;
            }
            let (at, alone) = match cluster.members[..] {
                [one] => (places[one].1, Some(id(places[one].0)?)),
                _ => (at, None),
            };
            let bounds = around(&mut cluster.members.iter().map(|at| &places[*at]));
            shown.extend(bounds.map(|bounds| MapCluster {
                at,
                flights: cluster.members.len() as u64,
                bounds,
                id: alone,
            }));
        }

        let seen = places.iter().filter(|(_, at)| view.bounds.contains(*at));
        let seen: Vec<_> = seen.take(MAX_TRACKS + 1).collect();
        let mut flights = Vec::new();
        if seen.len() <= MAX_TRACKS {
            for (which, at) in seen {
                flights.push(flight(*which, *at)?);
            }
        }
        Ok(MapFlights {
            clusters: shown,
            flights,
            bounds: around(&mut places.iter()),
            without_position: self.without_position,
        })
    }
}
