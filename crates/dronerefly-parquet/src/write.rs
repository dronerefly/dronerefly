//! Writes a flight file.

use std::collections::HashSet;
use std::sync::Arc;

use dronerefly_model::{Channel, Event, FlightLog, Series, States, Traffic};
use parquet::basic::{
    Compression, ConvertedType, Encoding, GzipLevel, LogicalType, Repetition, TimeUnit,
    Type as Physical,
};
use parquet::data_type::{ByteArray, ByteArrayType, DoubleType, FloatType, Int32Type, Int64Type};
use parquet::errors::ParquetError;
use parquet::file::metadata::KeyValue;
use parquet::file::properties::{EnabledStatistics, WriterProperties, WriterPropertiesBuilder};
use parquet::file::writer::{SerializedColumnWriter, SerializedFileWriter};
use parquet::schema::types::{ColumnPath, Type, TypePtr};
use serde::Serialize;

use crate::footer::{self, ColumnInfo, Columns};
use crate::{FileError, VERSION};

/// A sampled channel goes in a dictionary when a value comes back at least this many times, on
/// average: the settings, the levels in whole percents. The others are smaller split by bytes.
const REPEATS: usize = 4;

/// Name and version of this writer
const WRITER: &str = concat!("dronerefly-parquet ", env!("CARGO_PKG_VERSION"));

impl From<ParquetError> for FileError {
    fn from(error: ParquetError) -> Self {
        FileError::Write(error.to_string())
    }
}

impl From<serde_json::Error> for FileError {
    fn from(error: serde_json::Error) -> Self {
        FileError::Write(error.to_string())
    }
}

/// The flight file of a flight
pub fn write(flight: &FlightLog) -> Result<Vec<u8>, FileError> {
    let frames = flight.timeline.len();
    if frames == 0 {
        return Err(FileError::NoFrames);
    }
    let mut table = Table::new()?;
    let mut columns = Columns::new();

    table.split(footer::T);
    table
        .fields
        .push(primitive(footer::T, &Values::F64(vec![]), false)?);
    table
        .columns
        .push(Column::required(Values::F64(flight.timeline.t.clone())));
    if let Some(start) = flight.timeline.start {
        let start = start.timestamp_millis();
        let times = flight.timeline.t.iter();
        let times = times.map(|t| start.saturating_add((t * 1000.0).round() as i64));
        table.encode(footer::TIME, Encoding::DELTA_BINARY_PACKED);
        table.fields.push(Arc::new(
            Type::primitive_type_builder(footer::TIME, Physical::INT64)
                .with_repetition(Repetition::OPTIONAL)
                .with_logical_type(Some(LogicalType::timestamp(true, TimeUnit::MILLIS)))
                .build()?,
        ));
        table.columns.push(Column {
            values: Values::I64(times.collect()),
            definitions: Some(vec![1; frames]),
            repetitions: None,
        });
    }
    for (channel, series) in &flight.series {
        let computed = flight.is_computed(*channel);
        columns.insert(channel.id(), info(*channel, footer::SAMPLED, computed));
        table.series(&channel.id(), series)?;
    }
    for (channel, states) in &flight.states {
        let mut info = info(*channel, footer::STATE, false);
        info.values.clone_from(&states.values);
        columns.insert(channel.id(), info);
        table.states(&channel.id(), states, frames)?;
    }
    table.events(flight)?;
    table.traffic(flight)?;

    let mut entries = vec![
        (footer::FORMAT, format!("{}.{}", VERSION.0, VERSION.1)),
        (footer::META, serde_json::to_string(&flight.meta)?),
        (footer::COLUMNS, serde_json::to_string(&columns)?),
        (footer::SUMMARY, serde_json::to_string(&flight.summary)?),
    ];
    if let Some(start) = flight.timeline.start {
        entries.push((footer::START, start.to_rfc3339()));
    }
    table.write(entries)
}

fn info(channel: Channel, kind: &str, computed: bool) -> ColumnInfo {
    ColumnInfo {
        kind: kind.to_owned(),
        label: channel.label(),
        unit: channel.info().unit.to_owned(),
        computed,
        values: Vec::new(),
    }
}

