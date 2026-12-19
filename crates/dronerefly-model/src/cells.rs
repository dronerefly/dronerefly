//! How the cells of a battery held up in the air: how long they parted and sagged past the
//! thresholds of [`alerts`], and which cell lagged behind the others. A short spike under load is
//! common in a sound battery; a deviation that lasts, always from the same cell, marks a cell
//! that is wearing out.

use serde::Serialize;

use crate::alerts::{self, Alert};
use crate::{BatteryChannel, BatteryId, Channel, FlightLog, Phase};

/// The cells of a battery over the flight
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CellHealth {
    /// Seconds weighed: in the air, or the whole log when it can't tell
    pub time: f64,
    /// Seconds with the deviation in the caution zone or past it, then in the danger zone
    pub unbalanced: [f64; 2],
    /// Seconds with the lowest cell in the caution zone or under it, then in the danger zone
    pub low: [f64; 2],
    /// The cell lowest the most while the deviation is in the caution zone, from 1, with its
    /// share of that time; none for a battery that never parted, or without the cells' voltages
    pub weakest: Option<(u8, f64)>,
}

/// Seconds a deviation stays in the caution zone before it calls for attention: shorter, it is a
/// spike under load. In the air, 7 flights out of the 144 of the corpus with their cells pass it.
pub const UNBALANCED_FOR: f64 = 30.0;
/// Seconds a deviation stays in the caution zone, mostly from one cell, before it is a danger: a
/// cell wearing out. One flight of the corpus passes it, its first cell the lowest all along.
pub const WORN_FOR: f64 = 120.0;
/// The share of the time unbalanced one cell is the lowest for it to be wearing out
pub const WORN_SHARE: f64 = 0.7;
/// Seconds a deviation or the lowest cell stays in a zone before it calls for attention, except
/// a deviation in the caution zone. The lowest cell stays 10 s under 3.5 V in 13 flights of the
/// corpus, under 3.3 V in 7; no deviation stays 10 s past 0.15 V.
pub const HELD_FOR: f64 = 10.0;

impl CellHealth {
    /// How much the cells call for attention: a zone held long enough
    pub fn alert(&self) -> Option<Alert> {
        self.balance_alert().max(self.voltage_alert())
    }

    /// How much the cells' deviation calls for attention: long in the caution zone, in the
    /// danger zone, or long from one cell wearing out
    pub fn balance_alert(&self) -> Option<Alert> {
        let [unbalanced, very_unbalanced] = self.unbalanced;
        let worn =
            unbalanced >= WORN_FOR && self.weakest.is_some_and(|(_, share)| share >= WORN_SHARE);
        if very_unbalanced >= HELD_FOR || worn {
            Some(Alert::Danger)
        } else if unbalanced >= UNBALANCED_FOR {
            Some(Alert::Caution)
        } else {
            None
        }
    }

    /// How much the lowest cell's voltage calls for attention
    pub fn voltage_alert(&self) -> Option<Alert> {
        let [low, very_low] = self.low;
        if very_low >= HELD_FOR {
            Some(Alert::Danger)
        } else if low >= HELD_FOR {
            Some(Alert::Caution)
        } else {
            None
        }
    }

    /// Whether a cell is wearing out: unbalanced long, mostly the same cell the lowest
    pub fn weak_cell(&self) -> Option<u8> {
        let (cell, share) = self.weakest?;
        (self.unbalanced[0] >= UNBALANCED_FOR && share >= WORN_SHARE).then_some(cell)
    }
}

