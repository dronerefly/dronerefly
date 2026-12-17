//! Reads a flight file, whoever wrote it: nothing it says is taken for granted.

use std::collections::BTreeMap;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use dronerefly_model::{
    Channel, ChannelKind, Event, EventKind, EventOrigin, FlightData, FlightLog, LogMeta, Quantity,
    Series, Severity, StateValue, States, Summary, Timeline, Traffic, TrafficId, TrafficReport,
};
use parquet::basic::Type as Physical;
use parquet::column::reader::get_typed_column_reader;
use parquet::data_type::{
    ByteArray, ByteArrayType, DataType, DoubleType, FloatType, Int32Type, Int64Type,
};
use parquet::errors::ParquetError;
use parquet::file::reader::{FileReader, SerializedFileReader};
use serde::de::DeserializeOwned;

use crate::footer::{self, ColumnInfo, Columns};
use crate::{FileError, VERSION};

/// Frames at most: two days at 10 a second
const MAX_FRAMES: i64 = 2_000_000;
/// Values at most, all columns together: a flight of an hour has 2.5 million
const MAX_VALUES: i64 = 200_000_000;
/// Bytes at most once decompressed, as the file tells them
const MAX_SIZE: i64 = 1 << 30;
/// Seconds at most: past it, a date can't be made of a time
const MAX_TIME: f64 = 1e9;

/// What a flight file says of its flight, without reading its rows
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// Version of the format
    pub version: (u16, u16),
    pub frames: usize,
    pub start: Option<DateTime<Utc>>,
    pub meta: LogMeta,
    /// As its writer worked it out: ours may differ, see [`read`]
    pub summary: Summary,
}

/// The footer only, to list a file
pub fn read_header(bytes: &[u8]) -> Result<Header, FileError> {
    let file = File::open(bytes)?;
    Ok(Header {
        version: file.version,
        frames: file.frames,
        start: file.start()?,
        meta: file.json(footer::META)?.unwrap_or_default(),
        summary: file.json(footer::SUMMARY)?.unwrap_or_default(),
    })
}

/// The flight of a flight file, what the model computes worked out again
pub fn read(bytes: &[u8]) -> Result<FlightLog, FileError> {
    // The Parquet reader panics on some damaged pages. On the web, where a panic can't be caught,
    // such a file still stops the app.
    std::panic::catch_unwind(|| flight(bytes)).unwrap_or_else(|_| Err(invalid("a damaged column")))
}

fn flight(bytes: &[u8]) -> Result<FlightLog, FileError> {
    let file = File::open(bytes)?;
    let columns: Columns = file.json(footer::COLUMNS)?.unwrap_or_default();

    let t = file
        .column::<DoubleType>(footer::T)?
        .values
        .into_iter()
        .map(|t| t.filter(|t| t.abs() <= MAX_TIME))
        .collect::<Option<Vec<f64>>>()
        .ok_or_else(|| invalid("a frame has no time"))?;
    let mut data = FlightData {
        meta: file.json(footer::META)?.unwrap_or_default(),
        timeline: Timeline::new(file.start()?, t),
        events: file.events()?,
        traffic: file.traffic()?,
        ..FlightData::default()
    };
    let channels = columns.iter().filter(|(_, info)| !info.computed);
    for (id, info) in channels {
        match info.kind.as_str() {
            footer::SAMPLED => {
                if let Some(channel) = channel(id, info, ChannelKind::Sampled) {
                    data.series.insert(channel, file.series(id)?);
                }
            }
            footer::STATE => {
                if let Some(channel) = channel(id, info, ChannelKind::State) {
                    data.states.insert(channel, file.states(id, &info.values)?);
                }
            }
            _ => {}
        }
    }
    FlightLog::try_new(data).map_err(|error| invalid(error.to_string()))
}

/// The channel of a column, with the label and the unit of the file when this version doesn't know
/// it. None for a column whose name or texts can't be a channel's: it is left out.
fn channel(id: &str, info: &ColumnInfo, kind: ChannelKind) -> Option<Channel> {
    if [footer::T, footer::TIME, footer::EVENTS, footer::TRAFFIC].contains(&id) {
        return None;
    }
    Channel::from_id(id).or_else(|| Channel::custom(id, &info.label, &info.unit, kind).ok())
}

fn invalid(message: impl Into<String>) -> FileError {
    FileError::Invalid(message.into())
}

fn unreadable(error: ParquetError) -> FileError {
    invalid(error.to_string())
}

