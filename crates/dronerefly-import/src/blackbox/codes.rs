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

/// The modes a firmware numbers, by the bit of their box, first the one that wins over the
/// others. A log's slow frames and events carry the first 32 bits of the boxes switched on
/// (`rcModeActivationMask`), as numbered in `src/main/fc/rc_modes.h`: a mode past bit 31 is never
/// logged, as INAV's course hold, cruise and turtle or Betaflight's launch control
fn modes(firmware: Firmware) -> &'static [(u32, &'static str, StateCategory)] {
    match firmware {
        // Betaflight 4.2 to 4.5, alike: the numbers of a later one may have moved
        Firmware::Betaflight(4, _) => &[
            (6, "Failsafe", StateCategory::Landing),
            (7, "GPS Rescue", StateCategory::ReturnHome),
            (27, "Turtle", StateCategory::Other),
            (5, "Passthrough", StateCategory::Manual),
            (1, "Angle", StateCategory::Attitude),
            (2, "Horizon", StateCategory::Attitude),
        ],
        // INAV 3.0 to 8, alike up to bit 31
        Firmware::Inav(_) => &[
            (18, "Failsafe", StateCategory::Landing),
            (8, "Return home", StateCategory::ReturnHome),
            (19, "Waypoints", StateCategory::Automatic),
            (14, "Launch", StateCategory::Automatic),
            (9, "Position hold", StateCategory::Positioning),
            (3, "Altitude hold", StateCategory::Attitude),
            (10, "Manual", StateCategory::Manual),
            (28, "Autotune", StateCategory::Other),
            (1, "Angle", StateCategory::Attitude),
            (2, "Horizon", StateCategory::Attitude),
        ],
        // Angle and horizon, numbered alike by both
        _ => &[
            (1, "Angle", StateCategory::Attitude),
            (2, "Horizon", StateCategory::Attitude),
        ],
    }
}

/// The bits of the boxes on that are flight modes: without the switches that aren't (the beeper,
/// the lights, the OSD, the cameras, the arming…), which change no flight mode
pub(crate) fn mode_bits(firmware: Firmware, flags: u64) -> u64 {
    let mask = (modes(firmware).iter()).fold(0, |mask, (bit, _, _)| mask | 1 << bit);
    flags & mask
}

/// The flight mode of the boxes on: the first known of the firmware, else acro
pub(crate) fn flight_mode(firmware: Firmware, flags: u64) -> (&'static str, StateCategory) {
    (modes(firmware).iter())
        .find(|(bit, _, _)| flags >> bit & 1 == 1)
        .map_or(("Acro", StateCategory::Manual), |(_, label, category)| {
            (label, *category)
        })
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
        // INAV's boxes: launch over angle, the autotune over acro
        let inav = Firmware::Inav(3);
        assert_eq!(flight_mode(inav, 1 | 1 << 1 | 1 << 14).0, "Launch");
        assert_eq!(flight_mode(inav, 1 | 1 << 28).0, "Autotune");
        assert_eq!(flight_mode(inav, 1 | 1 << 8 | 1 << 11).0, "Return home");
        // Past bit 31: never logged
        assert_eq!(flight_mode(inav, 1 << 35).0, "Acro");
        assert_eq!(flight_mode(betaflight, 1 << 5).0, "Passthrough");
        // The beeper, the arming and an OSD switch left out, the angle kept
        assert_eq!(mode_bits(inav, 1 | 1 << 1 | 1 << 11 | 1 << 15), 1 << 1);
        assert_eq!(mode_bits(betaflight, 1 | 1 << 11), 0);
        assert_eq!(disarm(betaflight, 4).1, "Disarmed: switch");
        assert_eq!(
            failsafe(betaflight, 6),
            Some(("GPS Rescue on signal loss", true))
        );
    }
}