/// The cells of a battery, none without its cells nor its deviation
pub fn cell_health(flight: &FlightLog, battery: BatteryId) -> Option<CellHealth> {
    let mut channels: Vec<(u8, Channel)> = flight
        .channels()
        .filter_map(|channel| match channel {
            Channel::Battery(id, BatteryChannel::CellVoltage(cell)) if id == battery => {
                Some((cell, channel))
            }
            _ => None,
        })
        .collect();
    channels.sort_by_key(|(cell, _)| *cell);
    let imbalance = Channel::Battery(battery, BatteryChannel::CellImbalance);
    // At the records of the fastest of them
    let all: Vec<Channel> = channels
        .iter()
        .map(|(_, c)| *c)
        .chain([imbalance])
        .collect();
    let s = flight.streams.fastest(&all)?;
    let timeline = flight.streams.timeline(s);
    let cells: Vec<(u8, std::borrow::Cow<crate::Series>)> = channels
        .iter()
        .filter_map(|&(cell, channel)| Some((cell, flight.streams.on(s, channel)?)))
        .collect();
    let deviation = flight.streams.on(s, imbalance);
    let deviation = deviation.as_deref();

    // In the air only: on the ground, without load, the cells say little
    let weighed = |t: f64| {
        flight.summary.air_time.is_none() || flight.phase_at(t).is_some_and(|p| p != Phase::Ground)
    };
    let mut health = CellHealth {
        time: 0.0,
        unbalanced: [0.0; 2],
        low: [0.0; 2],
        weakest: None,
    };
    // Seconds each cell was the lowest while the deviation was in the caution zone
    let mut lowest_for = vec![0.0; cells.len()];
    for i in 0..timeline.len().saturating_sub(1) {
        let t = timeline.t[i];
        if timeline.is_gap(i) || !weighed(t) {
            continue;
        }
        let dt = timeline.t[i + 1] - t;
        health.time += dt;

        let voltages: Vec<f64> = cells
            .iter()
            .map(|(_, series)| series.get(i))
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        let lowest = voltages.iter().copied().reduce(f64::min);
        let spread = deviation
            .map(|s| s.get(i))
            .filter(|v| !v.is_nan())
            .or_else(|| {
                let highest = voltages.iter().copied().reduce(f64::max)?;
                (voltages.len() > 1).then(|| highest - lowest.unwrap_or(highest))
            });

        if let Some(spread) = spread {
            let zone = alerts::CELL_IMBALANCE.of(spread);
            add(&mut health.unbalanced, zone, dt);
            if zone.is_some() {
                let lowest_cell = cells
                    .iter()
                    .enumerate()
                    .map(|(index, (_, series))| (index, series.get(i)))
                    .filter(|(_, v)| v.is_finite() && *v > 0.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((index, _)) = lowest_cell {
                    lowest_for[index] += dt;
                }
            }
        }
        if let Some(lowest) = lowest {
            add(&mut health.low, alerts::CELL_VOLTAGE.of(lowest), dt);
        }
    }

    let parted: f64 = lowest_for.iter().sum();
    health.weakest = lowest_for
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .filter(|_| parted > 0.0)
        .map(|(index, time)| (cells[index].0, time / parted));
    Some(health)
}

/// Adds the time of a frame to its zone, and to the caution's for a danger
fn add(zones: &mut [f64; 2], zone: Option<Alert>, dt: f64) {
    match zone {
        Some(Alert::Danger) => {
            zones[0] += dt;
            zones[1] += dt;
        }
        Some(Alert::Caution) => zones[0] += dt,
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, Frames, LogMeta, Series};

    /// A battery of three cells over 100 s at 1 Hz, the third sagging from 40 s on
    fn flight(sag: f32) -> FlightLog {
        let frames = 101;
        let cell = |n: u8| Channel::Battery(BatteryId::Total, BatteryChannel::CellVoltage(n));
        let sound: Vec<f32> = vec![3.9; frames];
        let third: Vec<f32> = (0..frames)
            .map(|i| if i >= 40 { 3.9 - sag } else { 3.9 })
            .collect();
        let frames = Frames {
            t: (0..frames).map(|i| i as f64).collect(),
            series: [
                (cell(1), Series::F32(sound.clone())),
                (cell(2), Series::F32(sound)),
                (cell(3), Series::F32(third)),
            ]
            .into(),
            ..Frames::default()
        };
        FlightLog::new(FlightData::from_frames(LogMeta::default(), frames))
    }

    #[test]
    fn a_lasting_deviation_names_its_cell() {
        let health = cell_health(&flight(0.1), BatteryId::Total).unwrap();
        assert_eq!(health.time, 100.0);
        assert_eq!(health.unbalanced, [60.0, 0.0]);
        assert_eq!(health.low, [0.0, 0.0]);
        assert_eq!(health.weakest, Some((3, 1.0)));
        assert_eq!(health.weak_cell(), Some(3));
        assert_eq!(health.alert(), Some(Alert::Caution));
        // Longer, always from the same cell: worn out
        let worn = CellHealth {
            unbalanced: [WORN_FOR, 0.0],
            ..health
        };
        assert_eq!(worn.alert(), Some(Alert::Danger));
    }

    #[test]
    fn a_sound_battery_calls_for_nothing() {
        let health = cell_health(&flight(0.01), BatteryId::Total).unwrap();
        assert_eq!(health.unbalanced, [0.0, 0.0]);
        assert_eq!(health.weakest, None);
        assert_eq!(health.alert(), None);
        assert_eq!(cell_health(&flight(0.01), BatteryId::Pack(1)), None);
    }

    #[test]
    fn a_cell_under_the_danger_voltage_is_a_danger() {
        // 3.9 - 0.7 = 3.2 V, under 3.3 V for 60 s
        let health = cell_health(&flight(0.7), BatteryId::Total).unwrap();
        assert_eq!(health.low, [60.0, 60.0]);
        assert_eq!(health.alert(), Some(Alert::Danger));
    }
}