struct File {
    reader: SerializedFileReader<Bytes>,
    version: (u16, u16),
    frames: usize,
    /// The place of each column in the file, by its path
    places: BTreeMap<String, usize>,
}

/// The values of a column, none where they are missing
struct Column<T> {
    values: Vec<Option<T>>,
}

impl File {
    fn open(bytes: &[u8]) -> Result<File, FileError> {
        // Not a Parquet file at all, or one whose footer is damaged
        if !bytes.starts_with(b"PAR1") {
            return Err(FileError::NotAFlight);
        }
        let reader =
            SerializedFileReader::new(Bytes::copy_from_slice(bytes)).map_err(unreadable)?;
        let metadata = reader.metadata();
        let schema = metadata.file_metadata().schema_descr();
        let places = schema.columns().iter().enumerate();
        let places = places
            .map(|(i, column)| (column.path().string(), i))
            .collect();

        let (mut frames, mut values, mut size) = (0_i64, 0_i64, 0_i64);
        for rows in metadata.row_groups() {
            // The reader of the columns takes their places for granted, and panics on a wrong one
            for column in rows.columns() {
                let start = column
                    .dictionary_page_offset()
                    .unwrap_or_else(|| column.data_page_offset());
                let end = start.checked_add(column.compressed_size());
                let inside = end.is_some_and(|end| end as usize <= bytes.len());
                if start < 0 || column.compressed_size() < 0 || !inside {
                    return Err(invalid("a column is out of the file"));
                }
            }
            let counts = rows
                .columns()
                .iter()
                .map(|c| (c.num_values(), c.uncompressed_size()));
            for (count, bytes) in counts.chain([(rows.num_rows(), 0)]) {
                if count < 0 || bytes < 0 {
                    return Err(invalid("a negative size"));
                }
                values = values.saturating_add(count);
                size = size.saturating_add(bytes);
            }
            frames = frames.saturating_add(rows.num_rows());
        }

        let mut file = File {
            version: (0, 0),
            frames: frames as usize,
            places,
            reader,
        };
        let version = file.entry(footer::FORMAT).ok_or(FileError::NotAFlight)?;
        let version = version
            .split_once('.')
            .and_then(|(major, minor)| Some((major.parse().ok()?, minor.parse().ok()?)))
            .ok_or_else(|| invalid("its version can't be read"))?;
        if version.0 > VERSION.0 {
            return Err(FileError::TooRecent {
                found: version,
                supported: VERSION,
            });
        }
        if frames > MAX_FRAMES || values > MAX_VALUES || size > MAX_SIZE {
            return Err(FileError::TooLarge);
        }
        file.version = version;
        Ok(file)
    }

    /// An entry of the footer
    fn entry(&self, key: &str) -> Option<&str> {
        let entries = self
            .reader
            .metadata()
            .file_metadata()
            .key_value_metadata()?;
        entries.iter().find(|e| e.key == key)?.value.as_deref()
    }

    fn json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, FileError> {
        self.entry(key)
            .map(|json| {
                serde_json::from_str(json).map_err(|error| invalid(format!("{key}: {error}")))
            })
            .transpose()
    }

    fn start(&self) -> Result<Option<DateTime<Utc>>, FileError> {
        self.entry(footer::START)
            .map(|start| start.parse().map_err(|_| invalid("its date can't be read")))
            .transpose()
    }

    /// The levels and the values of a column, over all the groups of rows
    fn levels<T: DataType>(&self, place: usize) -> Result<(Vec<i16>, Vec<T::T>), FileError> {
        let metadata = self.reader.metadata();
        let column = metadata.file_metadata().schema_descr().column(place);
        if column.physical_type() != T::get_physical_type() {
            return Err(invalid(format!("`{}` is of another type", column.path())));
        }
        let (mut definitions, mut values) = (Vec::new(), Vec::new());
        let mut repetitions = Vec::new();
        for group in 0..metadata.num_row_groups() {
            let rows = self.reader.get_row_group(group).map_err(unreadable)?;
            let mut left = metadata.row_group(group).num_rows() as usize;
            let reader = rows.get_column_reader(place).map_err(unreadable)?;
            let mut reader = get_typed_column_reader::<T>(reader);
            while left > 0 {
                let (records, ..) = reader
                    .read_records(
                        left,
                        (column.max_def_level() > 0).then_some(&mut definitions),
                        (column.max_rep_level() > 0).then_some(&mut repetitions),
                        &mut values,
                    )
                    .map_err(unreadable)?;
                if records == 0 {
                    return Err(invalid(format!("`{}` is cut short", column.path())));
                }
                left = left.saturating_sub(records);
            }
        }
        Ok((definitions, values))
    }

