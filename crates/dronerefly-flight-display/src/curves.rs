//! The points of the lines of a flight, ready to draw at any zoom.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use dronerefly_flight_map::ground;
use dronerefly_model::performance::{yaw_response, Turn};
use dronerefly_model::{Channel, Flight};
use dronerefly_session::Channels;

use crate::chart::{line_value, two_packs, yaw_shown, Chart, Trace};
use crate::pyramid::Pyramid;
use crate::states::{self, Lane, Mode};
use crate::units::Units;

/// What the charts of a flight are drawn from, worked out once per flight
#[derive(Default, Clone)]
pub struct Curves {
    flight: Option<Arc<Flight>>,
    /// The ground's channels whose levels are among them, once known
    ground: Option<Arc<Flight>>,
    lines: Vec<Line>,
    /// The lanes of the states
    pub lanes: Vec<Lane>,
    /// The flight modes behind the lines
    pub modes: Vec<Mode>,
    /// The turns of the yaw response, and how far each side of 0 its chart shows
    pub yaw_turns: Vec<Turn>,
    pub yaw_shown: f64,
}

/// A channel that has values to draw
#[derive(Clone)]
struct Line {
    channel: Channel,
    /// Built the first time it is drawn: a flight has many more channels than the charts one looks
    /// at, and millions of values in some
    pyramid: OnceLock<Arc<Pyramid>>,
}

impl Line {
    fn of(channel: Channel, log: &Flight) -> Option<Line> {
        log.sampled(channel)
            .is_some_and(|(_, series)| series.has_values())
            .then(|| Line {
                channel,
                pyramid: OnceLock::new(),
            })
    }

    fn build(&self, log: &Flight) -> Arc<Pyramid> {
        let sampled = log.sampled(self.channel);
        let pyramid = sampled.map(|(timeline, series)| Pyramid::new(timeline, series));
        Arc::new(pyramid.unwrap_or_default())
    }
}

impl Curves {
    /// Whether they are those of a flight
    pub fn is_of(&self, flight: &Arc<Flight>) -> bool {
        self.flight.as_ref().is_some_and(|f| Arc::ptr_eq(f, flight))
    }

    /// Whether a channel has a line
    pub fn has(&self, channel: Channel) -> bool {
        self.lines.iter().any(|line| line.channel == channel)
    }

    /// The points of a channel between two times, `max` of them about at most, in its SI unit:
    /// its runs of known values, to draw a line each
    pub fn runs(
        &self,
        channel: Channel,
        from: f64,
        to: f64,
        max: usize,
    ) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
        let points = self
            .pyramid(channel)
            .map_or(&[][..], |pyramid| pyramid.visible(from, to, max));
        runs(points, channel.info().wraps)
    }

    fn pyramid(&self, channel: Channel) -> Option<&Pyramid> {
        let line = self.lines.iter().find(|line| line.channel == channel)?;
        let logs = [&self.flight, &self.ground].into_iter().flatten();
        // The log's own before the ground's
        let log = logs.into_iter().find(|log| log.has(channel));
        match log {
            Some(log) => Some(line.pyramid.get_or_init(|| line.build(log))),
            None => line.pyramid.get().map(|pyramid| &**pyramid),
        }
    }

    /// The levels of a channel none of the charts has, as a host's line: once it has values
    pub fn ensure(&mut self, channel: Channel, channels: Channels) {
        if self.has(channel) {
            return;
        }
        let log = channels.log(channel);
        if let Some(line) = Line::of(channel, log) {
            let _ = line.pyramid.set(line.build(log));
            self.lines.push(line);
        }
    }

    /// Takes the channels of the flight, once per flight, and those of its ground once they come:
    /// whether the flight is another one
    pub fn prepare(&mut self, flight: &Arc<Flight>, ground: Option<&Arc<Flight>>) -> bool {
        let another = self.prepare_flight(flight);
        let same = match (ground, &self.ground) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return another;
        }
        self.lines.retain(|line| flight.has(line.channel));
        if let Some(ground) = ground {
            // Those the log recorded stay
            let only_ground = |channel: &Channel| !flight.has(*channel);
            for channel in [ground::GROUND_HEIGHT, ground::ABOVE_GROUND]
                .into_iter()
                .filter(only_ground)
            {
                if !self.has(channel) {
                    self.lines.extend(Line::of(channel, ground));
                }
            }
        }
        self.ground = ground.cloned();
        another
    }

    fn prepare_flight(&mut self, flight: &Arc<Flight>) -> bool {
        if self.is_of(flight) {
            return false;
        }
        self.ground = None;
        let two = two_packs(flight);
        // A channel in two charts has its levels once
        let channels: BTreeSet<Channel> = Chart::LINES
            .iter()
            .chain(&[Chart::Cells(2)])
            .flat_map(|chart| chart.series(two))
            .map(|s| s.channel)
            .collect();
        let lines = channels.into_iter();
        self.lines = lines
            .filter_map(|channel| Line::of(channel, flight))
            .collect();
        self.lanes = states::lanes(flight);
        self.modes = states::modes(flight);
        self.yaw_turns = yaw_response(flight)
            .map(|yaw| yaw.turns)
            .unwrap_or_default();
        self.yaw_shown = yaw_shown(flight);
        self.flight = Some(flight.clone());
        true
    }

    /// The lowest and highest values of lines over the time shown, as drawn, a little room around
    /// them; none without values
    pub fn extent<'a>(
        &self,
        lines: impl Iterator<Item = &'a Trace>,
        (from, to): (f64, f64),
        max: usize,
        units: Units,
    ) -> Option<(f64, f64)> {
        let (low, high) = lines
            .flat_map(|line| {
                self.pyramid(line.channel)
                    .into_iter()
                    .flat_map(move |pyramid| pyramid.visible(from, to, max).iter())
                    .map(move |point| line_value(line, units, point[1]))
            })
            .filter(|v| v.is_finite())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
        if low > high {
            return None;
        }
        let room = if high > low { (high - low) * 0.05 } else { 1.0 };
        Some((low - room, high + room))
    }
}

/// The runs of known values, so that the line breaks where values are missing, and where an
/// angle that `wraps` goes round (from 359° to 0°)
fn runs(points: &[[f64; 2]], wraps: bool) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
    points
        .split(|p| p[1].is_nan())
        .filter(|run| !run.is_empty())
        .flat_map(move |run| {
            run.chunk_by(move |a, b| !wraps || (b[1] - a[1]).abs() <= 180.0)
                .map(<[_]>::to_vec)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_at_gaps_and_where_angles_go_round() {
        let nan = f64::NAN;
        let points = [
            [0.0, 350.0],
            [1.0, 355.0],
            [2.0, 2.0],
            [3.0, nan],
            [4.0, 5.0],
        ];
        assert_eq!(runs(&points, true).count(), 3);
        assert_eq!(runs(&points, false).count(), 2);
    }
}
