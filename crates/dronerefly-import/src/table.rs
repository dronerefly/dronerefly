//! The flights in CSV: one row per time, and a header that names each column, with its unit.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDateTime, TimeDelta, Utc};
use dronerefly_model::{Channel, Quantity, StateCategory, StateValue, Timeline, Values};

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
        let reader = csv::ReaderBuilder::new()
            .flexible(true)
            .trim(csv::Trim::All)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        Table::from_csv(reader)
    }

    pub(crate) fn from_csv(mut reader: csv::Reader<&[u8]>) -> Result<Self, ImportError> {
        let parse = |error: csv::Error| ImportError::Parse(error.to_string());
        let header = reader.headers().map_err(parse)?.clone();
        let mut columns = HashMap::new();
        for (place, name) in header.iter().enumerate() {
            let name = name.to_ascii_lowercase();
            let (name, unit) = match name.split_once('(') {
                Some((name, unit)) => (name.trim_end(), unit.trim_end_matches(')')),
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
        let rows = reader.records().collect::<Result<_, _>>().map_err(parse)?;
        Table::new(columns, rows)
    }

    /// The table of a file that isn't in CSV, its columns without units
    #[cfg(any(feature = "gutma", feature = "parrot"))]
    pub(crate) fn from_names<'a>(
        names: impl IntoIterator<Item = &'a str>,
        rows: Vec<csv::StringRecord>,
    ) -> Result<Self, ImportError> {
        let columns = names.into_iter().enumerate();
        let columns = columns.map(|(place, name)| (name.to_owned(), (place, String::new())));
        Table::new(columns.collect(), rows)
    }

    fn new(
        columns: HashMap<String, (usize, String)>,
        rows: Vec<csv::StringRecord>,
    ) -> Result<Self, ImportError> {
        if rows.is_empty() {
            return Err(ImportError::Parse("the file has no rows".to_owned()));
        }
        let mut table = Table { columns, rows };
        table.sort()?;
        Ok(table)
    }

    /// Puts the rows in the order of their times, which some aren't in, without those that have none
    pub(crate) fn sort(&mut self) -> Result<(), ImportError> {
        let times = self.times();
        let mut order: Vec<usize> = (0..times.len()).filter(|&i| !times[i].is_nan()).collect();
        if order.is_empty() {
            return Err(ImportError::Parse("the rows have no time".to_owned()));
        }
        order.sort_by(|&a, &b| times[a].total_cmp(&times[b]));
        self.rows = order.iter().map(|&row| self.rows[row].clone()).collect();
        Ok(())
    }

    /// Milliseconds of each row, NaN where it has none: from its date in a file without times
    pub(crate) fn times(&self) -> Vec<f64> {
        let elapsed = self.numbers("elapsed time");
        let seconds = elapsed.map(|v| v.into_iter().map(|v| v * 1000.0).collect());
        let dated = || {
            let millis = |text| date(text).map(|date| date.and_utc().timestamp_millis() as f64);
            let dates = self.texts("datetime")?;
            Some(dates.map(|text| millis(text).unwrap_or(f64::NAN)).collect())
        };
        let times = self.numbers("time").or(seconds).or_else(dated);
        times.unwrap_or_else(|| vec![f64::NAN; self.rows.len()])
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
        let finite = |text: &str| text.parse().ok().filter(|v: &f64| v.is_finite());
        // Some phones write the decimals after a comma, as their language does
        let number = |text: &str| finite(text).or_else(|| finite(&text.replacen(',', ".", 1)));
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
            "f" | "fahrenheit" => |v| (v - 32.0) / 1.8,
            "ma" | "mv" => |v| v / 1000.0,
            "" | "meters" | "meter" | "m" | "m/s" | "mps" | "c" | "celsius" | "v" | "a"
            | "degrees" | "deg" | "percent" => |v| v,
            _ => return None,
        };
        Some(self.numbers(name)?.into_iter().map(to_model).collect())
    }

    /// Where a column of 0 and 1 is 1
    pub(crate) fn marks(&self, name: &str) -> Option<Vec<bool>> {
        Some(self.numbers(name)?.into_iter().map(|v| v == 1.0).collect())
    }

    /// The date the times start, and the times from 0
    pub(crate) fn timeline(&self) -> (Option<DateTime<Utc>>, Timeline) {
        let mut ms = self.times();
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
        (
            starts.get(starts.len() / 2).copied(),
            Timeline::new(ms.into_iter().map(|ms| ms / 1000.0).collect()),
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
    ["%Y-%m-%d %H:%M:%S%.f", "%m/%d/%Y %H:%M:%S%.f"]
        .into_iter()
        .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
}

/// Adds a channel, unless it has no value at all
pub(crate) fn insert(
    series: &mut BTreeMap<Channel, Values>,
    channel: Channel,
    values: Option<Vec<f64>>,
) {
    let Some(values) = values.filter(|values| values.iter().any(|v| !v.is_nan())) else {
        return;
    };
    let values = match channel.info().quantity {
        Quantity::Coordinate => Values::F64(values),
        _ => Values::F32(values.into_iter().map(|v| v as f32).collect()),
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

/// Volts from volts or millivolts, missing where they are 0: no battery is near 100 V
pub(crate) fn volts(values: Option<Vec<f64>>) -> Option<Vec<f64>> {
    let values = without_zeros(values?).into_iter();
    Some(
        values
            .map(|v| if v > 100.0 { v / 1000.0 } else { v })
            .collect(),
    )
}

/// Ratios of a measure to its limit, never under 0: missing where the filter that writes them
/// gives no number, or none that can be one
pub(crate) fn ratios(values: Vec<f64>) -> Vec<f64> {
    let there = |v: &f64| v.is_finite() && *v >= 0.0;
    let values = values.into_iter();
    values
        .map(|v| if there(&v) { v } else { f64::NAN })
        .collect()
}

/// Headings from 0 to 360
pub(crate) fn headings(values: Option<Vec<f64>>) -> Option<Vec<f64>> {
    Some(values?.into_iter().map(|v| v.rem_euclid(360.0)).collect())
}

/// The values but for their sign: a speed positive down, a current negative when discharging
pub(crate) fn negated(values: Option<Vec<f64>>) -> Option<Vec<f64>> {
    Some(values?.into_iter().map(|v| 0.0 - v).collect())
}

/// The state of [`Channel::OnGround`], from whether the aircraft flies
pub(crate) fn on_ground(flying: bool) -> StateValue {
    match flying {
        true => StateValue::new("In air", StateCategory::Off),
        false => StateValue::new("On ground", StateCategory::On),
    }
}

/// A row of a table in JSON: a list of numbers, of which `null` is none
#[cfg(any(feature = "gutma", feature = "parrot"))]
pub(crate) fn json_row(row: &serde_json::Value) -> csv::StringRecord {
    let cells = row.as_array().into_iter().flatten();
    let cells = cells.map(|cell| match cell {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    cells.collect()
}

/// A date and the time zone it is told in: "2015-10-24T175916+0000", "2019-06-01T10:20:30+02:00".
/// None before there was any such file: that of an aircraft that didn't know it, in 1970
#[cfg(any(feature = "gutma", feature = "parrot"))]
pub(crate) fn zoned_date(text: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    use chrono::{DateTime, Datelike};
    let compact = || DateTime::parse_from_str(text, "%Y-%m-%dT%H%M%S%z");
    let date = DateTime::parse_from_rfc3339(text).or_else(|_| compact());
    date.ok().filter(|date| date.year() > 2005)
}

/// Seconds the time zone of a date is ahead of UTC: a date in UTC doesn't tell the local time
#[cfg(any(feature = "gutma", feature = "parrot"))]
pub(crate) fn utc_offset(date: &chrono::DateTime<chrono::FixedOffset>) -> Option<i32> {
    Some(date.offset().local_minus_utc()).filter(|offset| *offset != 0)
}

/// The rows where a mark appears
pub(crate) fn rises(marks: &[bool]) -> impl Iterator<Item = usize> + '_ {
    (0..marks.len()).filter(|&i| marks[i] && (i == 0 || !marks[i - 1]))
}

/// The speed of the wind and where it comes from, clockwise from north, from where it blows to
/// towards the north and the east in meters a second: the estimator's, which leaves it at 0 when
/// it doesn't work it out. No direction for a wind too weak to have one.
pub(crate) fn winds(north: &[f64], east: &[f64]) -> (Vec<f64>, Vec<f64>) {
    /// Meters a second under which the wind has no direction
    const CALM: f64 = 0.1;
    north
        .iter()
        .zip(east)
        .map(|(&north, &east)| {
            let speed = north.hypot(east);
            let from = (-east).atan2(-north).to_degrees().rem_euclid(360.0);
            (speed, if speed >= CALM { from } else { f64::NAN })
        })
        .unzip()
}
