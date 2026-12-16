//! The flight's channels and those of its ground, read alike: the ground's, the height above the
//! ground and the ground's height, come from elevation data out of the log, a moment after the
//! flight, when the host has them.

use dronerefly_model::{Channel, FlightLog, Series};

/// The flight's channels and its ground's, on the same timeline
#[derive(Clone, Copy)]
pub struct Channels<'a> {
    pub flight: &'a FlightLog,
    pub ground: Option<&'a FlightLog>,
}

impl<'a> Channels<'a> {
    /// The log that has a channel: the ground's, else the flight's
    fn log(&self, channel: Channel) -> &'a FlightLog {
        self.ground
            .filter(|ground| ground.has(channel))
            .unwrap_or(self.flight)
    }

    /// Every channel: the flight's, then its ground's
    pub fn channels(&self) -> impl Iterator<Item = Channel> + 'a {
        let flight = self.flight;
        let ground = self.ground;
        flight
            .channels()
            .chain(ground.into_iter().flat_map(FlightLog::channels))
    }

    pub fn has(&self, channel: Channel) -> bool {
        self.log(channel).has(channel)
    }

    /// Whether a channel was worked out and not recorded: the ground's all are, from the
    /// elevation
    pub fn is_computed(&self, channel: Channel) -> bool {
        self.ground.is_some_and(|ground| ground.has(channel)) || self.flight.is_computed(channel)
    }

    pub fn series(&self, channel: Channel) -> Option<&'a Series> {
        self.log(channel).series(channel)
    }

    pub fn value_at(&self, channel: Channel, t: f64) -> Option<f64> {
        self.log(channel).value_at(channel, t)
    }

    /// The flight with its ground's channels among its own, for what reads one log: a copy, when
    /// the ground is there
    pub fn merged(&self) -> FlightLog {
        let mut log = self.flight.clone();
        if let Some(ground) = self.ground {
            log.series
                .extend(ground.series.iter().map(|(c, s)| (*c, s.clone())));
        }
        log
    }
}
