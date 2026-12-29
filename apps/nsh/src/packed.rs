//! What a log recorded, as bytes a worker hands to the page: its numbers as they are in memory,
//! which costs neither end more than a copy. Between two copies of one build, never kept.

use std::collections::BTreeMap;
use std::sync::Arc;

use dronerefly_model::{
    Channel, Field, FlightData, LogMeta, Records, StateValue, States, Stream, StreamData, Values,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Everything but the numbers, in JSON before them
#[derive(Serialize, Deserialize)]
struct Head {
    meta: LogMeta,
    start: Option<Timestamp>,
    streams: Vec<Told>,
}

#[derive(Serialize, Deserialize)]
struct Told {
    name: String,
    original_rate: Option<f64>,
    len: usize,
    what: What,
}

#[derive(Serialize, Deserialize)]
enum What {
    /// The channels, and whether they are in 64 bits
    Sampled(Vec<(Named, bool)>),
    State(Named, Vec<StateValue>),
    Records(Named, BTreeMap<String, Column>),
}

#[derive(Serialize, Deserialize)]
enum Column {
    Number,
    Integer,
    Text(Vec<Option<Arc<str>>>),
    /// The size of each
    Bytes(Vec<Option<usize>>),
}

/// A channel, with what makes it again when it is one of its log only
#[derive(Serialize, Deserialize)]
struct Named {
    id: String,
    label: String,
    unit: String,
}

impl Named {
    fn of(channel: Channel) -> Self {
        Named {
            id: channel.id(),
            label: channel.label(),
            unit: channel.info().unit.to_owned(),
        }
    }

    fn channel(&self, kind: dronerefly_model::ChannelKind) -> Option<Channel> {
        Channel::from_id(&self.id)
            .or_else(|| Channel::custom(&self.id, &self.label, &self.unit, kind).ok())
    }
}

/// A number as its bytes
trait Raw: Copy {
    const SIZE: usize;
    fn put(self, to: &mut Vec<u8>);
    fn take(bytes: &[u8]) -> Self;
}

macro_rules! raw {
    ($($number:ty),*) => {$(
        impl Raw for $number {
            const SIZE: usize = size_of::<$number>();
            fn put(self, to: &mut Vec<u8>) {
                to.extend_from_slice(&self.to_le_bytes());
            }
            fn take(bytes: &[u8]) -> Self {
                <$number>::from_le_bytes(bytes.try_into().expect("as many bytes as its size"))
            }
        }
    )*};
}

raw!(u8, u16, i64, f32, f64);

fn put<T: Raw>(to: &mut Vec<u8>, values: impl IntoIterator<Item = T>) {
    for value in values {
        value.put(to);
    }
}

/// Missing ones too: whether each is there, then the numbers
fn put_some<T: Raw + Default>(to: &mut Vec<u8>, values: &[Option<T>]) {
    put(to, values.iter().map(|value| u8::from(value.is_some())));
    put(to, values.iter().map(|value| value.unwrap_or_default()));
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn take<T: Raw>(&mut self, len: usize) -> Option<Vec<T>> {
        let bytes = self.bytes(len.checked_mul(T::SIZE)?)?;
        Some(bytes.chunks_exact(T::SIZE).map(T::take).collect())
    }

    fn take_some<T: Raw>(&mut self, len: usize) -> Option<Vec<Option<T>>> {
        let there: Vec<u8> = self.take(len)?;
        let values: Vec<T> = self.take(len)?;
        let both = there.into_iter().zip(values);
        Some(both.map(|(there, v)| (there == 1).then_some(v)).collect())
    }
}

pub fn pack(data: &FlightData) -> Vec<u8> {
    let mut numbers = Vec::new();
    let streams = data.streams.iter().map(|stream| {
        put(&mut numbers, stream.t().iter().copied());
        Told {
            name: stream.name.clone(),
            original_rate: stream.original_rate,
            len: stream.len(),
            what: told(&stream.data, &mut numbers),
        }
    });
    let head = Head {
        meta: data.meta.clone(),
        start: data.start,
        streams: streams.collect(),
    };
    let head = serde_json::to_vec(&head).expect("names and numbers are JSON");
    let mut packed = Vec::with_capacity(8 + head.len() + numbers.len());
    packed.extend_from_slice(&(head.len() as u64).to_le_bytes());
    packed.extend(head);
    packed.extend(numbers);
    packed
}

fn told(data: &StreamData, to: &mut Vec<u8>) -> What {
    match data {
        StreamData::Sampled { series, .. } => What::Sampled(
            (series.iter())
                .map(|(channel, values)| {
                    match values {
                        Values::F32(values) => put(to, values.iter().copied()),
                        Values::F64(values) => put(to, values.iter().copied()),
                    }
                    (Named::of(*channel), matches!(values, Values::F64(_)))
                })
                .collect(),
        ),
        StreamData::State { channel, states } => {
            put(to, states.changes.iter().copied());
            What::State(Named::of(*channel), states.values.clone())
        }
        StreamData::Records { channel, records } => {
            put(to, records.none.iter().map(|none| u8::from(*none)));
            let fields = records.fields.iter().map(|(name, field)| {
                let column = match field {
                    Field::Number(values) => {
                        put_some(to, values);
                        Column::Number
                    }
                    Field::Integer(values) => {
                        put_some(to, values);
                        Column::Integer
                    }
                    Field::Text(values) => Column::Text(values.clone()),
                    Field::Bytes(values) => {
                        for value in values.iter().flatten() {
                            to.extend_from_slice(value);
                        }
                        let size = |value: &Option<Arc<[u8]>>| value.as_ref().map(|v| v.len());
                        Column::Bytes(values.iter().map(size).collect())
                    }
                };
                (name.clone(), column)
            });
            What::Records(Named::of(*channel), fields.collect())
        }
    }
}

/// None when the bytes aren't those of [`pack`]
pub fn unpack(packed: &[u8]) -> Option<FlightData> {
    let mut reader = Reader(packed);
    let len = u64::from_le_bytes(reader.bytes(8)?.try_into().ok()?);
    let head: Head = serde_json::from_slice(reader.bytes(len.try_into().ok()?)?).ok()?;
    let mut streams = Vec::with_capacity(head.streams.len());
    for told in head.streams {
        streams.push(stream(told, &mut reader)?);
    }
    Some(FlightData {
        meta: head.meta,
        start: head.start,
        streams,
    })
}

fn stream(told: Told, from: &mut Reader) -> Option<Stream> {
    use dronerefly_model::ChannelKind;

    let len = told.len;
    let t: Vec<f64> = from.take(len)?;
    let stream = match told.what {
        What::Sampled(channels) => {
            let mut series = BTreeMap::new();
            for (channel, wide) in channels {
                let values = match wide {
                    true => Values::F64(from.take(len)?),
                    false => Values::F32(from.take(len)?),
                };
                series.insert(channel.channel(ChannelKind::Sampled)?, values);
            }
            Stream::sampled(told.name, t, series)
        }
        What::State(channel, values) => {
            let changes = from.take(len)?;
            let states = States { t, changes, values };
            Stream::state(channel.channel(ChannelKind::State)?, states)
        }
        What::Records(channel, columns) => {
            let none: Vec<u8> = from.take(len)?;
            let mut fields = BTreeMap::new();
            for (name, column) in columns {
                fields.insert(name, field(column, len, from)?);
            }
            let records = Records {
                t,
                fields,
                none: none.into_iter().map(|none| none == 1).collect(),
            };
            Stream::records(channel.channel(ChannelKind::Records)?, records)
        }
    };
    Some(Stream {
        original_rate: told.original_rate,
        ..stream
    })
}

fn field(column: Column, len: usize, from: &mut Reader) -> Option<Field> {
    Some(match column {
        Column::Number => Field::Number(from.take_some(len)?),
        Column::Integer => Field::Integer(from.take_some(len)?),
        Column::Text(values) => Field::Text(values),
        Column::Bytes(sizes) => {
            let mut values = Vec::with_capacity(sizes.len());
            for size in sizes {
                values.push(match size {
                    Some(size) => Some(from.bytes(size)?.into()),
                    None => None,
                });
            }
            Field::Bytes(values)
        }
    })
}

#[cfg(test)]
mod tests {
    use dronerefly_model::Flight;

    use super::*;

    fn same(name: &str) {
        let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(path).unwrap();
        let options = dronerefly_flight_log::OpenOptions::default();
        let flight = dronerefly_flight_log::open(bytes, options).unwrap();
        let data = flight.data();
        let packed = pack(&data);
        let again = unpack(&packed).unwrap();
        // NaN is not equal to itself: the bytes are
        assert!(packed == pack(&again), "{name}");
        let again = Flight::try_new(again).unwrap();
        assert_eq!(again.meta, flight.meta, "{name}");
        assert_eq!(again.summary, flight.summary, "{name}");
        assert_eq!(again.events(), flight.events(), "{name}");
        assert!(again.channels().eq(flight.channels()), "{name}");
    }

    #[test]
    fn a_flight_is_the_same_once_unpacked() {
        same("v11_spark.txt");
    }

    #[test]
    fn its_photos_come_along() {
        same("v8_mavicpro_2017.txt");
    }

    #[test]
    fn a_channel_of_its_log_only_comes_along() {
        let kind = dronerefly_model::ChannelKind::Sampled;
        let own = Channel::custom("payload_weight", "Payload", "kg", kind).unwrap();
        let series = [(own, Values::F32(vec![1.5, f32::NAN]))].into();
        let mut data = FlightData::default();
        let stream = Stream::sampled("payload", vec![0.0, 1.0], series);
        data.streams.push(Stream {
            original_rate: Some(400.0),
            ..stream
        });
        let again = unpack(&pack(&data)).unwrap();
        assert_eq!(again.streams[0].original_rate, Some(400.0));
        assert_eq!(again.streams[0].channels(), [own]);
        assert_eq!(pack(&again), pack(&data));
    }

    #[test]
    fn bytes_cut_short_are_no_flight() {
        let series = [(Channel::Latitude, Values::F64(vec![1.0; 4]))].into();
        let mut data = FlightData::default();
        let t = vec![0.0, 1.0, 2.0, 3.0];
        data.streams.push(Stream::sampled("gps", t, series));
        let packed = pack(&data);
        assert!(unpack(&packed).is_some());
        for len in [0, 7, 20, packed.len() - 1] {
            assert!(unpack(&packed[..len]).is_none(), "{len}");
        }
    }
}