    /// The column of a channel, with a value or none per frame
    fn column<T: DataType>(&self, name: &str) -> Result<Column<T::T>, FileError> {
        let missing = || invalid(format!("the column `{name}` is missing"));
        let place = *self.places.get(name).ok_or_else(missing)?;
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let column = schema.column(place);
        if column.max_rep_level() > 0 || column.max_def_level() > 1 {
            return Err(invalid(format!("`{name}` has several values a frame")));
        }
        let (definitions, values) = self.levels::<T>(place)?;
        let values = if column.max_def_level() == 0 {
            values.into_iter().map(Some).collect()
        } else {
            spread(definitions.into_iter().map(|level| level == 1), values)
        };
        if values.len() != self.frames {
            return Err(invalid(format!("`{name}` is cut short")));
        }
        Ok(Column { values })
    }

    fn series(&self, id: &str) -> Result<Series, FileError> {
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let place = self.places.get(id);
        if place.is_some_and(|place| schema.column(*place).physical_type() == Physical::DOUBLE) {
            let values = self.column::<DoubleType>(id)?.values.into_iter();
            Ok(Series::F64(values.map(|v| v.unwrap_or(f64::NAN)).collect()))
        } else {
            let values = self.column::<FloatType>(id)?.values.into_iter();
            Ok(Series::F32(values.map(|v| v.unwrap_or(f32::NAN)).collect()))
        }
    }

    fn states(&self, id: &str, values: &[StateValue]) -> Result<States, FileError> {
        let unknown = || invalid(format!("`{id}` has a value that isn't described"));
        let mut states = States {
            transitions: Vec::new(),
            values: values.to_vec(),
        };
        let mut add = |frame: usize, value: usize| {
            let value = u16::try_from(value)
                .ok()
                .filter(|v| usize::from(*v) < values.len());
            let value = value.ok_or_else(unknown)?;
            if states
                .transitions
                .last()
                .is_none_or(|(_, last)| *last != value)
            {
                states.transitions.push((frame as u32, value));
            }
            Ok::<_, FileError>(())
        };
        // A missing value after the first change holds the one before
        if footer::ambiguous(values) {
            let indexes = self.column::<Int32Type>(&footer::value_column(id))?;
            for (frame, index) in indexes.values.into_iter().enumerate() {
                if let Some(index) = index {
                    add(frame, usize::try_from(index).map_err(|_| unknown())?)?;
                }
            }
        } else {
            let places: BTreeMap<&[u8], usize> = values
                .iter()
                .enumerate()
                .map(|(i, value)| (value.label.as_bytes(), i))
                .collect();
            let labels = self.column::<ByteArrayType>(id)?;
            for (frame, label) in labels.values.into_iter().enumerate() {
                if let Some(label) = label {
                    add(frame, *places.get(label.data()).ok_or_else(unknown)?)?;
                }
            }
        }
        Ok(states)
    }

    /// A field of the records of a list, in order: none when the file doesn't have it
    fn field<T: DataType>(
        &self,
        list: &str,
        field: &str,
    ) -> Result<Option<Vec<Option<T::T>>>, FileError> {
        let path = format!("{list}.list.element.{field}");
        let Some(&place) = self.places.get(&path) else {
            return Ok(None);
        };
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let column = schema.column(place);
        // As we write them: an optional list of required records, whose fields may be missing
        let full = column.max_def_level();
        if column.max_rep_level() != 1 || !(2..=3).contains(&full) {
            return Err(invalid(format!("`{path}` isn't the field of a list")));
        }
        let (definitions, values) = self.levels::<T>(place)?;
        let records = definitions.into_iter().filter(|level| *level >= 2);
        Ok(Some(spread(records.map(|level| level == full), values)))
    }

