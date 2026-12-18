//! What the numbers of Betaflight and INAV mean: the bits of their modes, the phases of their
//! failsafe, the reasons of a disarming.

use dronerefly_model::{Severity, StateCategory};

/// The flight controller's firmware, from the header's revision
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Firmware {
    /// Major and minor version: 4.5, or 2025.12 since they are named after their year
    Betaflight(u32, u32),
    Inav(u32),
    Other,
}

impl Firmware {
    pub(crate) fn of_revision(revision: &str) -> Self {
        let mut words = revision.split_whitespace();
        let name = words.next().unwrap_or_default();
        let mut version = words
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|n| n.parse::<u32>().ok());
        let (major, minor) = (version.next().flatten(), version.next().flatten());
        match (name, major) {
            ("Betaflight", Some(major)) => Firmware::Betaflight(major, minor.unwrap_or(0)),
            ("INAV", Some(major)) => Firmware::Inav(major),
            _ => Firmware::Other,
        }
    }

    pub(crate) fn name(self) -> Option<&'static str> {
        match self {
            Firmware::Betaflight(..) => Some("Betaflight"),
            Firmware::Inav(_) => Some("INAV"),
            Firmware::Other => None,
        }
    }

    /// Meters in a unit of the GPS's altitude: decimeters since Betaflight 4, meters before and
    /// for INAV
    pub(crate) fn altitude_unit(self) -> f64 {
        match self {
            Firmware::Betaflight(major, _) if major >= 4 => 0.1,
            _ => 1.0,
        }
    }
}

/// The flight mode of the bits of the modes on, each the number of a mode: the angle and horizon
/// modes are the same for both firmwares, the others as each numbers them
pub(crate) fn flight_mode(firmware: Firmware, flags: u64) -> (&'static str, StateCategory) {
    let on = |bit: u32| flags >> bit & 1 == 1;
    let known = match firmware {
        // Their numbers until 4.5: those after may have moved
        Firmware::Betaflight(4, _) => [
            (27, "Turtle", StateCategory::Other),
            (7, "GPS Rescue", StateCategory::ReturnHome),
            (6, "Failsafe", StateCategory::Landing),
        ]
        .into_iter()
        .find(|(bit, _, _)| on(*bit)),
        Firmware::Inav(_) => [
            (18, "Failsafe", StateCategory::Landing),
            (8, "Return home", StateCategory::ReturnHome),
            (19, "Waypoints", StateCategory::Automatic),
            (9, "Position hold", StateCategory::Positioning),
            (35, "Course hold", StateCategory::Positioning),
            (3, "Altitude hold", StateCategory::Attitude),
            (10, "Manual", StateCategory::Manual),
        ]
        .into_iter()
        .find(|(bit, _, _)| on(*bit)),
        _ => None,
    };
    if let Some((_, label, category)) = known {
        return (label, category);
    }
    match () {
        _ if on(1) => ("Angle", StateCategory::Attitude),
        _ if on(2) => ("Horizon", StateCategory::Attitude),
        _ => ("Acro", StateCategory::Manual),
    }
}

/// What the failsafe does in a phase, from the first that isn't its rest
pub(crate) fn failsafe(firmware: Firmware, phase: i64) -> Option<(&'static str, bool)> {
    // The phase, and whether the flight controller takes the aircraft over
    let phases: &[(i64, &str, bool)] = match firmware {
        Firmware::Betaflight(..) => &[
            (1, "Signal lost", false),
            (2, "Failsafe landing", true),
            (3, "Failsafe landed", true),
            (6, "GPS Rescue on signal loss", true),
        ],
        Firmware::Inav(_) => &[
            (1, "Signal lost", false),
            (3, "Return home on signal loss", true),
            (4, "Failsafe landing", true),
            (5, "Failsafe landed", true),
        ],
        Firmware::Other => &[],
    };
    phases
        .iter()
        .find(|(number, _, _)| *number == phase)
        .map(|(_, what, takes_over)| (*what, *takes_over))
}

/// Why the flight controller disarmed, as Betaflight numbers it
pub(crate) fn disarm(firmware: Firmware, reason: u32) -> (Severity, String) {
    let why = match (firmware, reason) {
        (Firmware::Betaflight(..), 0) => Some(("arming disabled", Severity::Warning)),
        (Firmware::Betaflight(..), 1) => Some(("failsafe", Severity::Warning)),
        (Firmware::Betaflight(..), 2) => Some(("throttle low too long", Severity::Info)),
        (Firmware::Betaflight(..), 3) => Some(("sticks", Severity::Info)),
        (Firmware::Betaflight(..), 4) => Some(("switch", Severity::Info)),
        (Firmware::Betaflight(..), 5) => Some(("crash detected", Severity::Critical)),
        (Firmware::Betaflight(..), 6) => Some(("runaway takeoff", Severity::Critical)),
        (Firmware::Betaflight(..), 7) => Some(("GPS Rescue", Severity::Warning)),
        (Firmware::Betaflight(..), 8) => Some(("serial command", Severity::Info)),
        _ => None,
    };
    match why {
        Some((why, severity)) => (severity, format!("Disarmed: {why}")),
        None => (Severity::Info, "Disarmed".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_firmware_and_its_modes_are_known() {
        let betaflight = Firmware::of_revision("Betaflight 4.2.9 (e097f4ab7) STM32F7X2");
        assert_eq!(betaflight, Firmware::Betaflight(4, 2));
        assert_eq!(
            Firmware::of_revision("INAV 3.0.1 (753c4479) MATEKF405SE"),
            Firmware::Inav(3)
        );
        assert_eq!(
            Firmware::of_revision("Betaflight 2025.12.1 (abc) STM32H743"),
            Firmware::Betaflight(2025, 12)
        );
        // Armed alone: acro
        assert_eq!(flight_mode(betaflight, 1).0, "Acro");
        assert_eq!(flight_mode(betaflight, 1 | 1 << 1).0, "Angle");
        assert_eq!(flight_mode(betaflight, 1 | 1 << 1 | 1 << 7).0, "GPS Rescue");
        // A later Betaflight: only the modes numbered alike
        assert_eq!(
            flight_mode(Firmware::Betaflight(2025, 12), 1 << 7).0,
            "Acro"
        );
        assert_eq!(disarm(betaflight, 4).1, "Disarmed: switch");
        assert_eq!(
            failsafe(betaflight, 6),
            Some(("GPS Rescue on signal loss", true))
        );
    }
}
