//! The flights on a map, by the filters of the list. The clusters are those of all the flights that
//! fit, then those in view: they stay where they are as the view moves.

use dronerefly_map::cluster::{clusters, radius};
use dronerefly_map::geo::{mercator, mercator_inverse};
use rusqlite::{params_from_iter, Connection};

use super::list::{Condition, FROM};
use super::{rows, sql, Result};
use crate::{Bounds, MapCluster, MapFlight, MapFlights, MapView, Query, MAX_TRACKS};

/// Points between two markers, for neither to cover the other
const APART: f32 = 64.0;

pub fn map(db: &Connection, query: &Query, view: MapView) -> Result<MapFlights> {
    let c = Condition::of(query);
    // Always in the same order: the same flights make the same clusters
    let all = format!(
        "SELECT f.key, r.latitude, r.longitude FROM {FROM} WHERE {} ORDER BY f.key",
        c.sql
    );
    type Place = (i64, Option<f64>, Option<f64>);
    let all: Vec<Place> = rows(db, &all, params_from_iter(c.values), |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    // Some logs tell 0° north and 0° east when they have no position: nobody takes off there
    let nowhere = |[lat, lon]: &[f64; 2]| lat.abs() < 1e-3 && lon.abs() < 1e-3;
    let known = |(key, lat, lon): &Place| {
        let place = Some([(*lat)?, (*lon)?]).filter(|place| !nowhere(place))?;
        Some((*key, place))
    };
    let (keys, places): (Vec<i64>, Vec<[f64; 2]>) = all.iter().filter_map(known).unzip();

    let world: Vec<[f64; 2]> = (places.iter())
        .map(|[lat, lon]| mercator(*lat, *lon).into())
        .collect();
    let world_per_point = 1.0 / (256.0 * view.zoom.clamp(0.0, 30.0).exp2());
    let mut id = db
        .prepare_cached("SELECT id FROM flights WHERE key = ?1")
        .map_err(sql)?;
    let mut shown = Vec::new();
    for cluster in clusters(&world, radius(world_per_point, APART)) {
        let [x, y] = cluster.at;
        let at = <[f64; 2]>::from(mercator_inverse(x, y));
        if !view.bounds.contains(at) {
            continue;
        }
        let members: Vec<[f64; 2]> = cluster.members.iter().map(|at| places[*at]).collect();
        let (at, alone) = match cluster.members[..] {
            [one] => {
                let id = id.query_row([keys[one]], |row| row.get(0)).map_err(sql)?;
                (places[one], Some(id))
            }
            _ => (at, None),
        };
        shown.extend(Bounds::around(&members).map(|bounds| MapCluster {
            at,
            flights: members.len() as u64,
            bounds,
            id: alone,
        }));
    }

    let seen = |at: &usize| view.bounds.contains(places[*at]);
    let seen: Vec<usize> = (0..places.len())
        .filter(seen)
        .take(MAX_TRACKS + 1)
        .collect();
    let mut flights = Vec::new();
    if seen.len() <= MAX_TRACKS {
        let flight = "SELECT f.id, f.color, t.points FROM flights f
             LEFT JOIN tracks t ON t.flight = f.key WHERE f.key = ?1";
        let mut flight = db.prepare_cached(flight).map_err(sql)?;
        for at in seen {
            let flight = flight.query_row([keys[at]], |row| {
                Ok(MapFlight {
                    id: row.get(0)?,
                    takeoff: places[at],
                    track: row.get(2)?,
                    color: row.get(1)?,
                })
            });
            flights.push(flight.map_err(sql)?);
        }
    }
    Ok(MapFlights {
        clusters: shown,
        flights,
        bounds: Bounds::around(&places),
        without_position: (all.len() - places.len()) as u64,
    })
}
