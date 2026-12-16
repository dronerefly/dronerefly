//! What can be wrong with the data of a flight, when it comes from a file.

use crate::{Channel, ChannelKind, FlightData};

/// Why a flight can't be built from its data
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FlightError {
    #[error("the time of frame {0} is missing or goes back")]
    Time(usize),
    #[error("a gap of the timeline is out of its frames")]
    Gap,
    #[error("`{channel}` has {values} values for {frames} frames")]
    Length {
        channel: String,
        values: usize,
        frames: usize,
    },
    #[error("`{0}` is not stored as its kind asks: a value per frame, changes, or records")]
    Kind(String),
    #[error("the changes of `{0}` are out of order, or out of its frames or values")]
    States(String),
    #[error("an event has no time")]
    EventTime,
    #[error("a traffic report has no time")]
    TrafficTime,
}

/// Checks what the rest of the model takes for granted
pub(crate) fn check(data: &FlightData) -> Result<(), FlightError> {
    let t = &data.timeline.t;
    let frames = t.len();
    for (i, &time) in t.iter().enumerate() {
        if !time.is_finite() || (i > 0 && time < t[i - 1]) {
            return Err(FlightError::Time(i));
        }
    }
    if data
        .timeline
        .gaps
        .iter()
        .any(|gap| gap.start >= gap.end || gap.end >= frames)
    {
        return Err(FlightError::Gap);
    }
    let is = |channel: &Channel, kind| channel.info().kind == kind;
    for (channel, values) in &data.series {
        if !is(channel, ChannelKind::Sampled) {
            return Err(FlightError::Kind(channel.id()));
        }
        if values.len() != frames {
            return Err(FlightError::Length {
                channel: channel.id(),
                values: values.len(),
                frames,
            });
        }
    }
    for (channel, states) in &data.states {
        if !is(channel, ChannelKind::State) {
            return Err(FlightError::Kind(channel.id()));
        }
        let changes = &states.transitions;
        let in_order = changes.windows(2).all(|w| w[0].0 < w[1].0);
        let in_range = changes.iter().all(|&(frame, value)| {
            (frame as usize) < frames && usize::from(value) < states.values.len()
        });
        if !in_order || !in_range {
            return Err(FlightError::States(channel.id()));
        }
    }
    if data.events.iter().any(|event| !event.t.is_finite()) {
        return Err(FlightError::EventTime);
    }
    if data.traffic.iter().any(|report| !report.t.is_finite()) {
        return Err(FlightError::TrafficTime);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Event, EventKind, EventOrigin, FlightLog, Series, Severity, StateValue, States, Timeline,
    };

    /// Three frames, with a height and a flight mode
    fn data() -> FlightData {
        let mut data = FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0, 2.0]),
            ..FlightData::default()
        };
        data.series
            .insert(Channel::HeightAboveTakeoff, Series::F32(vec![0.0; 3]));
        data.states.insert(
            Channel::MotorsOn,
            States::from_frames([false, true, true].map(StateValue::bool)),
        );
        data
    }

    fn error(change: impl FnOnce(&mut FlightData)) -> FlightError {
        let mut data = data();
        change(&mut data);
        FlightLog::try_new(data).unwrap_err()
    }

    #[test]
    fn wrong_data_is_an_error_not_a_panic() {
        assert!(FlightLog::try_new(data()).is_ok());
        assert!(FlightLog::try_new(FlightData::default()).is_ok());

        let short = error(|data| {
            data.series
                .insert(Channel::WindSpeed, Series::F32(vec![0.0; 2]));
        });
        assert_eq!(short.to_string(), "`wind_speed` has 2 values for 3 frames");
        assert_eq!(
            error(|data| data.timeline.t = vec![0.0, 2.0, 1.0]),
            FlightError::Time(2)
        );
        assert_eq!(
            error(|data| data.timeline = Timeline::new(None, vec![0.0, f64::NAN, 1.0])),
            FlightError::Time(1)
        );
        assert_eq!(
            error(|data| data.timeline.gaps.push(2..3)),
            FlightError::Gap
        );
        assert!(matches!(
            error(|data| {
                data.series
                    .insert(Channel::FlightMode, Series::F32(vec![0.0; 3]));
            }),
            FlightError::Kind(_)
        ));
        for transitions in [vec![(0, 9)], vec![(3, 0)], vec![(1, 0), (1, 1)]] {
            assert!(matches!(
                error(|data| {
                    data.states.get_mut(&Channel::MotorsOn).unwrap().transitions = transitions;
                }),
                FlightError::States(_)
            ));
        }
        assert_eq!(
            error(|data| data.events.push(Event {
                t: f64::NAN,
                kind: EventKind::Message,
                severity: Severity::Info,
                message: None,
                value: None,
                count: 1,
                origin: EventOrigin::Recorded,
            })),
            FlightError::EventTime
        );
    }
}
