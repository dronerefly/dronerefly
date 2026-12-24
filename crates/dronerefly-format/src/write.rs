//! Writes a flight file.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use dronerefly_model::{Channel, Field, Flight, Records, Stream, StreamData, Values};
use parquet::basic::{Compression, Encoding, GzipLevel, LogicalType, Repetition, Type as Physical};
use parquet::data_type::{ByteArray, ByteArrayType, DoubleType, FloatType, Int64Type};
use parquet::errors::ParquetError;
use parquet::file::metadata::KeyValue;
use parquet::file::properties::{EnabledStatistics, WriterProperties, WriterPropertiesBuilder};
use parquet::file::writer::{SerializedColumnWriter, SerializedFileWriter};
use parquet::schema::types::{ColumnPath, Type, TypePtr};

use crate::footer::{self, ColumnInfo, Columns, Streams};
use crate::{FileError, VERSION};

/// A sampled channel goes in a dictionary when a value comes back at least this many times, on
/// average: the settings, the levels in whole percents. The others are smaller split by bytes.
const REPEATS: usize = 4;

/// Name and version of this writer
const WRITER: &str = concat!("dronerefly-format ", env!("CARGO_PKG_VERSION"));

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

/// The flight file of a flight: a row per record of a stream, a stream after another, of what the
/// log recorded only
pub fn write(flight: &Flight) -> Result<Vec<u8>, FileError> {
    let data = flight.data();
    // The streams with records, and the rows of each
    let mut streams: Vec<(&Stream, Range<usize>)> = Vec::new();
    let mut rows = 0;
    for stream in data.streams.iter().filter(|s| !s.is_empty()) {
        streams.push((stream, rows..rows + stream.len()));
        rows += stream.len();
    }
    if rows == 0 {
        return Err(FileError::NoRecords);
    }
    let layout = Layout { streams, rows };
    let mut file = File::new()?;
    let mut columns = Columns::new();

    file.add(
        required(footer::STREAM, Physical::BYTE_ARRAY, true)?,
        Source::Stream,
    );
    file.encode(footer::T, Encoding::DELTA_BINARY_PACKED);
    file.add(required(footer::T, Physical::INT64, false)?, Source::T);
    for (index, (stream, _)) in layout.streams.iter().enumerate() {
        match &stream.data {
            StreamData::Sampled { series, .. } => {
                for (&channel, series) in series {
                    let mut info = info(channel, footer::SAMPLED);
                    info.stream.clone_from(&stream.name);
                    columns.insert(channel.id(), info);
                    let distinct: HashSet<u64> = series.iter().map(f64::to_bits).collect();
                    if distinct.len() * REPEATS > series.len() {
                        file.split(&channel.id());
                    }
                    let physical = match series {
                        Values::F64(_) => Physical::DOUBLE,
                        Values::F32(_) => Physical::FLOAT,
                    };
                    let field = optional(&channel.id(), physical, false)?;
                    file.add(field, Source::Sampled { index, channel });
                }
            }
            StreamData::State { channel, states } => {
                let mut info = info(*channel, footer::STATE);
                info.values.clone_from(&states.values);
                columns.insert(channel.id(), info);
                let field = optional(&channel.id(), Physical::BYTE_ARRAY, true)?;
                file.add(field, Source::State { index });
            }
            StreamData::Records { channel, records } => {
                let mut info = info(*channel, footer::RECORDS);
                let mut fields = Vec::new();
                for (name, field) in &records.fields {
                    // The fields of the specification's channels are in it
                    if matches!(channel, Channel::Custom(_)) {
                        let described = footer::FieldInfo {
                            label: name.clone(),
                            unit: String::new(),
                        };
                        info.fields.insert(name.clone(), described);
                    }
                    let (physical, text) = match field {
                        Field::Number(_) => (Physical::DOUBLE, false),
                        Field::Integer(_) => (Physical::INT64, false),
                        Field::Text(_) => (Physical::BYTE_ARRAY, true),
                        Field::Bytes(_) => (Physical::BYTE_ARRAY, false),
                    };
                    if matches!(field, Field::Bytes(_)) {
                        file.store(&channel.id(), name);
                    }
                    fields.push(optional(name, physical, text)?);
                    file.columns.push(Source::Field {
                        index,
                        name: name.clone(),
                    });
                }
                columns.insert(channel.id(), info);
                // Records without fields can't make a struct: their times are lost
                if fields.is_empty() {
                    continue;
                }
                file.fields.push(Arc::new(
                    Type::group_type_builder(&channel.id())
                        .with_repetition(Repetition::OPTIONAL)
                        .with_fields(fields)
                        .build()?,
                ));
            }
        }
    }

    let mut entries = vec![
        (footer::FORMAT, format!("{}.{}", VERSION.0, VERSION.1)),
        (footer::META, serde_json::to_string(&flight.meta)?),
        (footer::COLUMNS, serde_json::to_string(&columns)?),
        (footer::SUMMARY, serde_json::to_string(&flight.summary)?),
    ];
    // The streams thinned to fit in memory
    let streams: Streams = layout
        .streams
        .iter()
        .filter_map(|(stream, _)| {
            let info = footer::StreamInfo {
                label: String::new(),
                original_rate: Some(stream.original_rate?),
            };
            Some((stream.name.clone(), info))
        })
        .collect();
    if !streams.is_empty() {
        entries.push((footer::STREAMS, serde_json::to_string(&streams)?));
    }
    if let Some(start) = flight.start {
        let start = start.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
        entries.push((footer::START, start));
    }
    file.write(&layout, entries)
}

