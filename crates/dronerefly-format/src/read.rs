//! Reads a flight file, whoever wrote it: nothing it says is taken for granted.

use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use dronerefly_model::{
    lenient, Channel, ChannelKind, Field, Flight, FlightData, LogMeta, Records, StateCategory,
    StateValue, States, Stream, Summary, Values,
};
use parquet::basic::{Compression, ConvertedType, LogicalType, Type as Physical};
use parquet::column::reader::get_typed_column_reader;
use parquet::data_type::{ByteArrayType, DataType, DoubleType, FloatType, Int32Type, Int64Type};
use parquet::errors::ParquetError;
use parquet::file::reader::{FileReader, SerializedFileReader};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::footer::{self, ColumnInfo, Columns};
use crate::{FileError, VERSION};

/// Rows at most, the records of all streams: an hour of a stream at 2 kHz and some
const MAX_ROWS: i64 = 10_000_000;
/// Values at most, all columns together, the missing ones included
const MAX_VALUES: i64 = 1_000_000_000;
/// Bytes at most once decompressed, as the file tells them
const MAX_SIZE: i64 = 1 << 30;
/// Seconds at most: past it, a date can't be made of a time
const MAX_TIME: f64 = 1e9;
/// Streams at most
const MAX_STREAMS: usize = 10_000;

/// What a flight file says of its flight, without reading its rows
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Header {
    /// Version of the format
    pub version: (u16, u16),
    /// The records of all its streams
    pub rows: usize,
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
        rows: file.rows,
        start: file.start()?,
        meta: file.json(footer::META)?.unwrap_or_default(),
        summary: file.json(footer::SUMMARY)?.unwrap_or_default(),
    })
}

/// The flight of a flight file, what the model computes worked out again
pub fn read(bytes: &[u8]) -> Result<Flight, FileError> {
    // The Parquet reader panics on some damaged pages. On the web, where a panic can't be caught,
    // such a file still stops the app.
    std::panic::catch_unwind(|| flight(bytes)).unwrap_or_else(|_| Err(invalid("a damaged column")))
}

fn flight(bytes: &[u8]) -> Result<Flight, FileError> {
    let file = File::open(bytes)?;
    file.check_compression()?;
    let columns: Columns = file.json_map(footer::COLUMNS)?;
    let rows = file.rows()?;

    // The sampled channels by stream, in the order of the streams
    let mut sampled: BTreeMap<usize, BTreeMap<Channel, Values>> = BTreeMap::new();
    let mut streams = Vec::new();
    let channels = columns.iter().filter(|(_, info)| !info.computed);
    for (id, info) in channels {
        if [footer::STREAM, footer::T].contains(&id.as_str()) {
            continue;
        }
        match info.kind.as_str() {
            footer::SAMPLED => {
                let Some(stream) = rows.stream(&info.stream) else {
                    continue;
                };
                if let Some(channel) = channel(id, info, ChannelKind::Sampled) {
                    let series = file.series(id, &rows, stream)?;
                    sampled.entry(stream).or_default().insert(channel, series);
                }
            }
            footer::STATE => {
                let Some(stream) = rows.stream(id) else {
                    continue;
                };
                if let Some(channel) = channel(id, info, ChannelKind::State) {
                    let states = file.states(id, &rows, stream, &info.values)?;
                    streams.push((stream, Stream::state(channel, states)));
                }
            }
            footer::RECORDS => {
                let Some(stream) = rows.stream(id) else {
                    continue;
                };
                if let Some(channel) = channel(id, info, ChannelKind::Records) {
                    if let Some(records) = file.records(id, &rows, stream)? {
                        streams.push((stream, Stream::records(channel, records)));
                    }
                }
            }
            _ => {}
        }
    }
    let thinned: footer::Streams = file.json_map(footer::STREAMS)?;
    for (stream, series) in sampled {
        let name = rows.names[stream].clone();
        let original_rate = thinned.get(&name).and_then(|info| info.original_rate);
        let original_rate = original_rate.filter(|rate| rate.is_finite() && *rate > 0.0);
        let sampled = Stream::sampled(name, rows.times(stream), series);
        streams.push((
            stream,
            Stream {
                original_rate,
                ..sampled
            },
        ));
    }
    streams.sort_by_key(|(stream, _)| *stream);
    let data = FlightData {
        meta: file.json(footer::META)?.unwrap_or_default(),
        start: file.start()?,
        streams: streams.into_iter().map(|(_, stream)| stream).collect(),
    };
    Flight::try_new(data).map_err(|error| invalid(error.to_string()))
}

