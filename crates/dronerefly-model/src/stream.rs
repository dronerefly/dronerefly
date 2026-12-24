//! Streams: the records of channels at their own times. A sampled stream holds channels recorded
//! together, a state stream the changes of one state, a records stream the records of one records
//! channel.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Channel, ChannelKind, Event, Media, Report, States, Timeline, Values};

/// Records of channels at their own times
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// For a state or a records stream, its channel's id; for a sampled one, the name of what
    /// recorded its channels together: `frames`, `gps`, `attitude`, `main`
    pub name: String,
    pub data: StreamData,
    /// The records a second of the log, for a sampled stream thinned to fit in memory: see
    /// [`crate::budget`]
    pub original_rate: Option<f64>,
}

/// What a stream holds, by the kind of its channels
#[derive(Debug, Clone, PartialEq)]
pub enum StreamData {
    /// Channels recorded together, one value per record each
    Sampled {
        timeline: Timeline,
        series: BTreeMap<Channel, Values>,
    },
    /// The changes of one state channel
    State { channel: Channel, states: States },
    /// The records of one records channel
    Records { channel: Channel, records: Records },
}

impl Stream {
    /// A sampled stream: its channels, one value per time of `t`
    pub fn sampled(
        name: impl Into<String>,
        t: Vec<f64>,
        series: BTreeMap<Channel, Values>,
    ) -> Self {
        Stream {
            name: name.into(),
            data: StreamData::Sampled {
                timeline: Timeline::new(t),
                series,
            },
            original_rate: None,
        }
    }

    /// The stream of a state, named by its channel
    pub fn state(channel: Channel, states: States) -> Self {
        Stream {
            name: channel.id(),
            data: StreamData::State { channel, states },
            original_rate: None,
        }
    }

    /// The stream of a records channel, named by its channel
    pub fn records(channel: Channel, records: Records) -> Self {
        Stream {
            name: channel.id(),
            data: StreamData::Records { channel, records },
            original_rate: None,
        }
    }

    /// The times of the records, in seconds since the flight's time 0
    pub fn t(&self) -> &[f64] {
        match &self.data {
            StreamData::Sampled { timeline, .. } => &timeline.t,
            StreamData::State { states, .. } => &states.t,
            StreamData::Records { records, .. } => &records.t,
        }
    }

    pub fn len(&self) -> usize {
        self.t().len()
    }

    pub fn is_empty(&self) -> bool {
        self.t().is_empty()
    }

    pub fn kind(&self) -> ChannelKind {
        match &self.data {
            StreamData::Sampled { .. } => ChannelKind::Sampled,
            StreamData::State { .. } => ChannelKind::State,
            StreamData::Records { .. } => ChannelKind::Records,
        }
    }

    /// The channels it holds
    pub fn channels(&self) -> Vec<Channel> {
        match &self.data {
            StreamData::Sampled { series, .. } => series.keys().copied().collect(),
            StreamData::State { channel, .. } | StreamData::Records { channel, .. } => {
                vec![*channel]
            }
        }
    }

    /// The times and the gaps of a sampled stream
    pub fn timeline(&self) -> Option<&Timeline> {
        match &self.data {
            StreamData::Sampled { timeline, .. } => Some(timeline),
            _ => None,
        }
    }

    /// The channels of a sampled stream
    pub fn series(&self) -> Option<&BTreeMap<Channel, Values>> {
        match &self.data {
            StreamData::Sampled { series, .. } => Some(series),
            _ => None,
        }
    }
}

/// The records of a records channel: a column per field, a row per record. The records at the
/// same time were received together
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Records {
    /// Seconds since the flight's time 0, never going back
    pub t: Vec<f64>,
    /// Each field, a value per row
    pub fields: BTreeMap<String, Field>,
    /// The rows that hold no record: a time at which none was received
    pub none: Vec<bool>,
}

/// The values of a field of records, missing where `None`
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    Number(Vec<Option<f64>>),
    Integer(Vec<Option<i64>>),
    Text(Vec<Option<Arc<str>>>),
    /// Files, such as images
    Bytes(Vec<Option<Arc<[u8]>>>),
}