/// What a column is: the label and the unit only for a channel that isn't in the specification,
/// as a reader knows the others
fn info(channel: Channel, kind: &str) -> ColumnInfo {
    let custom = matches!(channel, Channel::Custom(_));
    ColumnInfo {
        kind: kind.to_owned(),
        stream: String::new(),
        label: if custom {
            channel.label()
        } else {
            String::new()
        },
        unit: if custom {
            channel.info().unit.to_owned()
        } else {
            String::new()
        },
        computed: false,
        values: Vec::new(),
        fields: Default::default(),
    }
}

/// The streams written, and the rows of each
struct Layout<'a> {
    streams: Vec<(&'a Stream, Range<usize>)>,
    rows: usize,
}

/// What a column of the file is made of
enum Source {
    Stream,
    T,
    Sampled { index: usize, channel: Channel },
    State { index: usize },
    Field { index: usize, name: String },
}

/// The values of a column, without the missing ones
enum ColumnValues {
    F64(Vec<f64>),
    F32(Vec<f32>),
    I64(Vec<i64>),
    Bytes(Vec<ByteArray>),
}

/// A column: its values, and which rows have one when it may be missing
struct Column {
    values: ColumnValues,
    definitions: Option<Vec<i16>>,
}

impl Column {
    fn write(&self, mut writer: SerializedColumnWriter<'_>) -> Result<(), ParquetError> {
        let definitions = self.definitions.as_deref();
        macro_rules! batch {
            ($type:ty, $values:expr) => {
                writer
                    .typed::<$type>()
                    .write_batch($values, definitions, None)?
            };
        }
        match &self.values {
            ColumnValues::F64(values) => batch!(DoubleType, values),
            ColumnValues::F32(values) => batch!(FloatType, values),
            ColumnValues::I64(values) => batch!(Int64Type, values),
            ColumnValues::Bytes(values) => batch!(ByteArrayType, values),
        };
        writer.close()
    }
}

fn primitive(
    name: &str,
    physical: Physical,
    text: bool,
    repetition: Repetition,
) -> Result<TypePtr, ParquetError> {
    Ok(Arc::new(
        Type::primitive_type_builder(name, physical)
            .with_repetition(repetition)
            .with_logical_type(text.then_some(LogicalType::String))
            .build()?,
    ))
}

fn required(name: &str, physical: Physical, text: bool) -> Result<TypePtr, ParquetError> {
    primitive(name, physical, text, Repetition::REQUIRED)
}

fn optional(name: &str, physical: Physical, text: bool) -> Result<TypePtr, ParquetError> {
    primitive(name, physical, text, Repetition::OPTIONAL)
}

/// The file being laid out: its fields, and what each column is made of, in the same order
struct File {
    fields: Vec<TypePtr>,
    columns: Vec<Source>,
    properties: WriterPropertiesBuilder,
}

