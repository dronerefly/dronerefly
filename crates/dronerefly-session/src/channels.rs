//! The flight's channels and those of its ground, read alike: the ground's, the height above the
//! ground, the ground's height and the altitude a log doesn't have, come from elevation data out of the log, a moment after the
//! flight, when the host has them. A height above the ground the log recorded stays the flight's.

use dronerefly_model::{Channel, FlightLog, Series, Timeline};

/// The flight's channels and its ground's, on the same timeline
#[derive(Clone, Copy)]
pub struct Channels<'a> {
    pub flight: &'a FlightLog,
    pub ground: Option<&'a FlightLog>,
}

impl<'a> Channels<'a> {
    /// The log that has a channel: the flight's, else the ground's. What was recorded is never
    /// replaced by what is computed
    pub fn log(&self, channel: Channel) -> &'a FlightLog {
        self.ground
            .filter(|ground| !self.flight.has(channel) && ground.has(channel))
            .unwrap_or(self.flight)
    }

    /// Every channel: the flight's, then those only its ground has
    pub fn channels(&self) -> impl Iterator<Item = Channel> + 'a {
        let flight = self.flight;
        let ground = self.ground.into_iter().flat_map(FlightLog::channels);
        flight
            .channels()
            .chain(ground.filter(move |channel| !flight.has(*channel)))
    }

    pub fn has(&self, channel: Channel) -> bool {
        self.log(channel).has(channel)
    }

    /// Whether a channel was worked out and not recorded: the ground's all are, from the
    /// elevation
    pub fn is_computed(&self, channel: Channel) -> bool {
        let log = self.log(channel);
        log.is_computed(channel) || (log.has(channel) && !self.flight.has(channel))
    }

    pub fn series(&self, channel: Channel) -> Option<&'a Series> {
        self.log(channel).series(channel)
    }

    /// The times and the gaps of the stream of a sampled channel
    pub fn timeline(&self, channel: Channel) -> Option<&'a Timeline> {
        self.log(channel).timeline(channel)
    }

    pub fn value_at(&self, channel: Channel, t: f64) -> Option<f64> {
        self.log(channel).value_at(channel, t)
    }

    /// The flight with its ground's channels among its own, for what reads one log: a copy, when
    /// the ground is there, the ground's in the flight's stream at the same times
    pub fn merged(&self) -> FlightLog {
        let mut log = self.flight.clone();
        let Some(ground) = self.ground else {
            return log;
        };
        for channel in ground.channels() {
            let Some((times, series)) = ground.sampled(channel) else {
                continue;
            };
            let beside = self.flight.channels().find(|&beside| {
                self.flight
                    .timeline(beside)
                    .is_some_and(|own| own.t == times.t)
            });
            if let Some(beside) = beside {
                log.add_computed(beside, channel, series.clone());
            }
        }
        log
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_model::{Derived, FlightData, Frames, LogMeta};

    const ABOVE_GROUND: Channel = Channel::Derived(Derived::HeightAboveGround);
    const GROUND_HEIGHT: Channel = Channel::Derived(Derived::GroundHeight);

    fn log(channels: &[(Channel, f32)]) -> FlightLog {
        let mut frames = Frames {
            t: vec![0.0, 1.0],
            ..Frames::default()
        };
        for &(channel, value) in channels {
            frames.series.insert(channel, Series::F32(vec![value; 2]));
        }
        FlightLog::try_new(FlightData::from_frames(LogMeta::default(), frames)).unwrap()
    }

    #[test]
    fn a_recorded_height_above_the_ground_stays() {
        let flight = log(&[(ABOVE_GROUND, 10.0)]);
        let ground = log(&[(ABOVE_GROUND, 99.0), (GROUND_HEIGHT, 5.0)]);
        let all = Channels {
            flight: &flight,
            ground: Some(&ground),
        };
        assert_eq!(all.value_at(ABOVE_GROUND, 0.0), Some(10.0));
        assert!(!all.is_computed(ABOVE_GROUND));
        assert_eq!(all.value_at(GROUND_HEIGHT, 0.0), Some(5.0));
        assert!(all.is_computed(GROUND_HEIGHT));
        assert_eq!(all.channels().filter(|c| *c == ABOVE_GROUND).count(), 1);

        let merged = all.merged();
        assert_eq!(merged.value_at(ABOVE_GROUND, 0.0), Some(10.0));
        assert!(!merged.is_computed(ABOVE_GROUND));
        assert!(merged.is_computed(GROUND_HEIGHT));
    }

    #[test]
    fn the_height_above_the_ground_comes_from_the_elevation_without_one_recorded() {
        let flight = log(&[(Channel::HeightAboveTakeoff, 20.0)]);
        let ground = log(&[(ABOVE_GROUND, 15.0)]);
        let all = Channels {
            flight: &flight,
            ground: Some(&ground),
        };
        assert_eq!(all.value_at(ABOVE_GROUND, 0.0), Some(15.0));
        assert!(all.is_computed(ABOVE_GROUND));
        assert!(all.merged().is_computed(ABOVE_GROUND));
    }
}
