//! The list of the flights: the condition of the filters, a page, and the row of a flight.

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde_json::Value as Json;

use super::{damaged, date, list, rows, sql, state_of, Result};
use dronerefly_library::making::{self, fold};
use dronerefly_library::{
    AircraftRef, BatteryRef, FlightFile, FlightPage, FlightRow, Form, LibraryError, Page, Query,
    Sort, MAX_PAGE,
};

/// The flights and what was read of them, as the conditions name them
pub(super) const FROM: &str = "flights f JOIN readings r ON r.flight = f.key";

/// What the flight is called, as [`FlightRow::title`]
const TITLE: &str = "fold(coalesce(f.name, r.place, (SELECT stem(path) FROM files
    WHERE flight = f.key ORDER BY form LIMIT 1)))";

/// Seconds in the air, or of the log when it can't tell
pub(super) const TIME: &str = "coalesce(r.air_time, r.duration)";

/// The day it started, in its local time, or in UTC when that isn't known
pub(super) const DAY: &str =
    "strftime('%Y-%m-%d', r.start / 1000 + coalesce(r.utc_offset, 0), 'unixepoch')";

/// More words than anyone types in a search
const MAX_WORDS: usize = 32;

/// An SQL condition on [`FROM`], and its values: they are always bound, never written in it
pub(super) struct Condition {
    pub sql: String,
    pub values: Vec<Value>,
}

impl Condition {
    /// The one place where the filters become SQL: whatever counts or shows flights uses it
    pub fn of(query: &Query) -> Condition {
        let mut c = Condition {
            sql: match query.trash {
                true => "f.deleted_at IS NOT NULL".into(),
                false => "f.deleted_at IS NULL AND r.same_as IS NULL".into(),
            },
            values: Vec::new(),
        };
        for word in fold(&query.text).split_whitespace().take(MAX_WORDS) {
            let word = c.bind(word.to_owned());
            c.and(&format!(
                "(instr(r.text, {word}) > 0
                  OR EXISTS (SELECT 1 FROM files
                      WHERE flight = f.key AND instr(fold(stem(path)), {word}) > 0)
                  OR r.serial IN (SELECT serial FROM equipment
                      WHERE kind = 'aircraft' AND instr(text, {word}) > 0)
                  OR f.key IN (SELECT b.flight FROM equipment e
                      JOIN batteries b ON b.serial = e.serial
                      WHERE e.kind = 'battery' AND instr(e.text, {word}) > 0))"
            ));
        }
        let tags = making::tags(&query.tags);
        if !tags.is_empty() {
            let count = c.bind(tags.len() as i64);
            let tags = c.bind(list(&tags));
            c.and(&format!(
                "f.key IN (SELECT flight FROM tags WHERE tag IN (SELECT value FROM json_each({tags}))
                    GROUP BY flight HAVING count(*) = {count})"
            ));
        }
        if !query.aircraft.is_empty() || !query.models.is_empty() {
            let serials = c.bind(list(&query.aircraft));
            let models = c.bind(list(&query.models));
            c.and(&format!(
                "(r.serial IN (SELECT value FROM json_each({serials}))
                  OR r.serial IS NULL AND r.model IN (SELECT value FROM json_each({models})))"
            ));
        }
        if !query.batteries.is_empty() {
            let serials = c.bind(list(&query.batteries));
            c.and(&format!(
                "f.key IN (SELECT flight FROM batteries
                    WHERE serial IN (SELECT value FROM json_each({serials})))"
            ));
        }
        if !query.colors.is_empty() {
            let colors: Vec<_> = (query.colors.iter())
                .map(|color| color.to_ascii_lowercase())
                .collect();
            let colors = c.bind(list(&colors));
            c.and(&format!(
                "f.color IN (SELECT value FROM json_each({colors}))"
            ));
        }
        if !query.people.is_empty() {
            let people = c.bind(list(&query.people));
            c.and(&format!(
                "f.added_by IN (SELECT value FROM json_each({people}))"
            ));
        }
        if let Some(from) = query.from {
            let from = c.bind(from.as_millisecond());
            c.and(&format!("r.start >= {from}"));
        }
        if let Some(to) = query.to {
            let to = c.bind(to.as_millisecond());
            c.and(&format!("r.start < {to}"));
        }
        if let Some((first, last)) = query.days {
            let first = c.bind(first.to_string());
            let last = c.bind(last.to_string());
            c.and(&format!("{DAY} BETWEEN {first} AND {last}"));
        }
        if let Some(bounds) = query.bounds {
            let south = c.bind(bounds.south);
            let north = c.bind(bounds.north);
            c.and(&format!("r.latitude BETWEEN {south} AND {north}"));
            let west = c.bind(bounds.west);
            let east = c.bind(bounds.east);
            c.and(&match bounds.west <= bounds.east {
                true => format!("r.longitude BETWEEN {west} AND {east}"),
                false => format!("(r.longitude >= {west} OR r.longitude <= {east})"),
            });
        }
        if query.unplaced {
            c.and("r.latitude IS NULL");
        }
        if query.undated {
            c.and("r.start IS NULL");
        }
        c
    }

    /// Where the value goes in the SQL
    fn bind(&mut self, value: impl Into<Value>) -> String {
        self.values.push(value.into());
        format!("?{}", self.values.len())
    }

    fn and(&mut self, condition: &str) {
        self.sql.push_str(" AND ");
        self.sql.push_str(condition);
    }
}