/// The values of a column, without the missing ones
enum Values {
    F64(Vec<f64>),
    F32(Vec<f32>),
    I64(Vec<i64>),
    I32(Vec<i32>),
    Text(Vec<ByteArray>),
}

/// A column, with which of its values are there and, in a list, which start a row
struct Column {
    values: Values,
    definitions: Option<Vec<i16>>,
    repetitions: Option<Vec<i16>>,
}

impl Column {
    fn required(values: Values) -> Self {
        Column {
            values,
            definitions: None,
            repetitions: None,
        }
    }

    fn write(&self, mut writer: SerializedColumnWriter<'_>) -> Result<(), ParquetError> {
        let definitions = self.definitions.as_deref();
        let repetitions = self.repetitions.as_deref();
        macro_rules! batch {
            ($type:ty, $values:expr) => {
                writer
                    .typed::<$type>()
                    .write_batch($values, definitions, repetitions)?
            };
        }
        match &self.values {
            Values::F64(values) => batch!(DoubleType, values),
            Values::F32(values) => batch!(FloatType, values),
            Values::I64(values) => batch!(Int64Type, values),
            Values::I32(values) => batch!(Int32Type, values),
            Values::Text(values) => batch!(ByteArrayType, values),
        };
        writer.close()
    }
}

/// A field of the type of its values
fn primitive(name: &str, values: &Values, optional: bool) -> Result<TypePtr, ParquetError> {
    let physical = match values {
        Values::F64(_) => Physical::DOUBLE,
        Values::F32(_) => Physical::FLOAT,
        Values::I64(_) => Physical::INT64,
        Values::I32(_) => Physical::INT32,
        Values::Text(_) => Physical::BYTE_ARRAY,
    };
    let text = matches!(values, Values::Text(_));
    Ok(Arc::new(
        Type::primitive_type_builder(name, physical)
            .with_repetition(if optional {
                Repetition::OPTIONAL
            } else {
                Repetition::REQUIRED
            })
            .with_logical_type(text.then_some(LogicalType::String))
            .build()?,
    ))
}

/// The columns being gathered
struct Table {
    fields: Vec<TypePtr>,
    columns: Vec<Column>,
    properties: WriterPropertiesBuilder,
}

impl Table {
    fn new() -> Result<Self, ParquetError> {
        Ok(Table {
            fields: Vec::new(),
            columns: Vec::new(),
            properties: WriterProperties::builder()
                .set_created_by(WRITER.to_owned())
                .set_compression(Compression::GZIP(GzipLevel::try_new(6)?))
                // They help to skip parts of large files: a flight is read whole
                .set_statistics_enabled(EnabledStatistics::None)
                .set_offset_index_disabled(true),
        })
    }

    /// Encodes a column so, rather than in a dictionary
    fn encode(&mut self, name: &str, encoding: Encoding) {
        let path = ColumnPath::new(vec![name.to_owned()]);
        let properties = std::mem::take(&mut self.properties);
        self.properties = properties
            .set_column_dictionary_enabled(path.clone(), false)
            .set_column_encoding(path, encoding);
    }

    fn split(&mut self, name: &str) {
        self.encode(name, Encoding::BYTE_STREAM_SPLIT);
    }

    /// Adds a column with a value per frame, or none
    fn optional(
        &mut self,
        name: &str,
        values: Values,
        present: impl Iterator<Item = bool>,
    ) -> Result<(), ParquetError> {
        self.fields.push(primitive(name, &values, true)?);
        self.columns.push(Column {
            values,
            definitions: Some(present.map(i16::from).collect()),
            repetitions: None,
        });
        Ok(())
    }

    fn series(&mut self, id: &str, series: &Series) -> Result<(), ParquetError> {
        let distinct: HashSet<u64> = series.iter().map(f64::to_bits).collect();
        if distinct.len() * REPEATS > series.len() {
            self.split(id);
        }
        let values = match series {
            Series::F64(values) => {
                Values::F64(values.iter().copied().filter(|v| !v.is_nan()).collect())
            }
            Series::F32(values) => {
                Values::F32(values.iter().copied().filter(|v| !v.is_nan()).collect())
            }
        };
        self.optional(id, values, series.iter().map(|v| !v.is_nan()))
    }

