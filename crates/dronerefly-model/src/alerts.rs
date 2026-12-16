//! How much a value of a flight calls for attention: nothing, a caution or a danger. One set of
//! thresholds for every panel and report, so that a value reads the same everywhere. Some come
//! from the log itself, as the warnings of the charge the pilot set; the others are calibrated on
//! a corpus of 140 flights of many aircraft, so that a sound flight stays mostly uncolored.

use crate::{BatteryChannel, BatteryId, Channel, FlightLog};

/// A value that calls for attention, by how much
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Alert {
    /// To watch: amber
    Caution,
    /// A problem: red
    Danger,
}

/// The values from which a channel calls for attention: under its thresholds, or from them up
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zones {
    pub caution: f64,
    pub danger: f64,
    /// Whether the alerts are under the thresholds, as for a voltage, rather than from them up
    pub below: bool,
}

impl Zones {
    pub const fn below(caution: f64, danger: f64) -> Self {
        Zones {
            caution,
            danger,
            below: true,
        }
    }

    pub const fn above(caution: f64, danger: f64) -> Self {
        Zones {
            caution,
            danger,
            below: false,
        }
    }

    /// The alert of a value, none for a missing one
    pub fn of(&self, value: f64) -> Option<Alert> {
        let past = |threshold: f64| {
            if self.below {
                value < threshold
            } else {
                value >= threshold
            }
        };
        if value.is_nan() {
            None
        } else if past(self.danger) {
            Some(Alert::Danger)
        } else if past(self.caution) {
            Some(Alert::Caution)
        } else {
            None
        }
    }
}

/// Volts of the lowest cell. In the air, the lowest cell of a flight goes under 3.5 V in one
/// flight out of fourteen of the corpus, under 3.3 V in two out of 135.
pub const CELL_VOLTAGE: Zones = Zones::below(3.5, 3.3);
/// Volts between the highest and the lowest cell. Under load the cells part for a moment even
/// in a sound battery: the most of a flight passes 0.07 V in two flights out of five of the
/// corpus, 0.15 V in one out of twenty.
pub const CELL_IMBALANCE: Zones = Zones::above(0.07, 0.15);
/// Satellites in view. In the air, a flight sees fewer than 8 in one flight out of eight of the
/// corpus, fewer than 6 in one out of eighteen; fewer than 10 would color one flight in four.
pub const SATELLITES: Zones = Zones::below(8.0, 6.0);
/// The position's quality, from 0 to 5: 2 and under is a weak fix, 1 and under hardly any
pub const GNSS_SIGNAL_LEVEL: Zones = Zones::below(3.0, 2.0);
/// The radio link, in percent: the logs of the corpus have none, these are the usual marks
pub const SIGNAL: Zones = Zones::below(40.0, 20.0);
/// Meters to the nearest obstacle a sensor sees
pub const OBSTACLE: Zones = Zones::below(10.0, 4.0);
/// The charge, in percent, when the log doesn't give the warnings the pilot set
pub const CHARGE: Zones = Zones::below(30.0, 15.0);

/// The alert of a channel's value at a frame of the flight, none for a channel without
/// thresholds. The charge is weighed against the warnings the pilot set, and against what the
/// aircraft needs, at that frame, to return home (a caution: it returns) and to land where it is
/// (a danger: it can only land).
pub fn alert(flight: &FlightLog, channel: Channel, frame: usize, value: f64) -> Option<Alert> {
    match channel {
        Channel::Battery(_, BatteryChannel::ChargeLevel) => charge(flight, frame, value),
        Channel::Battery(_, BatteryChannel::CellVoltage(_)) => CELL_VOLTAGE.of(value),
        Channel::Battery(_, BatteryChannel::CellImbalance) => CELL_IMBALANCE.of(value),
        Channel::Satellites => SATELLITES.of(value),
        Channel::GnssSignalLevel => GNSS_SIGNAL_LEVEL.of(value),
        Channel::Signal(_) => SIGNAL.of(value),
        Channel::Obstacle(_) => OBSTACLE.of(value),
        _ => None,
    }
}