/// The channel of a column, with the label and the unit of the file when this version doesn't know
/// it. None for a column whose name or texts can't be a channel's, or of another kind: it is left
/// out.
fn channel(id: &str, info: &ColumnInfo, kind: ChannelKind) -> Option<Channel> {
    let channel =
        Channel::from_id(id).or_else(|| Channel::custom(id, &info.label, &info.unit, kind).ok())?;
    (channel.info().kind == kind).then_some(channel)
}

fn invalid(message: impl Into<String>) -> FileError {
    FileError::Invalid(message.into())
}

fn unreadable(error: ParquetError) -> FileError {
    invalid(error.to_string())
}

/// The rows of the file: the stream of each, and its time
struct Rows {
    /// The names of the streams, in the order of their first row
    names: Vec<String>,
    /// The stream of each row
    of: Vec<u32>,
    t: Vec<f64>,
}

impl Rows {
    fn stream(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The rows of a stream, in order
    fn of(&self, stream: usize) -> impl Iterator<Item = usize> + '_ {
        let stream = stream as u32;
        (0..self.of.len()).filter(move |&row| self.of[row] == stream)
    }

    fn times(&self, stream: usize) -> Vec<f64> {
        self.of(stream).map(|row| self.t[row]).collect()
    }
}

struct File {
    reader: SerializedFileReader<Bytes>,
    version: (u16, u16),
    rows: usize,
    /// The place of each column in the file, by its path
    places: BTreeMap<String, usize>,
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

        let (mut rows, mut values, mut size) = (0_i64, 0_i64, 0_i64);
        for group in metadata.row_groups() {
            // The reader of the columns takes their places for granted, and panics on a wrong one
            for column in group.columns() {
                let start = column
                    .dictionary_page_offset()
                    .unwrap_or_else(|| column.data_page_offset());
                let end = start.checked_add(column.compressed_size());
                let inside = end.is_some_and(|end| end as usize <= bytes.len());
                if start < 0 || column.compressed_size() < 0 || !inside {
                    return Err(invalid("a column is out of the file"));
                }
            }
            let counts = group
                .columns()
                .iter()
                .map(|c| (c.num_values(), c.uncompressed_size()));
            for (count, bytes) in counts.chain([(group.num_rows(), 0)]) {
                if count < 0 || bytes < 0 {
                    return Err(invalid("a negative size"));
                }
                values = values.saturating_add(count);
                size = size.saturating_add(bytes);
            }
            rows = rows.saturating_add(group.num_rows());
        }

        let mut file = File {
            version: (0, 0),
            rows: rows as usize,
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
        if rows > MAX_ROWS || values > MAX_VALUES || size > MAX_SIZE {
            return Err(FileError::TooLarge);
        }
        file.version = version;
        Ok(file)
    }