impl Field {
    pub fn len(&self) -> usize {
        match self {
            Field::Number(values) => values.len(),
            Field::Integer(values) => values.len(),
            Field::Text(values) => values.len(),
            Field::Bytes(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The value of a row, for the fields read as text: none for bytes
    fn value(&self, row: usize) -> Value {
        match self {
            Field::Number(values) => values[row].map_or(Value::Null, Value::from),
            Field::Integer(values) => values[row].map_or(Value::Null, Value::from),
            Field::Text(values) => values[row].as_deref().map_or(Value::Null, Value::from),
            Field::Bytes(_) => Value::Null,
        }
    }
}

impl Records {
    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }

    /// Records from rows of a time and the fields of a record, or none for a time without any
    fn from_rows(rows: Vec<(f64, Option<Map<String, Value>>)>) -> Self {
        let mut names: Vec<String> = Vec::new();
        for (_, fields) in &rows {
            for name in fields.iter().flat_map(|fields| fields.keys()) {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        let fields = names
            .into_iter()
            .filter_map(|name| {
                let values: Vec<Option<&Value>> = rows
                    .iter()
                    .map(|(_, fields)| fields.as_ref()?.get(&name).filter(|v| !v.is_null()))
                    .collect();
                Some((name, field(&values)?))
            })
            .collect();
        Records {
            t: rows.iter().map(|(t, _)| *t).collect(),
            none: rows.iter().map(|(_, fields)| fields.is_none()).collect(),
            fields,
        }
    }

    /// Each row: its time and its record's fields, none for a time without records
    fn rows(&self) -> impl Iterator<Item = (f64, Option<Map<String, Value>>)> + '_ {
        (0..self.len()).map(move |row| {
            let fields = (!self.none.get(row).copied().unwrap_or(false)).then(|| {
                self.fields
                    .iter()
                    .map(|(name, field)| (name.clone(), field.value(row)))
                    .filter(|(_, value)| !value.is_null())
                    .collect()
            });
            (self.t[row], fields)
        })
    }

    /// The records of reports: a row per record, one without record for a report of none
    pub fn from_reports<R: Serialize>(reports: &[Report<R>]) -> Self {
        let mut rows = Vec::new();
        for report in reports {
            if report.records.is_empty() {
                rows.push((report.t, None));
            }
            for record in &report.records {
                rows.push((report.t, fields(record)));
            }
        }
        Records::from_rows(rows)
    }

    /// The reports, the records of the same time together; those whose fields don't read as `R`
    /// are left out
    pub fn reports<R: DeserializeOwned>(&self) -> Vec<Report<R>> {
        let mut reports: Vec<Report<R>> = Vec::new();
        for (t, fields) in self.rows() {
            if reports.last().is_none_or(|last| last.t != t) {
                reports.push(Report {
                    t,
                    records: Vec::new(),
                });
            }
            let record = fields.and_then(|f| serde_json::from_value(Value::Object(f)).ok());
            if let (Some(record), Some(last)) = (record, reports.last_mut()) {
                last.records.push(record);
            }
        }
        reports
    }

    /// The records of events, a row each: their time is the row's
    pub fn from_events(events: &[Event]) -> Self {
        Records::timed(events, |event| event.t)
    }

    /// Records that hold their time, a row each: their time is the row's
    fn timed<R: Serialize>(records: &[R], t: impl Fn(&R) -> f64) -> Self {
        let rows = records.iter().map(|record| {
            let mut fields = fields(record);
            if let Some(fields) = &mut fields {
                fields.remove("t");
            }
            (t(record), fields)
        });
        Records::from_rows(rows.collect())
    }

    /// The records of images, a row each: their time is the row's
    pub fn from_media(media: &[Media]) -> Self {
        let mut records = Records::timed(media, |image| image.t);
        let data = media.iter().map(|image| Some(image.data.clone()));
        let data = Field::Bytes(data.collect());
        records.fields.insert(DATA.to_owned(), data);
        records
    }

    /// The images of the rows; those without their file, or whose fields don't read as an image,
    /// are left out
    pub fn media(&self) -> Vec<Media> {
        let Some(Field::Bytes(data)) = self.fields.get(DATA) else {
            return Vec::new();
        };
        self.rows()
            .zip(data)
            .filter_map(|((t, fields), data)| {
                let mut fields: Map<String, Value> = fields?;
                fields.insert("t".into(), Value::from(t));
                let image: Media = serde_json::from_value(Value::Object(fields)).ok()?;
                let data = data.clone().filter(|data| !data.is_empty())?;
                Some(Media { data, ..image })
            })
            .collect()
    }

    /// The events of the rows; those whose fields don't read as an event are left out
    pub fn events(&self) -> Vec<Event> {
        self.rows()
            .filter_map(|(t, fields)| {
                let mut fields: Map<String, Value> = fields?;
                fields.insert("t".into(), Value::from(t));
                serde_json::from_value(Value::Object(fields)).ok()
            })
            .collect()
    }
}

/// The field of the file of an image
const DATA: &str = "data";

/// The fields of a record, as it writes them
fn fields(record: &impl Serialize) -> Option<Map<String, Value>> {
    match serde_json::to_value(record).ok()? {
        Value::Object(fields) => Some(fields),
        _ => None,
    }
}

/// A field from its values, as texts, integers or numbers: none for one whose values are all
/// missing, or of no such type
fn field(values: &[Option<&Value>]) -> Option<Field> {
    let present = || values.iter().flatten();
    present().next()?;
    if present().all(|v| v.is_string()) {
        let text = |v: &Option<&Value>| v.and_then(Value::as_str).map(Arc::from);
        return Some(Field::Text(values.iter().map(text).collect()));
    }
    if present().all(|v| v.is_i64()) {
        return Some(Field::Integer(
            values.iter().map(|v| v.and_then(Value::as_i64)).collect(),
        ));
    }
    if present().all(|v| v.is_number()) {
        return Some(Field::Number(
            values.iter().map(|v| v.and_then(Value::as_f64)).collect(),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EventKind, EventOrigin, MediaKind, MediaTime, Severity, Traffic, TrafficId, TrafficReport,
    };

    #[test]
    fn reports_are_rows_of_records_and_read_back_the_same() {
        let plane = |id: &str, heading| Traffic {
            id: id.into(),
            id_type: TrafficId::Icao,
            source: None,
            latitude: 47.0,
            longitude: 6.5,
            height_above_drone: None,
            altitude_msl: Some(610.0),
            heading,
            horizontal_speed: None,
            distance: None,
            severity: Some(Severity::Info),
        };
        let reports = vec![
            TrafficReport {
                t: 1.0,
                records: vec![plane("3c6444", Some(245.0)), plane("4b1805", None)],
            },
            TrafficReport {
                t: 2.0,
                records: Vec::new(),
            },
        ];
        let records = Records::from_reports(&reports);
        assert_eq!(records.t, [1.0, 1.0, 2.0]);
        assert_eq!(records.none, [false, false, true]);
        assert!(matches!(records.fields["id"], Field::Text(_)));
        assert!(matches!(records.fields["latitude"], Field::Number(_)));
        assert!(!records.fields.contains_key("distance"));
        assert_eq!(records.reports::<Traffic>(), reports);
    }

    #[test]
    fn images_are_rows_with_their_file() {
        let image = |t, latitude, data: &[u8]| Media {
            t,
            time: MediaTime::Taken,
            kind: MediaKind::Snapshot,
            mime: "image/jpeg".into(),
            width: Some(1280),
            height: Some(720),
            latitude,
            longitude: latitude,
            data: Arc::from(data),
        };
        let media = vec![
            image(1.0, Some(47.0), &[0xFF, 0xD8]),
            image(2.0, None, &[1]),
        ];
        let mut records = Records::from_media(&media);
        assert!(!records.fields.contains_key("t"));
        assert_eq!(records.media(), media);
        // Kinds and times of a later version, and a row whose file is missing
        let text = |text: &str| Field::Text(vec![Some(text.into()); 2]);
        records.fields.insert("kind".into(), text("panorama"));
        records.fields.insert("time".into(), text("guessed"));
        records.fields.insert(
            "data".into(),
            Field::Bytes(vec![None, Some(Arc::from([1]))]),
        );
        let read = records.media();
        assert_eq!(read.len(), 1);
        assert_eq!(
            (read[0].kind, read[0].time),
            (MediaKind::Other, MediaTime::Written)
        );
    }

    #[test]
    fn events_are_rows_whose_time_is_the_row_s() {
        let events = vec![Event {
            t: 3.5,
            kind: EventKind::Photo,
            severity: Severity::Info,
            message: None,
            value: None,
            count: 3,
            origin: EventOrigin::Recorded,
        }];
        let records = Records::from_events(&events);
        assert!(!records.fields.contains_key("t"));
        assert_eq!(records.fields["count"], Field::Integer(vec![Some(3)]));
        assert_eq!(records.events(), events);
    }
}
