//! The units values are shown in, chosen in the settings: the model keeps SI units, converted
//! when they are shown, and shows a ratio in percent. The choices are those of the DJI apps.

use dronerefly_model::{Channel, Quantity};
use serde::{Deserialize, Serialize};

const FEET_PER_METER: f64 = 3.280_84;
const MPH_PER_METER_PER_SECOND: f64 = 2.236_94;
const KMH_PER_METER_PER_SECOND: f64 = 3.6;
const METERS_PER_MILE: f64 = 1_609.344;

/// What heights and distances are shown in, with the temperatures of who uses it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Length {
    #[default]
    Meters,
    /// And degrees Fahrenheit
    Feet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speed {
    #[default]
    MetersPerSecond,
    KilometersPerHour,
    MilesPerHour,
}

/// Kept by their name: see [`Units::name`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub struct Units {
    pub length: Length,
    pub speed: Speed,
}

impl Units {
    /// Meters, meters per second
    pub const METRIC: Units = Units {
        length: Length::Meters,
        speed: Speed::MetersPerSecond,
    };
    /// Meters, kilometers per hour
    pub const METRIC_KMH: Units = Units {
        length: Length::Meters,
        speed: Speed::KilometersPerHour,
    };
    /// Feet, miles per hour, degrees Fahrenheit
    pub const IMPERIAL: Units = Units {
        length: Length::Feet,
        speed: Speed::MilesPerHour,
    };

    /// Those that go together
    pub const ALL: [Units; 3] = [Units::METRIC, Units::METRIC_KMH, Units::IMPERIAL];

    pub fn label(self) -> &'static str {
        match (self.length, self.speed) {
            (Length::Meters, Speed::MetersPerSecond) => "Metric, m/s",
            (Length::Meters, Speed::KilometersPerHour) => "Metric, km/h",
            (Length::Meters, Speed::MilesPerHour) => "Metric, mph",
            (Length::Feet, Speed::MetersPerSecond) => "Imperial, m/s",
            (Length::Feet, Speed::KilometersPerHour) => "Imperial, km/h",
            (Length::Feet, Speed::MilesPerHour) => "Imperial",
        }
    }

    /// As in the commands and in what is kept
    pub fn name(self) -> &'static str {
        match (self.length, self.speed) {
            (Length::Meters, Speed::MetersPerSecond) => "metric",
            (Length::Meters, Speed::KilometersPerHour) => "kmh",
            (Length::Meters, Speed::MilesPerHour) => "m-mph",
            (Length::Feet, Speed::MetersPerSecond) => "ft-ms",
            (Length::Feet, Speed::KilometersPerHour) => "ft-kmh",
            (Length::Feet, Speed::MilesPerHour) => "imperial",
        }
    }

    /// From [`Units::name`]
    pub fn from_name(name: &str) -> Option<Units> {
        let lengths = [Length::Meters, Length::Feet];
        let speeds = [
            Speed::MetersPerSecond,
            Speed::KilometersPerHour,
            Speed::MilesPerHour,
        ];
        let mut all = lengths
            .into_iter()
            .flat_map(|length| speeds.map(|speed| Units { length, speed }));
        all.find(|units| units.name() == name)
    }

    /// A value stored in its SI unit, in the unit shown
    pub fn convert(self, quantity: Quantity, value: f64) -> f64 {
        match (quantity, self.length, self.speed) {
            (Quantity::Length, Length::Feet, _) => value * FEET_PER_METER,
            (Quantity::Temperature, Length::Feet, _) => value * 9.0 / 5.0 + 32.0,
            (Quantity::Speed, _, Speed::KilometersPerHour) => value * KMH_PER_METER_PER_SECOND,
            (Quantity::Speed, _, Speed::MilesPerHour) => value * MPH_PER_METER_PER_SECOND,
            (Quantity::Ratio, ..) => value * 100.0,
            _ => value,
        }
    }

    /// The unit a quantity is shown in
    pub fn unit(self, quantity: Quantity) -> &'static str {
        match (quantity, self.length, self.speed) {
            (Quantity::Length, Length::Feet, _) => "ft",
            (Quantity::Temperature, Length::Feet, _) => "°F",
            (Quantity::Speed, _, Speed::KilometersPerHour) => "km/h",
            (Quantity::Speed, _, Speed::MilesPerHour) => "mph",
            (Quantity::Ratio, ..) => Quantity::Percent.unit(),
            _ => quantity.unit(),
        }
    }

    /// The unit a channel is shown in
    pub fn channel_unit(self, channel: Channel) -> &'static str {
        let info = channel.info();
        match info.quantity {
            // Shown as the file gives it
            Quantity::Other => info.unit,
            quantity => self.unit(quantity),
        }
    }

    /// A long distance, in kilometers or miles, and its unit
    pub fn distance(self, meters: f64) -> (f64, &'static str) {
        match self.length {
            Length::Feet => (meters / METERS_PER_MILE, "mi"),
            Length::Meters => (meters / 1000.0, "km"),
        }
    }
}

impl From<Units> for &'static str {
    fn from(units: Units) -> &'static str {
        units.name()
    }
}

impl TryFrom<String> for Units {
    type Error = String;

    fn try_from(name: String) -> Result<Units, String> {
        // Those of the first saved states
        let name = match name.as_str() {
            "Metric" => "metric",
            "MetricKmh" => "kmh",
            "Imperial" => "imperial",
            name => name,
        };
        Units::from_name(name).ok_or_else(|| format!("unknown units: {name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_converted_from_si() {
        let feet = Units::IMPERIAL.convert(Quantity::Length, 100.0);
        assert!((feet - 328.084).abs() < 1e-6);
        let kmh = Units::METRIC_KMH.convert(Quantity::Speed, 10.0);
        assert!((kmh - 36.0).abs() < 1e-9);
        assert_eq!(Units::IMPERIAL.convert(Quantity::Temperature, 100.0), 212.0);
        assert_eq!(Units::IMPERIAL.convert(Quantity::Percent, 50.0), 50.0);
        assert_eq!(Units::METRIC.convert(Quantity::Ratio, -0.5), -50.0);
        assert_eq!(Units::METRIC.unit(Quantity::Ratio), "%");
        assert_eq!(Units::METRIC.unit(Quantity::Speed), "m/s");
        assert_eq!(Units::IMPERIAL.distance(1609.344), (1.0, "mi"));
    }

    #[test]
    fn a_speed_goes_with_any_length_and_is_kept_by_its_name() {
        let units = Units {
            length: Length::Feet,
            speed: Speed::KilometersPerHour,
        };
        assert_eq!(units.unit(Quantity::Length), "ft");
        assert_eq!(units.unit(Quantity::Speed), "km/h");
        let kept = serde_json::to_string(&units).unwrap();
        assert_eq!(kept, r#""ft-kmh""#);
        assert_eq!(serde_json::from_str::<Units>(&kept).unwrap(), units);
        for units in Units::ALL {
            assert_eq!(Units::from_name(units.name()), Some(units));
        }
        assert!(serde_json::from_str::<Units>(r#""furlongs""#).is_err());
    }
}