/// How many flights fit
pub fn count(db: &Connection, query: &Query) -> Result<u64> {
    let c = Condition::of(query);
    let count = format!("SELECT count(*) FROM {FROM} WHERE {}", c.sql);
    let mut count = db.prepare_cached(&count).map_err(sql)?;
    let count = count.query_row(params_from_iter(c.values), |row| row.get::<_, i64>(0));
    Ok(count.map_err(sql)?.max(0) as u64)
}

pub fn page(db: &Connection, query: &Query, page: &Page, user: Option<&str>) -> Result<FlightPage> {
    let total = count(db, query)?;
    let mut c = Condition::of(query);
    let by = match page.sort {
        Sort::Start => "r.start",
        Sort::Added => "f.added_at",
        Sort::Name => TITLE,
        Sort::AirTime => TIME,
        Sort::Distance => "r.distance",
        Sort::MaxHeight => "r.max_height",
    };
    let (order, past) = match page.descending {
        true => ("DESC", "<"),
        false => ("ASC", ">"),
    };
    // After the last flight of the page before, by its value and its key: a flight added or
    // deleted since neither hides one nor shows one twice
    if let Some(after) = &page.after {
        let (value, key) = Cursor::read(after)?;
        let key = c.bind(key);
        match value {
            Value::Null => c.and(&format!("{by} IS NULL AND f.key {past} {key}")),
            value => {
                let value = c.bind(value);
                c.and(&format!(
                    "({by} IS NULL OR {by} {past} {value} OR ({by} = {value} AND f.key {past} {key}))"
                ));
            }
        }
    }
    let limit = page.limit.clamp(1, MAX_PAGE) as usize;
    let one_more = c.bind(limit as i64 + 1);
    let keys = format!(
        "SELECT f.key, {by} FROM {FROM} WHERE {}
         ORDER BY {by} IS NULL, {by} {order}, f.key {order} LIMIT {one_more}",
        c.sql
    );
    let keys = rows(db, &keys, params_from_iter(c.values), |row| {
        Ok((row.get(0)?, row.get(1)?))
    });
    let mut keys: Vec<(i64, Value)> = keys?;
    let more = keys.len() > limit;
    keys.truncate(limit);
    let last = keys.last().filter(|_| more);
    let next = last.map(|(key, value)| Cursor::write(value, *key));
    let flights = keys.iter().map(|(key, _)| row(db, *key, user));
    Ok(FlightPage {
        flights: flights.collect::<Result<_>>()?,
        total: Some(total),
        next,
    })
}

/// Where a page ends: a value of its sort, and the key of its last flight
struct Cursor;

impl Cursor {
    fn write(value: &Value, key: i64) -> String {
        let value = match value {
            Value::Integer(value) => Json::from(*value),
            Value::Real(value) => Json::from(*value),
            Value::Text(value) => Json::from(value.as_str()),
            Value::Null | Value::Blob(_) => Json::Null,
        };
        Json::from(vec![value, Json::from(key)]).to_string()
    }

    fn read(text: &str) -> Result<(Value, i64)> {
        let unknown = || LibraryError::Other("this page isn't one of the list".into());
        let (value, key): (Json, i64) = serde_json::from_str(text).map_err(|_| unknown())?;
        let value = match value {
            Json::Null => Value::Null,
            Json::String(value) => Value::Text(value),
            Json::Number(value) => match (value.as_i64(), value.as_f64()) {
                (Some(value), _) => Value::Integer(value),
                (None, Some(value)) => Value::Real(value),
                (None, None) => return Err(unknown()),
            },
            _ => return Err(unknown()),
        };
        Ok((value, key))
    }
}