    fn events(&self) -> Result<Vec<Event>, FileError> {
        let list = footer::EVENTS;
        let Some(times) = self.field::<DoubleType>(list, "t")? else {
            return Ok(Vec::new());
        };
        let n = times.len();
        let mut kinds = self.texts(list, "kind", n)?;
        let mut severities = self.texts(list, "severity", n)?;
        let mut messages = self.texts(list, "message", n)?;
        let mut values = Fields::new(self.field::<DoubleType>(list, "value")?, n, list)?;
        let mut units = self.texts(list, "unit", n)?;
        let mut counts = Fields::new(self.field::<Int64Type>(list, "count")?, n, list)?;
        let mut origins = self.texts(list, "origin", n)?;
        let events = times.into_iter().map(|t| {
            let unit = units.text();
            Event {
                t: t.unwrap_or(f64::NAN),
                kind: named(kinds.text()).unwrap_or(EventKind::Unknown),
                severity: named(severities.text()).unwrap_or(Severity::Info),
                message: messages.text(),
                value: values.next().map(|value| {
                    (
                        Quantity::from_unit(unit.as_deref().unwrap_or_default()),
                        value,
                    )
                }),
                count: counts
                    .next()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1),
                origin: named(origins.text()).unwrap_or(EventOrigin::Recorded),
            }
        });
        Ok(events.collect())
    }

    fn traffic(&self) -> Result<Vec<TrafficReport>, FileError> {
        let list = footer::TRAFFIC;
        let Some(times) = self.field::<DoubleType>(list, "t")? else {
            return Ok(Vec::new());
        };
        let n = times.len();
        let numbers = |field| Fields::new(self.field::<DoubleType>(list, field)?, n, list);
        let mut ids = self.texts(list, "id", n)?;
        let mut id_types = self.texts(list, "id_type", n)?;
        let mut sources = self.texts(list, "source", n)?;
        let mut latitudes = numbers("latitude")?;
        let mut longitudes = numbers("longitude")?;
        let mut heights = numbers("height_above_drone")?;
        let mut altitudes = numbers("altitude_msl")?;
        let mut headings = numbers("heading")?;
        let mut speeds = numbers("horizontal_speed")?;
        let mut distances = numbers("distance")?;
        let mut severities = self.texts(list, "severity", n)?;
        let mut reports: Vec<TrafficReport> = Vec::new();
        for t in times {
            let t = t.unwrap_or(f64::NAN);
            if reports.last().is_none_or(|report| report.t != t) {
                reports.push(TrafficReport {
                    t,
                    records: Vec::new(),
                });
            }
            // Every field is read, for the next record to find its own
            let id = ids.text();
            let aircraft = Traffic {
                id: id.clone().unwrap_or_default(),
                id_type: named(id_types.text()).unwrap_or(TrafficId::Other),
                source: named(sources.text()),
                latitude: latitudes.next().unwrap_or(f64::NAN),
                longitude: longitudes.next().unwrap_or(f64::NAN),
                height_above_drone: heights.next(),
                altitude_msl: altitudes.next(),
                heading: headings.next(),
                horizontal_speed: speeds.next(),
                distance: distances.next(),
                severity: named(severities.text()),
            };
            // Without an identifier, the report had no aircraft
            if let (Some(_), Some(report)) = (id, reports.last_mut()) {
                report.records.push(aircraft);
            }
        }
        Ok(reports)
    }

    fn texts(&self, list: &str, field: &str, n: usize) -> Result<Fields<ByteArray>, FileError> {
        Fields::new(self.field::<ByteArrayType>(list, field)?, n, list)
    }
}

/// A field of each record, in turn
struct Fields<T>(Option<std::vec::IntoIter<Option<T>>>);

impl<T> Fields<T> {
    /// Checks that there is one for each of the `n` records of the list
    fn new(values: Option<Vec<Option<T>>>, n: usize, list: &str) -> Result<Self, FileError> {
        if values.as_ref().is_some_and(|values| values.len() != n) {
            return Err(invalid(format!("a field of `{list}` is cut short")));
        }
        Ok(Fields(values.map(Vec::into_iter)))
    }

    /// That of the next record, none when it doesn't have it
    fn next(&mut self) -> Option<T> {
        self.0.as_mut()?.next().flatten()
    }
}

impl Fields<ByteArray> {
    fn text(&mut self) -> Option<String> {
        self.next()
            .map(|text| String::from_utf8_lossy(text.data()).into_owned())
    }
}

/// The values at their places, none where they are missing
fn spread<T>(present: impl Iterator<Item = bool>, values: Vec<T>) -> Vec<Option<T>> {
    let mut values = values.into_iter();
    present
        .map(|present| present.then(|| values.next()).flatten())
        .collect()
}

/// The value of an enum from its name in JSON, none when this version doesn't know it
fn named<T: DeserializeOwned>(name: Option<String>) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(name?)).ok()
}
