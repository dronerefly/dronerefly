use jiff::civil::Date;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::FlightRow;

/// The totals of the flights that fit some filters. What isn't known is told, never counted as zero
/// in silence.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub total: Total,
    pub photos: u64,
    pub videos: u64,
    /// The most flown first
    pub aircraft: Vec<EquipmentTotal>,
    /// The most flown first. A flight with two batteries counts for each.
    pub batteries: Vec<EquipmentTotal>,
    /// Those with flights, in the order of time. A flight without a date is in none.
    pub months: Vec<MonthTotal>,
    /// The same day by day
    pub days: Vec<DayTotal>,
    pub records: Records,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Total {
    pub flights: u64,
    /// Seconds: in the air, or of the log when it can't tell
    pub time: f64,
    /// Meters
    pub distance: f64,
    /// Flights counted, but with no time or no distance to add
    pub without_time: u64,
    pub without_distance: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EquipmentTotal {
    /// None: the flights that don't tell it, those of an aircraft by model
    pub serial: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub total: Total,
    /// The highest count seen, of a battery
    pub cycles: Option<u32>,
    pub last_flight: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MonthTotal {
    /// "2026-12", in the local time of the flights
    pub month: String,
    pub total: Total,
}

/// Short, as there may be thousands
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DayTotal {
    /// In the local time of the flights
    pub day: Date,
    pub flights: u64,
    /// As [`Total::time`]
    pub time: f64,
}

/// The flights that went the farthest in each way
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Records {
    pub longest: Option<FlightRow>,
    /// From home
    pub farthest: Option<FlightRow>,
    pub highest: Option<FlightRow>,
    pub fastest: Option<FlightRow>,
}
