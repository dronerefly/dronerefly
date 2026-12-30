//! The totals, by the filters of the list: they are always about the same flights.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::tz::Offset;

use super::Held;
use dronerefly_library::{
    DayTotal, EquipmentKind, EquipmentTotal, FlightRow, MonthTotal, Query, Records, Stats, Total,
};

/// Seconds in the air, or of the log when it can't tell
fn time(row: &FlightRow) -> Option<f64> {
    row.air_time.or(row.duration)
}

fn add(total: &mut Total, row: &FlightRow) {
    total.flights += 1;
    total.time += time(row).unwrap_or_default();
    total.distance += row.distance.unwrap_or_default();
    total.without_time += u64::from(time(row).is_none());
    total.without_distance += u64::from(row.distance.is_none());
}

impl Held {
    pub(super) fn stats(&self, query: &Query) -> Stats {
        let rows: Vec<&FlightRow> = (self.fitting(query).into_iter())
            .map(|flight| &flight.row)
            .collect();
        let mut stats = Stats::default();
        let mut aircraft = BTreeMap::new();
        let mut batteries = BTreeMap::new();
        let mut months: BTreeMap<String, Total> = BTreeMap::new();
        let mut days: BTreeMap<Date, Total> = BTreeMap::new();
        for row in &rows {
            add(&mut stats.total, row);
            stats.photos += u64::from(row.photos.unwrap_or_default());
            stats.videos += u64::from(row.videos.unwrap_or_default());

            let serial = row.aircraft.serial.as_ref();
            // Those without a serial, by model
            let model = row.aircraft.model.as_ref();
            let one: &mut EquipmentTotal = aircraft
                .entry((serial, model.filter(|_| serial.is_none())))
                .or_default();
            // The model is that of the last flight
            if one.total.flights == 0 || row.start > one.last_flight {
                one.model = model.cloned();
            }
            count(one, row);

            let mut cycles = BTreeMap::new();
            for battery in &row.batteries {
                if let Some(serial) = &battery.serial {
                    let most: &mut Option<u32> = cycles.entry(Some(serial)).or_default();
                    *most = battery.cycles.max(*most);
                }
            }
            if cycles.is_empty() {
                cycles.insert(None, None);
            }
            for (serial, cycles) in cycles {
                let one: &mut EquipmentTotal = batteries.entry(serial).or_default();
                one.cycles = cycles.max(one.cycles);
                count(one, row);
            }

            if let Some(day) = day(row) {
                let month = format!("{:04}-{:02}", day.year(), day.month());
                add(months.entry(month).or_default(), row);
                add(days.entry(day).or_default(), row);
            }
        }

        let named = |kind, serial: Option<&String>, one: EquipmentTotal| EquipmentTotal {
            serial: serial.cloned(),
            name: serial.and_then(|serial| {
                let name = self.names.get(&(kind, serial.clone()));
                name.map(|(name, _)| name.clone())
            }),
            ..one
        };
        stats.aircraft = (aircraft.into_iter())
            .map(|((serial, _), one)| named(EquipmentKind::Aircraft, serial, one))
            .collect();
        stats.batteries = (batteries.into_iter())
            .map(|(serial, one)| named(EquipmentKind::Battery, serial, one))
            .collect();
        for all in [&mut stats.aircraft, &mut stats.batteries] {
            // Those that fly as much stay by serial, then by model
            all.sort_by(|a, b| {
                let unknown = |one: &EquipmentTotal| one.serial.is_none() && one.model.is_none();
                let flights = |one: &EquipmentTotal| Reverse(one.total.flights);
                (unknown(a).cmp(&unknown(b)))
                    .then_with(|| b.total.time.total_cmp(&a.total.time))
                    .then_with(|| flights(a).cmp(&flights(b)))
            });
        }
        let months = months.into_iter();
        stats.months = months
            .map(|(month, total)| MonthTotal { month, total })
            .collect();
        let days = days.into_iter();
        stats.days = days
            .map(|(day, total)| DayTotal {
                day,
                flights: total.flights,
                time: total.time,
            })
            .collect();
        stats.records = Records {
            longest: record(&rows, time),
            farthest: record(&rows, |row| row.max_distance),
            highest: record(&rows, |row| row.max_height),
            fastest: record(&rows, |row| row.max_speed),
        };
        stats
    }
}

fn count(one: &mut EquipmentTotal, row: &FlightRow) {
    add(&mut one.total, row);
    one.last_flight = one.last_flight.max(row.start);
}

/// As the list tells the dates: in the local time of the flight, in UTC when it isn't known
pub(super) fn day(row: &FlightRow) -> Option<Date> {
    let offset = Offset::from_seconds(row.utc_offset.unwrap_or_default()).ok()?;
    Some(offset.to_datetime(row.start?).date())
}

/// The flight with the most of something, the first added of those that have as much
fn record(rows: &[&FlightRow], of: impl Fn(&FlightRow) -> Option<f64>) -> Option<FlightRow> {
    let mut best = (0.0, None);
    for row in rows {
        if let Some(value) = of(row).filter(|value| *value > best.0) {
            best = (value, Some(*row));
        }
    }
    best.1.cloned()
}
