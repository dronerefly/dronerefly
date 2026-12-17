//! The flight whole, in a flight file.

use dronerefly_model::FlightLog;
use dronerefly_parquet::FileError;

/// The flight file of a flight, which opens again as the flight it was
pub fn refly(flight: &FlightLog) -> Result<Vec<u8>, FileError> {
    dronerefly_parquet::write(flight)
}

/// The flight without the serial numbers of its aircraft, remote controller, cameras, gimbals and
/// batteries, as a log that doesn't tell them
pub fn without_serials(flight: &FlightLog) -> FlightLog {
    let mut flight = flight.clone();
    let meta = &mut flight.meta;
    meta.aircraft.serial = None;
    let devices = meta.remote.iter_mut();
    for device in devices.chain(&mut meta.cameras).chain(&mut meta.gimbals) {
        device.serial = None;
    }
    for battery in &mut meta.batteries {
        battery.serial = None;
    }
    flight
}

#[cfg(test)]
mod tests {
    use dronerefly_model::{BatteryId, BatteryInfo, Device};

    use super::*;
    use crate::tests::flight;

    #[test]
    fn no_serial_is_left_in_the_file() {
        let mut flight = flight(&[(45.0, 6.0, 0.0), (45.1, 6.1, 1.0)], None);
        let device = || Device {
            model: Some("Camera".into()),
            serial: Some("SECRET".into()),
            firmware: None,
        };
        flight.meta.aircraft.serial = Some("SECRET".into());
        flight.meta.remote = Some(device());
        flight.meta.cameras = vec![device()];
        flight.meta.gimbals = vec![device()];
        flight.meta.batteries = vec![BatteryInfo {
            id: BatteryId::Total,
            serial: Some("SECRET".into()),
            cell_count: Some(4),
            cycle_count: None,
            full_capacity: None,
            health: None,
            firmware: None,
        }];
        let has = |file: Vec<u8>| file.windows(6).any(|bytes| bytes == b"SECRET");
        assert!(has(refly(&flight).unwrap()));
        let without = without_serials(&flight);
        assert!(!has(refly(&without).unwrap()));
        assert_eq!(without.meta.batteries[0].cell_count, Some(4));
    }
}