    fn states(&mut self, id: &str, states: &States, frames: usize) -> Result<(), ParquetError> {
        // The index of the value at each frame: none before the first change
        let mut indexes = vec![None; frames];
        for (i, &(start, value)) in states.transitions.iter().enumerate() {
            let next = states.transitions.get(i + 1);
            let end = next.map_or(frames, |(end, _)| *end as usize);
            indexes[start as usize..end].fill(Some(value));
        }
        let labels: Vec<ByteArray> = states.values.iter().map(|v| text(&v.label)).collect();
        let present = || indexes.iter().map(Option::is_some);
        let known = || indexes.iter().flatten();
        let values = known().map(|&i| labels[usize::from(i)].clone());
        self.optional(id, Values::Text(values.collect()), present())?;
        if footer::ambiguous(&states.values) {
            let values = known().map(|&i| i32::from(i)).collect();
            self.optional(&footer::value_column(id), Values::I32(values), present())?;
        }
        Ok(())
    }

    fn events(&mut self, flight: &FlightLog) -> Result<(), FileError> {
        let rows = flight.events.iter().map(|event| row(flight, event.t));
        let mut list = List::new(flight.timeline.len(), rows.collect());
        let events = || flight.events.iter();
        let of = |get: fn(&Event) -> Option<String>| events().map(get);
        list.required("t", Values::F64(events().map(|e| e.t).collect()))?;
        list.texts("kind", of(|e| name(&e.kind)))?;
        list.texts("severity", of(|e| name(&e.severity)))?;
        list.texts("message", of(|e| e.message.clone()))?;
        list.numbers("value", events().map(|e| e.value.map(|(_, value)| value)))?;
        list.texts(
            "unit",
            of(|e| e.value.map(|(quantity, _)| quantity.unit().to_owned())),
        )?;
        let counts = events().map(|e| i64::from(e.count));
        list.required("count", Values::I64(counts.collect()))?;
        list.texts("origin", of(|e| name(&e.origin)))?;
        self.list(footer::EVENTS, list)
    }

    fn traffic(&mut self, flight: &FlightLog) -> Result<(), FileError> {
        // A report without aircraft tells that none is around any more: it keeps an entry, with its
        // time alone
        let mut entries: Vec<(f64, Option<&Traffic>)> = Vec::new();
        for report in &flight.traffic {
            if report.records.is_empty() {
                entries.push((report.t, None));
            }
            entries.extend(
                report
                    .records
                    .iter()
                    .map(|aircraft| (report.t, Some(aircraft))),
            );
        }
        let rows = entries.iter().map(|(t, _)| row(flight, *t)).collect();
        let mut list = List::new(flight.timeline.len(), rows);
        let texts =
            |get: fn(&Traffic) -> Option<String>| entries.iter().map(move |(_, a)| get((*a)?));
        let numbers =
            |get: fn(&Traffic) -> Option<f64>| entries.iter().map(move |(_, a)| get((*a)?));
        list.required("t", Values::F64(entries.iter().map(|(t, _)| *t).collect()))?;
        list.texts("id", texts(|a| Some(a.id.clone())))?;
        list.texts("id_type", texts(|a| name(&a.id_type)))?;
        list.texts(
            "source",
            texts(|a| a.source.and_then(|source| name(&source))),
        )?;
        list.numbers("latitude", numbers(|a| Some(a.latitude)))?;
        list.numbers("longitude", numbers(|a| Some(a.longitude)))?;
        list.numbers("height_above_drone", numbers(|a| a.height_above_drone))?;
        list.numbers("altitude_msl", numbers(|a| a.altitude_msl))?;
        list.numbers("heading", numbers(|a| a.heading))?;
        list.numbers("horizontal_speed", numbers(|a| a.horizontal_speed))?;
        list.numbers("distance", numbers(|a| a.distance))?;
        list.texts(
            "severity",
            texts(|a| a.severity.and_then(|severity| name(&severity))),
        )?;
        self.list(footer::TRAFFIC, list)
    }

