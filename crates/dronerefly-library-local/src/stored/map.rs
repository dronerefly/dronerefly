//! The flights on a map, by the filters of the list.

use rusqlite::{params_from_iter, Connection};

use super::list::{Condition, FROM};
use super::{rows, sql, Result};
use dronerefly_library::making::Placed;
use dronerefly_library::{MapFlight, MapFlights, MapView, Query};

pub fn map(db: &Connection, query: &Query, view: MapView) -> Result<MapFlights> {
    let c = Condition::of(query);
    // Always in the same order: the same flights make the same clusters
    let all = format!(
        "SELECT f.key, r.latitude, r.longitude FROM {FROM} WHERE {} ORDER BY f.key",
        c.sql
    );
    type At = (i64, Option<f64>, Option<f64>);
    let all: Vec<At> = rows(db, &all, params_from_iter(c.values), |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    let places = all.iter().map(|(_, lat, lon)| Some([(*lat)?, (*lon)?]));
    let placed = Placed::of(places, view);

    let mut id = db
        .prepare_cached("SELECT id FROM flights WHERE key = ?1")
        .map_err(sql)?;
    let id = |at: usize| id.query_row([all[at].0], |row| row.get(0)).map_err(sql);
    let flight = "SELECT f.id, f.color, t.points FROM flights f
         LEFT JOIN tracks t ON t.flight = f.key WHERE f.key = ?1";
    let mut flight = db.prepare_cached(flight).map_err(sql)?;
    let flight = |at: usize, takeoff| {
        let flight = flight.query_row([all[at].0], |row| {
            Ok(MapFlight {
                id: row.get(0)?,
                takeoff,
                track: row.get(2)?,
                color: row.get(1)?,
            })
        });
        flight.map_err(sql)
    };
    placed.shown(id, flight)
}
