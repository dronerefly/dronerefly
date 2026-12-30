//! The totals, by the filters of the list: they are always about the same flights.

use rusqlite::{params_from_iter, Connection, OptionalExtension, Row};

use super::list::{row, Condition, DAY, FROM, TIME};
use super::{date, rows, sql, Result};
use dronerefly_library::{
    DayTotal, EquipmentTotal, FlightRow, MonthTotal, Query, Records, Stats, Total,
};

/// The columns of a [`Total`]
fn totals() -> String {
    format!(
        "count(*) AS flights, total({TIME}) AS time, total(r.distance) AS distance,
         count(*) - count({TIME}) AS without_time,
         count(*) - count(r.distance) AS without_distance"
    )
}

fn number(row: &Row, column: &str) -> rusqlite::Result<u64> {
    Ok(row.get::<_, i64>(column)?.max(0) as u64)
}

fn total(row: &Row) -> rusqlite::Result<Total> {
    Ok(Total {
        flights: number(row, "flights")?,
        time: row.get("time")?,
        distance: row.get("distance")?,
        without_time: number(row, "without_time")?,
        without_distance: number(row, "without_distance")?,
    })
}

fn equipment(row: &Row) -> rusqlite::Result<EquipmentTotal> {
    Ok(EquipmentTotal {
        serial: row.get("serial")?,
        name: row.get("name")?,
        model: row.get("model")?,
        total: total(row)?,
        cycles: row.get("cycles")?,
        last_flight: date(row.get("last")?),
    })
}

pub fn stats(db: &Connection, query: &Query, user: Option<&str>) -> Result<Stats> {
    let c = Condition::of(query);
    let (fit, totals) = (&c.sql, totals());
    let values = || params_from_iter(c.values.iter());

    let whole = format!(
        "SELECT {totals}, coalesce(sum(r.photos), 0) AS photos, coalesce(sum(r.videos), 0) AS videos
         FROM {FROM} WHERE {fit}"
    );
    let whole = db.prepare_cached(&whole).and_then(|mut whole| {
        whole.query_row(values(), |row| {
            Ok((total(row)?, number(row, "photos")?, number(row, "videos")?))
        })
    });
    let (total_of_all, photos, videos) = whole.map_err(sql)?;

    // One aggregate max: the model is that of the row that has it, the last flight
    let aircraft = format!(
        "SELECT r.serial AS serial, r.model AS model, NULL AS cycles, max(r.start) AS last,
             (SELECT name FROM equipment WHERE kind = 'aircraft' AND serial = r.serial) AS name,
             {totals}
         FROM {FROM} WHERE {fit}
         GROUP BY r.serial, CASE WHEN r.serial IS NULL THEN r.model END
         ORDER BY r.serial IS NULL AND r.model IS NULL, time DESC, flights DESC, r.serial, r.model"
    );
    let batteries = format!(
        "SELECT b.serial AS serial, NULL AS model, max(b.cycles) AS cycles, max(r.start) AS last,
             (SELECT name FROM equipment WHERE kind = 'battery' AND serial = b.serial) AS name,
             {totals}
         FROM {FROM} LEFT JOIN (
             SELECT flight, serial, max(cycles) AS cycles FROM batteries
             WHERE serial IS NOT NULL GROUP BY flight, serial
         ) b ON b.flight = f.key
         WHERE {fit} GROUP BY b.serial
         ORDER BY b.serial IS NULL, time DESC, flights DESC, b.serial"
    );
    // As the list tells the dates: in the local time of each flight, in UTC when it isn't known
    let months = format!(
        "SELECT strftime('%Y-%m', r.start / 1000 + coalesce(r.utc_offset, 0), 'unixepoch') AS month,
             {totals}
         FROM {FROM} WHERE {fit} AND r.start IS NOT NULL GROUP BY month
         HAVING month IS NOT NULL ORDER BY month"
    );
    let days = format!(
        "SELECT {DAY} AS day, count(*) AS flights, total({TIME}) AS time
         FROM {FROM} WHERE {fit} AND r.start IS NOT NULL GROUP BY day
         HAVING day IS NOT NULL ORDER BY day"
    );
    let days = rows(db, &days, values(), |row| {
        let day: String = row.get("day")?;
        Ok((day, number(row, "flights")?, row.get("time")?))
    })?;
    let days = days.into_iter().filter_map(|(day, flights, time)| {
        let day = day.parse().ok()?;
        Some(DayTotal { day, flights, time })
    });
    let record = |of: &str| -> Result<Option<FlightRow>> {
        let first = format!(
            "SELECT f.key FROM {FROM} WHERE {fit} AND {of} > 0 ORDER BY {of} DESC, f.key LIMIT 1"
        );
        let key = db.prepare_cached(&first).and_then(|mut first| {
            let key = first.query_row(values(), |row| row.get::<_, i64>(0));
            key.optional()
        });
        key.map_err(sql)?.map(|key| row(db, key, user)).transpose()
    };
    Ok(Stats {
        total: total_of_all,
        photos,
        videos,
        aircraft: rows(db, &aircraft, values(), equipment)?,
        batteries: rows(db, &batteries, values(), equipment)?,
        months: rows(db, &months, values(), |row| {
            Ok(MonthTotal {
                month: row.get("month")?,
                total: total(row)?,
            })
        })?,
        days: days.collect(),
        records: Records {
            longest: record(TIME)?,
            farthest: record("r.max_distance")?,
            highest: record("r.max_height")?,
            fastest: record("r.max_speed")?,
        },
    })
}