impl File {
    fn new() -> Result<Self, ParquetError> {
        Ok(File {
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

    fn add(&mut self, field: TypePtr, source: Source) {
        self.fields.push(field);
        self.columns.push(source);
    }

    /// Encodes a column so, rather than in a dictionary
    fn encode(&mut self, name: &str, encoding: Encoding) {
        let path = ColumnPath::new(vec![name.to_owned()]);
        let properties = std::mem::take(&mut self.properties);
        self.properties = properties
            .set_column_dictionary_enabled(path.clone(), false)
            .set_column_encoding(path, encoding);
    }

    /// Stores a field of files as they are: images are compressed already
    fn store(&mut self, channel: &str, field: &str) {
        let path = ColumnPath::new(vec![channel.to_owned(), field.to_owned()]);
        let properties = std::mem::take(&mut self.properties);
        self.properties = properties
            .set_column_dictionary_enabled(path.clone(), false)
            .set_column_compression(path, Compression::UNCOMPRESSED);
    }

    /// Splits the bytes of a column of numbers
    fn split(&mut self, name: &str) {
        self.encode(name, Encoding::BYTE_STREAM_SPLIT);
    }

    /// Writes the columns one after the other, each made when its turn comes
    fn write(self, layout: &Layout, footer: Vec<(&str, String)>) -> Result<Vec<u8>, FileError> {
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
        for source in &self.columns {
            let writer = rows
                .next_column()?
                .ok_or_else(|| FileError::Write("a column is missing in the schema".into()))?;
            column(layout, source).write(writer)?;
        }
        rows.close()?;
        Ok(file.into_inner()?)
    }
}

/// A column, made of its streams
fn column(layout: &Layout, source: &Source) -> Column {
    let all = || layout.streams.iter();
    match source {
        Source::Stream => {
            let names = all().flat_map(|(stream, rows)| {
                std::iter::repeat_n(ByteArray::from(stream.name.as_str()), rows.len())
            });
            Column {
                values: ColumnValues::Bytes(names.collect()),
                definitions: None,
            }
        }
        // In microseconds, which the model keeps them to
        Source::T => {
            let times = all().flat_map(|(s, _)| s.t().iter());
            Column {
                values: ColumnValues::I64(times.map(|t| (t * 1e6).round() as i64).collect()),
                definitions: None,
            }
        }
        Source::Sampled { index, channel } => {
            let (stream, rows) = &layout.streams[*index];
            let series = &stream.series().expect("a sampled stream")[channel];
            let present = series.iter().map(|v| !v.is_nan());
            let definitions = spread(layout, rows, present);
            let values = match series {
                Values::F64(values) => {
                    ColumnValues::F64(values.iter().copied().filter(|v| !v.is_nan()).collect())
                }
                Values::F32(values) => {
                    ColumnValues::F32(values.iter().copied().filter(|v| !v.is_nan()).collect())
                }
            };
            Column {
                values,
                definitions: Some(definitions),
            }
        }
        Source::State { index } => {
            let (stream, rows) = &layout.streams[*index];
            let StreamData::State { states, .. } = &stream.data else {
                unreachable!("a state stream")
            };
            let labels: Vec<ByteArray> = states
                .values
                .iter()
                .map(|value| ByteArray::from(value.label.as_str()))
                .collect();
            let values = states
                .changes
                .iter()
                .map(|&i| labels[usize::from(i)].clone());
            Column {
                values: ColumnValues::Bytes(values.collect()),
                definitions: Some(spread(layout, rows, states.changes.iter().map(|_| true))),
            }
        }
        Source::Field { index, name } => {
            let (stream, rows) = &layout.streams[*index];
            let StreamData::Records { records, .. } = &stream.data else {
                unreachable!("a records stream")
            };
            field(layout, rows, records, &records.fields[name])
        }
    }
}

/// The levels of a column on the rows of one stream: 1 where it has a value, 0 elsewhere
fn spread(layout: &Layout, rows: &Range<usize>, present: impl Iterator<Item = bool>) -> Vec<i16> {
    let mut definitions = vec![0; layout.rows];
    for (level, there) in definitions[rows.clone()].iter_mut().zip(present) {
        *level = i16::from(there);
    }
    definitions
}

/// A field of records, in the struct of its channel: 0 where there is no record, 1 for a record
/// without the field, 2 for its value
fn field(layout: &Layout, rows: &Range<usize>, records: &Records, field: &Field) -> Column {
    let record = |row: usize| !records.none.get(row).copied().unwrap_or(false);
    let present = |row: usize| match field {
        Field::Number(values) => values[row].is_some(),
        Field::Integer(values) => values[row].is_some(),
        Field::Text(values) => values[row].is_some(),
        Field::Bytes(values) => values[row].is_some(),
    };
    let mut definitions = vec![0; layout.rows];
    for (row, level) in definitions[rows.clone()].iter_mut().enumerate() {
        if record(row) {
            *level = 1 + i16::from(present(row));
        }
    }
    let rows = || (0..records.len()).filter(|&row| record(row));
    let values = match field {
        Field::Number(values) => ColumnValues::F64(rows().filter_map(|row| values[row]).collect()),
        Field::Integer(values) => ColumnValues::I64(rows().filter_map(|row| values[row]).collect()),
        Field::Text(values) => ColumnValues::Bytes(
            rows()
                .filter_map(|row| values[row].as_deref().map(ByteArray::from))
                .collect(),
        ),
        Field::Bytes(values) => ColumnValues::Bytes(
            rows()
                .filter_map(|row| values[row].as_deref().map(|v| ByteArray::from(v.to_vec())))
                .collect(),
        ),
    };
    Column {
        values,
        definitions: Some(definitions),
    }
}
