//! What can be wrong with the data of a flight, when it comes from a file.

use std::collections::BTreeMap;

use crate::{Angle, Channel, ChannelKind, FlightData, StreamData};

/// Why a flight can't be built from its data
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FlightError {
    #[error("the time of record {record} of `{stream}` is missing or goes back")]
    Time { stream: String, record: usize },
    #[error("`{channel}` has {values} values for {records} records")]
    Length {
        channel: String,
        values: usize,
        records: usize,
    },
    #[error("`{0}` is not stored as its kind asks: a value per record, changes, or records")]
    Kind(String),
    #[error("the changes of `{0}` are out of its values")]
    States(String),
    #[error("`{0}` is in two streams")]
    Twice(String),
    #[error("`{0}` is not in the stream of the channels it turns with")]
    Apart(String),
    #[error("the stream `{0}` is not named as its kind asks")]
    Name(String),
}

/// Channels read together, that must be at the same times
const TOGETHER: &[&[Channel]] = &[
    &[
        Channel::Attitude(Angle::Roll),
        Channel::Attitude(Angle::Pitch),
        Channel::Attitude(Angle::Yaw),
    ],
    &[Channel::Latitude, Channel::Longitude],
    &[Channel::HomeLatitude, Channel::HomeLongitude],
    &[Channel::PilotLatitude, Channel::PilotLongitude],
    &[Channel::LatitudeSetpoint, Channel::LongitudeSetpoint],
];