    /// Adds a list, none when it is empty
    fn list(&mut self, name: &str, list: List) -> Result<(), FileError> {
        if list.rows.is_empty() {
            return Ok(());
        }
        let element = Type::group_type_builder("element")
            .with_repetition(Repetition::REQUIRED)
            .with_fields(list.fields)
            .build()?;
        let entries = Type::group_type_builder("list")
            .with_repetition(Repetition::REPEATED)
            .with_fields(vec![Arc::new(element)])
            .build()?;
        self.fields.push(Arc::new(
            Type::group_type_builder(name)
                .with_repetition(Repetition::OPTIONAL)
                .with_fields(vec![Arc::new(entries)])
                .with_logical_type(Some(LogicalType::List))
                .with_converted_type(ConvertedType::LIST)
                .build()?,
        ));
        self.columns.extend(list.columns);
        Ok(())
    }

    fn write(self, footer: Vec<(&str, String)>) -> Result<Vec<u8>, FileError> {
        let schema = Type::group_type_builder("flight")
            .with_fields(self.fields)
            .build()?;
        let footer = footer.into_iter();
        let footer = footer.map(|(key, value)| KeyValue::new(key.to_owned(), value));
        let properties = self
            .properties
            .set_key_value_metadata(Some(footer.collect()))
            .build();
        let mut file =
            SerializedFileWriter::new(Vec::new(), Arc::new(schema), Arc::new(properties))?;
        let mut rows = file.next_row_group()?;
        for column in &self.columns {
            let writer = rows
                .next_column()?
                .ok_or_else(|| FileError::Write("a column is missing in the schema".into()))?;
            column.write(writer)?;
        }
        rows.close()?;
        Ok(file.into_inner()?)
    }
}

/// The row of what happens at `t`: that of the frame before it, the first one before them all
fn row(flight: &FlightLog, t: f64) -> usize {
    flight.timeline.frame_at(t).unwrap_or(0)
}

/// A list of records on the rows, a column per field
struct List {
    frames: usize,
    /// The row of each record, in order
    rows: Vec<usize>,
    fields: Vec<TypePtr>,
    columns: Vec<Column>,
}

impl List {
    fn new(frames: usize, rows: Vec<usize>) -> Self {
        List {
            frames,
            rows,
            fields: Vec::new(),
            columns: Vec::new(),
        }
    }

    fn required(&mut self, name: &str, values: Values) -> Result<(), ParquetError> {
        self.push(name, values, None)
    }

    fn numbers(
        &mut self,
        name: &str,
        values: impl Iterator<Item = Option<f64>>,
    ) -> Result<(), ParquetError> {
        let values: Vec<_> = values.collect();
        let present = values.iter().map(Option::is_some).collect();
        let values = Values::F64(values.into_iter().flatten().collect());
        self.push(name, values, Some(present))
    }

    fn texts(
        &mut self,
        name: &str,
        values: impl Iterator<Item = Option<String>>,
    ) -> Result<(), ParquetError> {
        let values: Vec<_> = values.collect();
        let present = values.iter().map(Option::is_some).collect();
        let values = values.iter().flatten().map(|value| text(value));
        self.push(name, Values::Text(values.collect()), Some(present))
    }

    /// Adds a field: `present` tells the records that have it, all of them for a required one
    fn push(
        &mut self,
        name: &str,
        values: Values,
        present: Option<Vec<bool>>,
    ) -> Result<(), ParquetError> {
        self.fields
            .push(primitive(name, &values, present.is_some())?);
        let (mut definitions, mut repetitions) = (Vec::new(), Vec::new());
        let mut record = 0;
        for row in 0..self.frames {
            let first = record;
            while self.rows.get(record) == Some(&row) {
                // 2 for the record, 3 for its field when it may be missing
                let there = present.as_ref().is_some_and(|present| present[record]);
                definitions.push(2 + i16::from(there));
                repetitions.push(i16::from(record > first));
                record += 1;
            }
            if record == first {
                definitions.push(0);
                repetitions.push(0);
            }
        }
        self.columns.push(Column {
            values,
            definitions: Some(definitions),
            repetitions: Some(repetitions),
        });
        Ok(())
    }
}

fn text(value: &str) -> ByteArray {
    ByteArray::from(value)
}

/// The name of a value of an enum, as in JSON
fn name(value: &impl Serialize) -> Option<String> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => Some(name),
        _ => None,
    }
}