/// The row of a flight, as this user sees it
pub fn row(db: &Connection, key: i64, user: Option<&str>) -> Result<FlightRow> {
    let mut flight = db
        .prepare_cached(
            "SELECT f.*, r.*, t.points, json_extract(f.manual, '$.start') AS own_start FROM flights f JOIN readings r ON r.flight = f.key
             LEFT JOIN tracks t ON t.flight = f.key WHERE f.key = ?1",
        )
        .map_err(sql)?
        .query_row([key], |row| flight_row(row, user))
        .map_err(sql)?;
    flight.tags = rows(
        db,
        "SELECT tag FROM tags WHERE flight = ?1 ORDER BY fold(tag), tag",
        [key],
        |row| row.get(0),
    )?;
    flight.batteries = rows(
        db,
        "SELECT serial, cycles FROM batteries WHERE flight = ?1 ORDER BY slot",
        [key],
        |row| {
            Ok(BatteryRef {
                serial: row.get(0)?,
                cycles: row.get(1)?,
            })
        },
    )?;
    let files = files(db, key)?.into_iter().map(|file| FlightFile {
        form: file.form,
        name: file.path.rsplit('/').next().map(str::to_owned),
        size: Some(file.size),
        url: None,
    });
    flight.files = files.collect();
    Ok(flight)
}

fn flight_row(row: &Row, user: Option<&str>) -> rusqlite::Result<FlightRow> {
    let latitude: Option<f64> = row.get("latitude")?;
    let longitude: Option<f64> = row.get("longitude")?;
    let owner: Option<String> = row.get("owner")?;
    let state: String = row.get("state")?;
    let start: Option<i64> = row.get("start")?;
    let own_start: Option<i64> = row.get("own_start")?;
    Ok(FlightRow {
        id: row.get("id")?,
        sha256: row.get("sha256")?,
        state: state_of(&state),
        error: row.get("error")?,
        start: date(start),
        own_start: own_start.is_some() && own_start == start,
        utc_offset: row.get("utc_offset")?,
        duration: row.get("duration")?,
        air_time: row.get("air_time")?,
        distance: row.get("distance")?,
        max_distance: row.get("max_distance")?,
        max_height: row.get("max_height")?,
        max_speed: row.get("max_speed")?,
        photos: row.get("photos")?,
        videos: row.get("videos")?,
        warnings: row.get("warnings")?,
        takeoff: latitude.zip(longitude).map(|(lat, lon)| [lat, lon]),
        track: row.get("points")?,
        place: row.get("place")?,
        aircraft: AircraftRef {
            model: row.get("model")?,
            serial: row.get("serial")?,
        },
        batteries: Vec::new(),
        name: row.get("name")?,
        notes: row.get("notes")?,
        color: row.get("color")?,
        tags: Vec::new(),
        added_at: date(row.get("added_at")?),
        added_by: row.get("added_by")?,
        own: owner.as_deref() == user,
        deleted_at: date(row.get("deleted_at")?),
        files: Vec::new(),
    })
}

/// A file of a flight, as the table has it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// In the folder of the library
    pub path: String,
    pub form: Form,
    /// Bytes
    pub size: u64,
    pub sha256: String,
}

impl StoredFile {
    /// From its path, form, size and hash, the first at this column
    pub(super) fn of(row: &Row, first: usize) -> rusqlite::Result<StoredFile> {
        let form: String = row.get(first + 1)?;
        Ok(StoredFile {
            path: row.get(first)?,
            form: match form.as_str() {
                "refly" => Form::Refly,
                _ => Form::Log,
            },
            size: row.get::<_, i64>(first + 2)?.max(0) as u64,
            sha256: row.get(first + 3)?,
        })
    }
}

/// The files of a flight, its log first
pub fn files(db: &Connection, key: i64) -> Result<Vec<StoredFile>> {
    rows(
        db,
        "SELECT path, form, size, sha256 FROM files WHERE flight = ?1 ORDER BY form",
        [key],
        |row| StoredFile::of(row, 0),
    )
}

/// What is kept for the panel of a flight, none when it couldn't be read
pub fn detail(db: &Connection, key: i64) -> Result<Option<dronerefly_library::making::Detail>> {
    let detail = db
        .prepare_cached("SELECT detail FROM details WHERE flight = ?1")
        .and_then(|mut detail| {
            let detail = detail.query_row(params![key], |row| row.get::<_, String>(0));
            detail.optional()
        })
        .map_err(sql)?;
    let detail = detail.map(|detail| serde_json::from_str(&detail));
    detail.transpose().map_err(damaged)
}