/// Checks what the rest of the model takes for granted
pub(crate) fn check(data: &FlightData) -> Result<(), FlightError> {
    let mut seen: BTreeMap<Channel, usize> = BTreeMap::new();
    let mut names: Vec<&str> = Vec::new();
    for (index, stream) in data.streams.iter().enumerate() {
        let t = stream.t();
        for (i, &time) in t.iter().enumerate() {
            if !time.is_finite() || (i > 0 && time < t[i - 1]) {
                return Err(FlightError::Time {
                    stream: stream.name.clone(),
                    record: i,
                });
            }
        }
        let is = |channel: &Channel, kind| channel.info().kind == kind;
        let length = |channel: &Channel, values: usize| {
            (values != t.len())
                .then(|| FlightError::Length {
                    channel: channel.id(),
                    values,
                    records: t.len(),
                })
                .map_or(Ok(()), Err)
        };
        match &stream.data {
            StreamData::Sampled { series, .. } => {
                if Channel::from_id(&stream.name).is_some() {
                    return Err(FlightError::Name(stream.name.clone()));
                }
                for (channel, values) in series {
                    if !is(channel, ChannelKind::Sampled) {
                        return Err(FlightError::Kind(channel.id()));
                    }
                    length(channel, values.len())?;
                }
            }
            StreamData::State { channel, states } => {
                if !is(channel, ChannelKind::State) {
                    return Err(FlightError::Kind(channel.id()));
                }
                length(channel, states.changes.len())?;
                let values = states.values.len();
                if states
                    .changes
                    .iter()
                    .any(|&value| usize::from(value) >= values)
                {
                    return Err(FlightError::States(channel.id()));
                }
            }
            StreamData::Records { channel, records } => {
                if !is(channel, ChannelKind::Records) {
                    return Err(FlightError::Kind(channel.id()));
                }
                length(channel, records.none.len())?;
                for field in records.fields.values() {
                    length(channel, field.len())?;
                }
            }
        }
        if let StreamData::State { channel, .. } | StreamData::Records { channel, .. } =
            &stream.data
        {
            if stream.name != channel.id() {
                return Err(FlightError::Name(stream.name.clone()));
            }
        }
        if names.contains(&stream.name.as_str()) {
            return Err(FlightError::Name(stream.name.clone()));
        }
        names.push(&stream.name);
        for channel in stream.channels() {
            if seen.insert(channel, index).is_some() {
                return Err(FlightError::Twice(channel.id()));
            }
        }
    }
    for channels in TOGETHER {
        let streams: Vec<(Channel, usize)> = channels
            .iter()
            .filter_map(|channel| Some((*channel, *seen.get(channel)?)))
            .collect();
        if let Some((channel, _)) = streams.iter().find(|(_, s)| *s != streams[0].1) {
            return Err(FlightError::Apart(channel.id()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event, EventKind, EventOrigin, FlightLog, Frames, LogMeta, Series, Severity, StateValue,
        States, Stream,
    };

    /// Three frames, with a height and the motors
    fn data() -> FlightData {
        let t = vec![0.0, 1.0, 2.0];
        let mut frames = Frames {
            t: t.clone(),
            ..Frames::default()
        };
        frames
            .series
            .insert(Channel::HeightAboveTakeoff, Series::F32(vec![0.0; 3]));
        frames.states.insert(
            Channel::MotorsOn,
            States::from_frames(&t, [false, true, true].map(StateValue::bool)),
        );
        FlightData::from_frames(LogMeta::default(), frames)
    }

    fn error(change: impl FnOnce(&mut FlightData)) -> FlightError {
        let mut data = data();
        change(&mut data);
        FlightLog::try_new(data).unwrap_err()
    }

    fn frames(data: &mut FlightData) -> &mut Stream {
        data.streams
            .iter_mut()
            .find(|s| s.name == "frames")
            .unwrap()
    }

    #[test]
    fn wrong_data_is_an_error_not_a_panic() {
        assert!(FlightLog::try_new(data()).is_ok());
        assert!(FlightLog::try_new(FlightData::default()).is_ok());

        let short = error(|data| {
            if let StreamData::Sampled { series, .. } = &mut frames(data).data {
                series.insert(Channel::WindSpeed, Series::F32(vec![0.0; 2]));
            }
        });
        assert_eq!(short.to_string(), "`wind_speed` has 2 values for 3 records");
        let back = error(|data| {
            let height = BTreeMap::from([(Channel::HeightAboveTakeoff, Series::F32(vec![0.0; 3]))]);
            *frames(data) = Stream::sampled("frames", vec![0.0, 2.0, 1.0], height);
        });
        assert_eq!(
            back.to_string(),
            "the time of record 2 of `frames` is missing or goes back"
        );
        assert!(matches!(
            error(|data| {
                if let StreamData::Sampled { series, .. } = &mut frames(data).data {
                    series.insert(Channel::FlightMode, Series::F32(vec![0.0; 3]));
                }
            }),
            FlightError::Kind(_)
        ));
        for changes in [vec![0, 9], vec![0]] {
            assert!(matches!(
                error(|data| {
                    let motors = data.streams.iter_mut().find(|s| s.name == "motors_on");
                    if let Some(StreamData::State { states, .. }) = motors.map(|s| &mut s.data) {
                        states.changes = changes;
                    }
                }),
                FlightError::States(_) | FlightError::Length { .. }
            ));
        }
        assert_eq!(
            error(|data| data.push_events(vec![Event {
                t: f64::NAN,
                kind: EventKind::Message,
                severity: Severity::Info,
                message: None,
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            }])),
            FlightError::Time {
                stream: "events".into(),
                record: 0
            }
        );
    }

    #[test]
    fn a_channel_is_in_one_stream_and_turns_with_its_own() {
        let height = |t: Vec<f64>| {
            let values = Series::F32(vec![0.0; t.len()]);
            Stream::sampled(
                "gps",
                t,
                BTreeMap::from([(Channel::HeightAboveTakeoff, values)]),
            )
        };
        assert_eq!(
            error(|data| data.streams.push(height(vec![0.5]))),
            FlightError::Twice("height_above_takeoff".into())
        );
        let lone = |channel| {
            let values = Series::F64(vec![45.0]);
            Stream::sampled("gps", vec![0.5], BTreeMap::from([(channel, values)]))
        };
        let apart = error(|data| {
            if let StreamData::Sampled { series, .. } = &mut frames(data).data {
                series.insert(Channel::Latitude, Series::F64(vec![45.0; 3]));
            }
            data.streams.push(lone(Channel::Longitude));
        });
        assert_eq!(apart, FlightError::Apart("longitude".into()));
        assert_eq!(
            error(|data| frames(data).name = "latitude".into()),
            FlightError::Name("latitude".into())
        );
    }
}
