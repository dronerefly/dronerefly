//! A flight whose values keep what a sensor can tell, and no more: the rest of their digits is
//! noise, which takes most of the room in a file.

use crate::{Channel, Flight, Quantity, StreamData, Values};

/// How finely the values of a channel are kept, in its unit: none for those kept as they are,
/// the counts, already whole, and the channels whose measure isn't known.
///
/// Checked on real flights: the totals, the events, the spectra and the step response stay the
/// same. A distance adds up the errors of the positions, hence theirs, about a millimeter.
fn step(channel: Channel) -> Option<f64> {
    Some(match channel.info().quantity {
        // To the millimeter, or better, once corrected
        Quantity::Length if matches!(channel, Channel::Rtk(_)) => 0.001,
        Quantity::Coordinate => 1e-8,
        Quantity::Length
        | Quantity::Speed
        | Quantity::Angle
        | Quantity::AngularSpeed
        | Quantity::Current
        | Quantity::Energy
        | Quantity::Percent => 0.01,
        Quantity::Acceleration | Quantity::Voltage | Quantity::Ratio => 0.001,
        Quantity::Temperature | Quantity::MagneticField | Quantity::Power | Quantity::Duration => {
            0.1
        }
        Quantity::RotationSpeed | Quantity::Charge => 1.0,
        Quantity::Count | Quantity::State | Quantity::Records | Quantity::Other => return None,
    })
}

/// The nearest multiple of a power of two, whose last bits are all 0: they compress to nothing
fn round(value: f64, power: f64, wraps: bool) -> f64 {
    let rounded = (value / power).round() * power;
    // North is 0°, never 360°
    if wraps && value < 360.0 && rounded >= 360.0 {
        return 0.0;
    }
    // Without the sign of -0
    rounded + 0.0
}

impl Flight {
    /// The flight with its sampled values rounded to the precision of the sensors, for a smaller
    /// file, and what is computed worked out again from them. Its source tells it is rounded.
    pub fn rounded(&self) -> Flight {
        let mut data = self.data();
        for stream in &mut data.streams {
            let StreamData::Sampled { series, .. } = &mut stream.data else {
                continue;
            };
            for (channel, series) in series {
                let Some(step) = step(*channel) else {
                    continue;
                };
                let power = step.log2().floor().exp2();
                let wraps = channel.info().wraps;
                match series {
                    Values::F32(values) => {
                        for value in values {
                            *value = round(f64::from(*value), power, wraps) as f32;
                        }
                    }
                    Values::F64(values) => {
                        for value in values {
                            *value = round(*value, power, wraps);
                        }
                    }
                }
            }
        }
        data.meta.source.rounded = true;
        Flight::new(data)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Angle, ChannelKind, FlightData, FrameData, LogMeta};

    #[test]
    fn north_is_0_however_it_is_written() {
        let yaw = Channel::Attitude(Angle::Yaw);
        let frames = FrameData {
            t: vec![0.0, 1.0, 2.0],
            series: BTreeMap::from([(yaw, Values::F32(vec![360.0, 359.5, f32::NAN]))]),
            ..FrameData::default()
        };
        let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames));
        let values = flight.values(yaw).unwrap();
        assert_eq!((values.get(0), values.get(1)), (0.0, 359.5));
        assert!(values.get(2).is_nan());
    }

    #[test]
    fn values_are_kept_to_the_precision_of_their_sensor() {
        let kind = ChannelKind::Sampled;
        let custom = Channel::custom("x_tiny", "Tiny", "T", kind).unwrap();
        let series = BTreeMap::from([
            (
                Channel::Latitude,
                Values::F64(vec![45.899_234_567_891, 45.9]),
            ),
            (
                Channel::HeightAboveTakeoff,
                Values::F32(vec![12.345_678, f32::NAN]),
            ),
            (
                Channel::DirectionOfTravel,
                Values::F32(vec![359.999, -0.001]),
            ),
            (
                Channel::Attitude(Angle::Yaw),
                Values::F32(vec![-179.123, 90.0]),
            ),
            (Channel::GnssSatellites, Values::F32(vec![17.0, 18.0])),
            (custom, Values::F32(vec![0.000_012, 0.0])),
        ]);
        let frames = FrameData {
            t: vec![0.0, 1.0],
            series,
            ..FrameData::default()
        };
        let flight = Flight::new(FlightData::from_frames(LogMeta::default(), frames));
        assert!(!flight.meta.source.rounded);
        let rounded = flight.rounded();
        assert!(rounded.meta.source.rounded);

        let get = |channel, i| rounded.values(channel).unwrap().get(i);
        let error = (get(Channel::Latitude, 0) - 45.899_234_567_891).abs();
        assert!(error > 0.0 && error <= 0.5e-8, "{error}");
        let height = get(Channel::HeightAboveTakeoff, 0);
        assert!((height - 12.345_678).abs() <= 0.005 && height != f64::from(12.345_678_f32));
        assert!(get(Channel::HeightAboveTakeoff, 1).is_nan());
        assert_eq!(get(Channel::DirectionOfTravel, 0), 0.0);
        assert!(get(Channel::DirectionOfTravel, 1).is_sign_positive());
        assert_eq!(get(Channel::GnssSatellites, 0), 17.0);
        assert_eq!(get(custom, 0), f64::from(0.000_012_f32));
        // Once rounded, nothing changes any more
        assert_eq!(
            rounded.rounded().values(Channel::Latitude),
            rounded.values(Channel::Latitude)
        );
    }
}