    /// Whether its columns are in a compression read here: the footer, which isn't compressed,
    /// is read whatever theirs
    fn check_compression(&self) -> Result<(), FileError> {
        let groups = self.reader.metadata().row_groups().iter();
        for column in groups.flat_map(|group| group.columns()) {
            let name = match column.compression() {
                Compression::UNCOMPRESSED | Compression::SNAPPY | Compression::GZIP(_) => continue,
                Compression::ZSTD(_) => "Zstandard",
                Compression::BROTLI(_) => "Brotli",
                Compression::LZ4 | Compression::LZ4_RAW => "LZ4",
                Compression::LZO => "LZO",
            };
            return Err(FileError::Compression(name.to_owned()));
        }
        Ok(())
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

    /// An entry of the footer in JSON, without what can't be read of it
    fn json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, FileError> {
        let Some(json) = self.entry(key) else {
            return Ok(None);
        };
        let json = serde_json::from_str(json);
        let json = json.map_err(|error| invalid(format!("{key}: {error}")))?;
        Ok(lenient::read(json))
    }

    /// An entry that describes several things by their names, each read alone
    fn json_map<T: DeserializeOwned>(&self, key: &str) -> Result<BTreeMap<String, T>, FileError> {
        let entries: Option<BTreeMap<String, Value>> = self.json(key)?;
        let entries = entries.unwrap_or_default().into_iter();
        let read = |(name, json)| Some((name, lenient::read(json)?));
        Ok(entries.filter_map(read).collect())
    }

    fn start(&self) -> Result<Option<DateTime<Utc>>, FileError> {
        self.entry(footer::START)
            .map(|start| start.parse().map_err(|_| invalid("its date can't be read")))
            .transpose()
    }

    fn place(&self, name: &str) -> Result<usize, FileError> {
        let missing = || invalid(format!("the column `{name}` is missing"));
        self.places.get(name).copied().ok_or_else(missing)
    }

    fn physical(&self, place: usize) -> Physical {
        let schema = self.reader.metadata().file_metadata().schema_descr();
        schema.column(place).physical_type()
    }

    /// Whether a column of bytes is of text, as the schema marks it
    fn is_text(&self, place: usize) -> bool {
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let column = schema.column(place);
        column.logical_type_ref() == Some(&LogicalType::String)
            || column.converted_type() == ConvertedType::UTF8
    }

    /// Reads a column in parts: `read` gets the levels of a part of the rows, and its values
    fn chunks<T: DataType>(
        &self,
        place: usize,
        mut read: impl FnMut(&[i16], &[T::T]) -> Result<(), FileError>,
    ) -> Result<(), FileError> {
        const CHUNK: usize = 1 << 16;
        let metadata = self.reader.metadata();
        let column = metadata.file_metadata().schema_descr().column(place);
        if column.physical_type() != T::get_physical_type() {
            return Err(invalid(format!("`{}` is of another type", column.path())));
        }
        // A column of a row each, in a struct at most
        if column.max_rep_level() > 0 || column.max_def_level() > 2 {
            return Err(invalid(format!(
                "`{}` has several values a row",
                column.path()
            )));
        }
        let (mut definitions, mut values) = (Vec::new(), Vec::new());
        let levels = column.max_def_level() > 0;
        let mut total = 0;
        for group in 0..metadata.num_row_groups() {
            let rows = self.reader.get_row_group(group).map_err(unreadable)?;
            let mut left = metadata.row_group(group).num_rows() as usize;
            let reader = rows.get_column_reader(place).map_err(unreadable)?;
            let mut reader = get_typed_column_reader::<T>(reader);
            while left > 0 {
                definitions.clear();
                values.clear();
                let (records, ..) = reader
                    .read_records(
                        left.min(CHUNK),
                        levels.then_some(&mut definitions),
                        None,
                        &mut values,
                    )
                    .map_err(unreadable)?;
                if records == 0 {
                    return Err(invalid(format!("`{}` is cut short", column.path())));
                }
                if !levels {
                    definitions.resize(records, 0);
                }
                read(&definitions, &values)?;
                left = left.saturating_sub(records);
                total += records;
            }
        }
        if total != self.rows {
            return Err(invalid(format!("`{}` is cut short", column.path())));
        }
        Ok(())
    }

    /// The values of a column at each row, none where it has none, given to `each` in turn
    fn each<T: DataType>(
        &self,
        place: usize,
        mut each: impl FnMut(usize, u16, Option<&T::T>) -> Result<(), FileError>,
    ) -> Result<(), FileError> {
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let full = schema.column(place).max_def_level();
        let mut row = 0;
        self.chunks::<T>(place, |definitions, values| {
            let mut values = values.iter();
            for &level in definitions {
                let level = u16::try_from(level).unwrap_or_default();
                let value = if level == full as u16 {
                    values.next()
                } else {
                    None
                };
                each(row, level, value)?;
                row += 1;
            }
            Ok(())
        })
    }

    /// The stream and the time of each row
    fn rows(&self) -> Result<Rows, FileError> {
        let mut rows = Rows {
            names: Vec::new(),
            of: Vec::with_capacity(self.rows),
            t: Vec::with_capacity(self.rows),
        };
        let place = self.place(footer::STREAM)?;
        self.each::<ByteArrayType>(place, |_, _, name| {
            let name = name.ok_or_else(|| invalid("a row has no stream"))?;
            let name = String::from_utf8_lossy(name.data());
            let last = rows.of.last().map(|&s| &rows.names[s as usize]);
            let stream = match last.filter(|last| **last == name) {
                Some(_) => *rows.of.last().unwrap_or(&0),
                None => match rows.stream(&name) {
                    Some(stream) => stream as u32,
                    None if rows.names.len() < MAX_STREAMS => {
                        rows.names.push(name.into_owned());
                        (rows.names.len() - 1) as u32
                    }
                    None => return Err(invalid("too many streams")),
                },
            };
            rows.of.push(stream);
            Ok(())
        })?;
        self.each::<Int64Type>(self.place(footer::T)?, |_, _, t| {
            // In microseconds: the model keeps them so, which this gives back to the last bit
            let t = t.map(|&t| t as f64 / 1e6).filter(|t| t.abs() <= MAX_TIME);
            rows.t.push(t.ok_or_else(|| invalid("a row has no time"))?);
            Ok(())
        })?;
        Ok(rows)
    }

    /// A sampled channel, at the records of its stream
    fn series(&self, id: &str, rows: &Rows, stream: usize) -> Result<Values, FileError> {
        let place = self.place(id)?;
        Ok(match self.physical(place) {
            Physical::DOUBLE => {
                Values::F64(self.sampled::<DoubleType, _>(place, rows, stream, f64::NAN, |v| v)?)
            }
            // Whole numbers, as other tools write a count: in full, past what a float holds
            Physical::INT32 => Values::F64(self.sampled::<Int32Type, _>(
                place,
                rows,
                stream,
                f64::NAN,
                f64::from,
            )?),
            Physical::INT64 => {
                Values::F64(
                    self.sampled::<Int64Type, _>(place, rows, stream, f64::NAN, |v| v as f64)?,
                )
            }
            _ => Values::F32(self.sampled::<FloatType, _>(place, rows, stream, f32::NAN, |v| v)?),
        })
    }

    /// The numbers of a column at the records of a stream, `none` where it has none
    fn sampled<T: DataType, V: Copy>(
        &self,
        place: usize,
        rows: &Rows,
        stream: usize,
        none: V,
        number: impl Fn(T::T) -> V,
    ) -> Result<Vec<V>, FileError>
    where
        T::T: Copy,
    {
        let mut values = Vec::new();
        self.each::<T>(place, |row, _, value| {
            if rows.of[row] as usize == stream {
                values.push(value.copied().map_or(none, &number));
            }
            Ok(())
        })?;
        Ok(values)
    }

    /// A state, at the records of its stream: each tells its new value by its label
    fn states(
        &self,
        id: &str,
        rows: &Rows,
        stream: usize,
        values: &[StateValue],
    ) -> Result<States, FileError> {
        let many = || invalid(format!("`{id}` has too many values"));
        let mut places: BTreeMap<Vec<u8>, u16> = values
            .iter()
            .enumerate()
            .filter_map(|(i, value)| {
                Some((value.label.clone().into_bytes(), u16::try_from(i).ok()?))
            })
            .collect();
        let mut states = States {
            t: Vec::new(),
            changes: Vec::new(),
            values: values.to_vec(),
        };
        self.each::<ByteArrayType>(self.place(id)?, |row, _, label| {
            if rows.of[row] as usize != stream {
                return Ok(());
            }
            // A record without a value changes nothing
            let Some(label) = label else {
                return Ok(());
            };
            let value = match places.get(label.data()) {
                Some(&value) => value,
                // One the footer doesn't describe
                None => {
                    let place = u16::try_from(states.values.len()).map_err(|_| many())?;
                    let label = label.data();
                    let text = String::from_utf8_lossy(label);
                    let value = StateValue::new(text, StateCategory::Other);
                    states.values.push(value);
                    places.insert(label.to_vec(), place);
                    place
                }
            };
            if states.changes.last() != Some(&value) {
                states.t.push(rows.t[row]);
                states.changes.push(value);
            }
            Ok(())
        })?;
        Ok(states)
    }

    /// The records of a records channel, a field per field of its struct; none when the file has
    /// no field of it
    fn records(&self, id: &str, rows: &Rows, stream: usize) -> Result<Option<Records>, FileError> {
        let prefix = format!("{id}.");
        let fields: Vec<(String, usize)> = self
            .places
            .iter()
            .filter_map(|(path, &place)| {
                let name = path.strip_prefix(&prefix)?;
                (!name.contains('.')).then(|| (name.to_owned(), place))
            })
            .collect();
        let schema = self.reader.metadata().file_metadata().schema_descr();
        let mine: Vec<usize> = rows.of(stream).collect();
        let mut records = Records {
            t: mine.iter().map(|&row| rows.t[row]).collect(),
            fields: BTreeMap::new(),
            // Until a field tells that a row has a record
            none: vec![true; mine.len()],
        };
        let mut read = false;
        for (name, place) in fields {
            if schema.column(place).max_def_level() != 2 {
                return Err(invalid(format!(
                    "`{id}.{name}` isn't the field of a struct"
                )));
            }
            // The rank of each row in the stream
            let mut rank = 0;
            let mut field = |level: u16, row: usize| -> Option<usize> {
                if rows.of[row] as usize != stream {
                    return None;
                }
                let at = rank;
                rank += 1;
                if level >= 1 {
                    records.none[at] = false;
                }
                Some(at)
            };
            let field = match self.physical(place) {
                Physical::DOUBLE => {
                    let mut values = vec![None; mine.len()];
                    self.each::<DoubleType>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] = value.copied();
                        }
                        Ok(())
                    })?;
                    Field::Number(values)
                }
                Physical::FLOAT => {
                    let mut values = vec![None; mine.len()];
                    self.each::<FloatType>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] = value.map(|&v| f64::from(v));
                        }
                        Ok(())
                    })?;
                    Field::Number(values)
                }
                Physical::INT64 => {
                    let mut values = vec![None; mine.len()];
                    self.each::<Int64Type>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] = value.copied();
                        }
                        Ok(())
                    })?;
                    Field::Integer(values)
                }
                Physical::INT32 => {
                    let mut values = vec![None; mine.len()];
                    self.each::<Int32Type>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] = value.map(|&v| i64::from(v));
                        }
                        Ok(())
                    })?;
                    Field::Integer(values)
                }
                Physical::BYTE_ARRAY if !self.is_text(place) => {
                    let mut values = vec![None; mine.len()];
                    self.each::<ByteArrayType>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] = value.map(|bytes| Arc::from(bytes.data()));
                        }
                        Ok(())
                    })?;
                    Field::Bytes(values)
                }
                Physical::BYTE_ARRAY => {
                    let mut values = vec![None; mine.len()];
                    self.each::<ByteArrayType>(place, |row, level, value| {
                        if let Some(at) = field(level, row) {
                            values[at] =
                                value.map(|text| Arc::from(String::from_utf8_lossy(text.data())));
                        }
                        Ok(())
                    })?;
                    Field::Text(values)
                }
                // A field of a kind this version doesn't know
                _ => continue,
            };
            read = true;
            records.fields.insert(name, field);
        }
        Ok(read.then_some(records))
    }
}