/// The zones of the charge at a frame: the warnings the pilot set, or the defaults
pub fn charge_zones(flight: &FlightLog, frame: usize) -> Zones {
    let set = |channel| {
        flight
            .series(Channel::Battery(BatteryId::Total, channel))
            .map(|series| series.get(frame))
            .filter(|warning| *warning > 0.0)
    };
    Zones {
        // At the warning, not under it: the aircraft warns as the charge reaches it
        caution: set(BatteryChannel::LowThreshold).map_or(CHARGE.caution, |w| w + 0.5),
        danger: set(BatteryChannel::CriticalThreshold).map_or(CHARGE.danger, |w| w + 0.5),
        below: true,
    }
}

fn charge(flight: &FlightLog, frame: usize, value: f64) -> Option<Alert> {
    let reached = |channel, alert| {
        flight
            .series(Channel::Battery(BatteryId::Total, channel))
            .map(|series| series.get(frame))
            .filter(|needed| *needed > 0.0 && value <= *needed)
            .map(|_| alert)
    };
    [
        charge_zones(flight, frame).of(value),
        reached(BatteryChannel::ReturnCharge, Alert::Caution),
        reached(BatteryChannel::LandCharge, Alert::Danger),
    ]
    .into_iter()
    .flatten()
    .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, Series, Timeline};

    #[test]
    fn a_value_falls_in_the_zone_of_its_threshold() {
        assert_eq!(CELL_VOLTAGE.of(3.6), None);
        assert_eq!(CELL_VOLTAGE.of(3.45), Some(Alert::Caution));
        assert_eq!(CELL_VOLTAGE.of(3.2), Some(Alert::Danger));
        assert_eq!(CELL_IMBALANCE.of(0.069), None);
        assert_eq!(CELL_IMBALANCE.of(0.07), Some(Alert::Caution));
        assert_eq!(CELL_IMBALANCE.of(0.15), Some(Alert::Danger));
        assert_eq!(SATELLITES.of(f64::NAN), None);
    }

    #[test]
    fn the_charge_is_weighed_against_the_warnings_set_and_the_way_home() {
        let total = |channel| Channel::Battery(BatteryId::Total, channel);
        let flight = |series: Vec<(BatteryChannel, f32)>| {
            FlightLog::new(FlightData {
                timeline: Timeline::new(None, vec![0.0]),
                series: series
                    .into_iter()
                    .map(|(channel, value)| (total(channel), Series::F32(vec![value])))
                    .collect(),
                ..FlightData::default()
            })
        };
        let charge = total(BatteryChannel::ChargeLevel);

        // Without warnings in the log, the defaults
        let bare = flight(vec![]);
        assert_eq!(alert(&bare, charge, 0, 40.0), None);
        assert_eq!(alert(&bare, charge, 0, 25.0), Some(Alert::Caution));
        assert_eq!(alert(&bare, charge, 0, 12.0), Some(Alert::Danger));

        // The pilot's warnings, from the value they are set at
        let set = flight(vec![
            (BatteryChannel::LowThreshold, 20.0),
            (BatteryChannel::CriticalThreshold, 10.0),
        ]);
        assert_eq!(alert(&set, charge, 0, 25.0), None);
        assert_eq!(alert(&set, charge, 0, 20.0), Some(Alert::Caution));
        assert_eq!(alert(&set, charge, 0, 10.0), Some(Alert::Danger));

        // At what it needs to return home, then at what it needs to land
        let far = flight(vec![
            (BatteryChannel::LowThreshold, 20.0),
            (BatteryChannel::CriticalThreshold, 10.0),
            (BatteryChannel::ReturnCharge, 40.0),
            (BatteryChannel::LandCharge, 30.0),
        ]);
        assert_eq!(alert(&far, charge, 0, 41.0), None);
        assert_eq!(alert(&far, charge, 0, 40.0), Some(Alert::Caution));
        assert_eq!(alert(&far, charge, 0, 30.0), Some(Alert::Danger));
    }
}
