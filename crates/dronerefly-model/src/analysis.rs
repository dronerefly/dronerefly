//! What a flight comes to beyond its summary, worked out from its channels: the highest altitude,
//! the time in each flight mode, how the heading follows the yaw stick, how far a full charge
//! goes, and what each battery went through. As values, for any reader to show as it likes.

use serde::Serialize;

use crate::cells::cell_health;
use crate::performance::{efficiency, yaw_response};
use crate::{BatteryChannel, BatteryId, BatteryInfo, Channel, FlightLog, Series};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    /// Meters above the sea
    pub max_altitude: Option<f64>,
    /// The time in each flight mode, the longest first
    pub flight_modes: Vec<ModeTime>,
    /// The mean delay of the heading after the yaw stick, in seconds, to each side
    pub yaw_response: Option<Sides>,
    /// How long and how far a full charge would carry the aircraft at the flight's pace
    pub full_charge: Option<FullCharge>,
    /// What the aircraft does when the link is lost, as set at the end of the log
    pub signal_lost_action: Option<String>,
    /// One per battery of the metadata, or one for the whole battery
    pub batteries: Vec<BatteryAnalysis>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModeTime {
    pub mode: String,
    /// Seconds
    pub time: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sides {
    pub left: Option<f64>,
    pub right: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FullCharge {
    /// Seconds
    pub time: f64,
    /// Meters
    pub distance: Option<f64>,
}

/// A battery over the flight: its pack's own channels, the whole battery's for the first when the
/// pack has none
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatteryAnalysis {
    /// Which pack, from 1: none for the only battery
    pub pack: Option<u8>,
    /// Percent at the start and at the end
    pub charge: Option<[f64; 2]>,
    /// Milliampere-hours used
    pub consumed: Option<f64>,
    /// Volts, the lowest and the highest
    pub voltage: Option<[f64; 2]>,
    /// Volts
    pub lowest_cell: Option<f64>,
    /// The widest gap between its highest and lowest cell, in volts
    pub cell_imbalance: Option<f64>,
    pub cells: Option<CellTimes>,
    /// Degrees Celsius, the lowest and the highest
    pub temperature: Option<[f64; 2]>,
    /// Amperes
    pub peak_current: Option<f64>,
}

/// How long the cells were out of their zones in the air, in seconds
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CellTimes {
    /// In the air, where it is measured
    pub time: f64,
    /// Their gap past the caution, then past the danger of `alerts::CELL_IMBALANCE`
    pub unbalanced: [f64; 2],
    /// The lowest under the caution, then under the danger of `alerts::CELL_VOLTAGE`
    pub low: [f64; 2],
    /// The cell that sagged most, from 1, when one stands out
    pub weak_cell: Option<u8>,
}

impl FlightLog {
    pub fn analysis(&self) -> Analysis {
        let batteries = match self.meta.batteries.as_slice() {
            [] => vec![battery(self, None, true)],
            all => all
                .iter()
                .enumerate()
                .map(|(index, info)| battery(self, Some(info), index == 0))
                .collect(),
        };
        Analysis {
            max_altitude: self
                .series(Channel::AltitudeMsl)
                .and_then(|s| fold(s, f64::max)),
            flight_modes: flight_modes(self),
            yaw_response: yaw_response(self).map(|yaw| Sides {
                left: yaw.left.mean,
                right: yaw.right.mean,
            }),
            full_charge: efficiency(self).map(|e| FullCharge {
                time: e.full_charge_time,
                distance: e.full_charge_distance,
            }),
            signal_lost_action: last_state(self, Channel::SignalLostAction),
            batteries,
        }
    }
}

/// What a battery went through: `first` takes the whole battery's channels its pack lacks
pub fn battery(flight: &FlightLog, info: Option<&BatteryInfo>, first: bool) -> BatteryAnalysis {
    let id = info.map_or(BatteryId::Total, |b| b.id);
    let series = |channel: BatteryChannel| {
        let own = flight.series.get(&Channel::Battery(id, channel));
        own.or_else(|| {
            let total = Channel::Battery(BatteryId::Total, channel);
            first.then(|| flight.series.get(&total)).flatten()
        })
    };
    let ends = |channel| series(channel).and_then(ends);
    let range = |channel| {
        let series = series(channel)?;
        Some([fold(series, f64::min)?, fold(series, f64::max)?])
    };
    let most = |channel| series(channel).and_then(|s| fold(s, f64::max));
    let lowest_cell = flight
        .series
        .iter()
        .filter(|(channel, _)| {
            matches!(channel, Channel::Battery(b, BatteryChannel::CellVoltage(_)) if *b == id)
        })
        .filter_map(|(_, series)| fold(series, f64::min))
        .reduce(f64::min)
        .or_else(|| first.then_some(flight.summary.lowest_cell_voltage).flatten());
    let cells = cell_health(flight, id).or_else(|| {
        first
            .then(|| cell_health(flight, BatteryId::Total))
            .flatten()
    });
    BatteryAnalysis {
        pack: match id {
            BatteryId::Pack(pack) => Some(pack),
            BatteryId::Total => None,
        },
        charge: ends(BatteryChannel::ChargeLevel),
        consumed: ends(BatteryChannel::RemainingCapacity)
            .map(|[start, end]| start - end)
            .filter(|used| *used > 0.0),
        voltage: range(BatteryChannel::Voltage),
        lowest_cell,
        cell_imbalance: most(BatteryChannel::CellImbalance),
        cells: cells.filter(|c| c.time > 0.0).map(|c| CellTimes {
            time: c.time,
            unbalanced: c.unbalanced,
            low: c.low,
            weak_cell: c.weak_cell(),
        }),
        temperature: range(BatteryChannel::Temperature),
        peak_current: most(BatteryChannel::Current).filter(|a| *a > 0.0),
    }
}

fn flight_modes(flight: &FlightLog) -> Vec<ModeTime> {
    let (Some(states), t) = (flight.states(Channel::FlightMode), &flight.timeline.t) else {
        return Vec::new();
    };
    let Some(&last) = t.last() else {
        return Vec::new();
    };
    let time = |frame: usize| t.get(frame).copied().unwrap_or(last);
    let mut totals: Vec<ModeTime> = Vec::new();
    for (start, end, value) in states.runs(t.len()) {
        let spent = time(end) - time(start);
        match totals.iter_mut().find(|total| total.mode == value.label) {
            Some(total) => total.time += spent,
            None => totals.push(ModeTime {
                mode: value.label.clone(),
                time: spent,
            }),
        }
    }
    totals.sort_by(|a, b| b.time.total_cmp(&a.time));
    totals
}

/// The value a state channel ends the log with, none when it isn't known
fn last_state(flight: &FlightLog, channel: Channel) -> Option<String> {
    let last = flight.timeline.len().checked_sub(1)?;
    let value = flight.states(channel)?.at_frame(last)?;
    (value.label != "Unknown").then(|| value.label.clone())
}

/// The first and the last values that aren't missing
fn ends(series: &Series) -> Option<[f64; 2]> {
    let mut values = series.iter().filter(|v| !v.is_nan());
    let first = values.next()?;
    Some([first, values.last().unwrap_or(first)])
}

/// Folds the values that aren't missing
fn fold(series: &Series, f: fn(f64, f64) -> f64) -> Option<f64> {
    series.iter().filter(|v| !v.is_nan()).reduce(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, Timeline};

    #[test]
    fn a_battery_without_packs_is_the_whole_battery() {
        let charge = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        let capacity = Channel::Battery(BatteryId::Total, BatteryChannel::RemainingCapacity);
        let flight = FlightLog::new(FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0, 2.0]),
            series: [
                (charge, Series::F32(vec![f32::NAN, 90.0, 80.0])),
                (capacity, Series::F32(vec![3000.0, 2900.0, 2700.0])),
            ]
            .into(),
            ..FlightData::default()
        });
        let analysis = flight.analysis();
        let [battery] = analysis.batteries.as_slice() else {
            panic!("one battery");
        };
        assert_eq!(battery.pack, None);
        assert_eq!(battery.charge, Some([90.0, 80.0]));
        assert_eq!(battery.consumed, Some(300.0));
        assert_eq!(battery.voltage, None);
        assert!(analysis.flight_modes.is_empty() && analysis.max_altitude.is_none());
    }
}
