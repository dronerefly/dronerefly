//! The flights in CSV: one row per time, and a header that names each column, with its unit.

use std::collections::{BTreeMap, HashMap};

use chrono::{NaiveDateTime, TimeDelta};
use dronerefly_model::{Channel, Quantity, Series, Timeline};

use crate::ImportError;

/// The cells of the file, by the name of their column in lower case, without its unit
pub(crate) struct Table {
    /// The place and the unit of each column
    pub(crate) columns: HashMap<String, (usize, String)>,
    pub(crate) rows: Vec<csv::StringRecord>,
}

impl Table {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, ImportError> {
        let text = String::from_utf8_lossy(bytes);
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .trim(csv::Trim::All)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        let parse = |error: csv::Error| ImportError::Parse(error.to_string());
        let header = reader.headers().map_err(parse)?.clone();
        let mut columns = HashMap::new();
        for (place, name) in header.iter().enumerate() {
            let name = name.to_ascii_lowercase();
            let (name, unit) = match name.split_once('(') {
                Some((name, unit)) => (name, unit.trim_end_matches(')')),
                None => (name.as_str(), ""),
            };
            // Some have two columns of the same name: the sticks, their raw values and in percent;
            // the dates, in UTC and local
            let name = match unit {
                "percent" | "local" => format!("{name}_{unit}"),
                _ => name.to_owned(),
            };
            columns.entry(name).or_insert((place, unit.to_owned()));
        }
        let rows: Vec<_> = reader.records().collect::<Result<_, _>>().map_err(parse)?;
        if rows.is_empty() {
            return Err(ImportError::Parse("the file has no rows".to_owned()));
        }
        let mut table = Table { columns, rows };
        // Some rows aren't in the order of their times, and one without time has no place
        let times = table.times().unwrap_or_default();
        let mut order: Vec<usize> = (0..times.len()).filter(|&i| !times[i].is_nan()).collect();
        if order.is_empty() {
            return Err(ImportError::Parse("the rows have no time".to_owned()));
        }
        order.sort_by(|&a, &b| times[a].total_cmp(&times[b]));
        table.rows = order.iter().map(|&row| table.rows[row].clone()).collect();
        Ok(table)
    }

    /// Milliseconds of each row, NaN where it has none: from its date in a file without times
    pub(crate) fn times(&self) -> Option<Vec<f64>> {
        self.numbers("time").or_else(|| {
            let millis = |text| date(text).map(|date| date.and_utc().timestamp_millis() as f64);
            let dates = self.texts("datetime")?;
            Some(dates.map(|text| millis(text).unwrap_or(f64::NAN)).collect())
        })
    }

    /// The texts of a column, empty where it has none
    pub(crate) fn texts(&self, name: &str) -> Option<impl Iterator<Item = &str>> {
        let (place, _) = *self.columns.get(name).as_ref()?;
        Some(
            self.rows
                .iter()
                .map(move |row| row.get(*place).unwrap_or_default()),
        )
    }

    /// The numbers of a column, NaN where it has none
    pub(crate) fn numbers(&self, name: &str) -> Option<Vec<f64>> {
        let number = |text: &str| text.parse().ok().filter(|v: &f64| v.is_finite());
        Some(
            self.texts(name)?
                .map(|text| number(text).unwrap_or(f64::NAN))
                .collect(),
        )
    }

    /// The numbers of a column in the unit of the model; none in a unit not known, rather than
    /// wrong ones
    pub(crate) fn measures(&self, name: &str) -> Option<Vec<f64>> {
        let (_, unit) = self.columns.get(name)?;
        let to_model: fn(f64) -> f64 = match unit.as_str() {
            "feet" | "ft" => |v| v * 0.3048,
            "mph" => |v| v * 0.44704,
            "km/h" | "kmh" | "kmph" | "kph" => |v| v / 3.6,
            "knots" | "kn" => |v| v * 1852.0 / 3600.0,
            "f" => |v| (v - 32.0) / 1.8,
            "ma" => |v| v / 1000.0,
            "" | "meters" | "meter" | "m" | "m/s" | "mps" | "c" | "v" | "a" | "degrees" | "deg"
            | "percent" => |v| v,
            _ => return None,
        };
        Some(self.numbers(name)?.into_iter().map(to_model).collect())
    }

    /// Where a column of 0 and 1 is 1
    pub(crate) fn marks(&self, name: &str) -> Option<Vec<bool>> {
        Some(self.numbers(name)?.into_iter().map(|v| v == 1.0).collect())
    }

    /// The times from 0, and the date they start
    pub(crate) fn timeline(&self) -> Timeline {
        let mut ms = self.times().unwrap_or_default();
        // Some flights start later than 0: their times count from when the aircraft was turned on
        let first = ms.first().copied().unwrap_or_default();
        ms.iter_mut().for_each(|ms| *ms -= first);
        // The dates are often to the second: the start each tells is off by less than one, either
        // way, and their middle is close
        let dates = self.texts("datetime").into_iter().flatten();
        let mut starts: Vec<_> = dates
            .zip(&ms)
            .filter_map(|(text, ms)| {
                Some(date(text)?.and_utc() - TimeDelta::milliseconds(*ms as i64))
            })
            .collect();
        starts.sort_unstable();
        Timeline::new(
            starts.get(starts.len() / 2).copied(),
            ms.into_iter().map(|ms| ms / 1000.0).collect(),
        )
    }

    /// Two columns of latitudes and longitudes, and where they hold a position: both are 0
    /// without one
    pub(crate) fn positions(
        &self,
        latitude: &str,
        longitude: &str,
    ) -> Option<(Vec<f64>, Vec<f64>, Vec<bool>)> {
        let mut latitudes = self.measures(latitude)?;
        let mut longitudes = self.measures(longitude)?;
        let mut located = Vec::with_capacity(latitudes.len());
        for (latitude, longitude) in latitudes.iter_mut().zip(&mut longitudes) {
            let there = (*latitude != 0.0 || *longitude != 0.0)
                && latitude.abs() <= 90.0
                && longitude.abs() <= 180.0;
            if !there {
                (*latitude, *longitude) = (f64::NAN, f64::NAN);
            }
            located.push(there);
        }
        Some((latitudes, longitudes, located))
    }
}

/// A date as the files write them, with or without its milliseconds
pub(crate) fn date(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").ok()
}

/// Adds a channel, unless it has no value at all
pub(crate) fn insert(
    series: &mut BTreeMap<Channel, Series>,
    channel: Channel,
    values: Option<Vec<f64>>,
) {
    let Some(values) = values.filter(|values| values.iter().any(|v| !v.is_nan())) else {
        return;
    };
    let values = match channel.info().quantity {
        Quantity::Coordinate => Series::F64(values),
        _ => Series::F32(values.into_iter().map(|v| v as f32).collect()),
    };
    series.insert(channel, values);
}

/// Values of which 0 means there is none
pub(crate) fn without_zeros(mut values: Vec<f64>) -> Vec<f64> {
    for value in values.iter_mut().filter(|value| **value == 0.0) {
        *value = f64::NAN;
    }
    values
}

/// The rows where a mark appears
pub(crate) fn rises(marks: &[bool]) -> impl Iterator<Item = usize> + '_ {
    (0..marks.len()).filter(|&i| marks[i] && (i == 0 || !marks[i - 1]))
}
