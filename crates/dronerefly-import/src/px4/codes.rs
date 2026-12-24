//! What the numbers of the logs mean: the flight modes, the kinds of vehicle, the actions the
//! autopilot is set to take and how serious its messages are.

use dronerefly_model::{Severity, StateCategory};

/// How a vehicle moves: what its settings and its outputs mean depends on it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vehicle {
    Multicopter,
    Plane,
    /// Takes off as a multicopter, flies as a plane
    Vtol,
    /// On the ground or the water: it never takes off
    Surface,
    Other,
}

/// The kind and the name of a vehicle, from its MAVLink type
pub(crate) fn vehicle(system_type: i64) -> Option<(Vehicle, &'static str)> {
    Some(match system_type {
        1 => (Vehicle::Plane, "Plane"),
        2 => (Vehicle::Multicopter, "Quadcopter"),
        3 | 4 => (Vehicle::Other, "Helicopter"),
        7 => (Vehicle::Other, "Airship"),
        10 => (Vehicle::Surface, "Rover"),
        11 => (Vehicle::Surface, "Boat"),
        12 => (Vehicle::Other, "Submarine"),
        13 => (Vehicle::Multicopter, "Hexacopter"),
        14 => (Vehicle::Multicopter, "Octocopter"),
        15 => (Vehicle::Multicopter, "Tricopter"),
        19..=25 => (Vehicle::Vtol, "VTOL"),
        _ => return None,
    })
}

/// The name of a flight mode, as the ground stations show it, and its category. Some numbers
/// changed of mode with the version 1.14.
pub(crate) fn flight_mode(number: i64, before_1_14: bool) -> (&'static str, StateCategory) {
    use StateCategory::*;
    match number {
        0 => ("Manual", Manual),
        1 => ("Altitude", Attitude),
        2 => ("Position", Positioning),
        3 => ("Mission", Automatic),
        4 => ("Hold", Automatic),
        5 => ("Return", ReturnHome),
        6 if before_1_14 => ("RC recovery", Automatic),
        6 => ("Position slow", Positioning),
        7 if before_1_14 => ("Return to ground station", ReturnHome),
        7 => ("Guided course", Automatic),
        8 if before_1_14 => ("Land on engine failure", Landing),
        8 => ("Altitude cruise", Attitude),
        9 if before_1_14 => ("Land on GPS failure", Landing),
        9 => ("Manual parking", Manual),
        10 => ("Acro", Manual),
        12 => ("Descend", Landing),
        13 => ("Termination", Other),
        14 => ("Offboard", Automatic),
        15 => ("Stabilized", Attitude),
        16 if before_1_14 => ("Rattitude", Manual),
        17 => ("Takeoff", Takeoff),
        18 => ("Land", Landing),
        19 => ("Follow me", Automatic),
        20 => ("Precision land", Landing),
        21 => ("Orbit", Automatic),
        22 => ("VTOL takeoff", Takeoff),
        23..=30 => ("External", Automatic),
        _ => ("Unknown", Other),
    }
}

/// What the aircraft does when the remote is lost, as set
pub(crate) fn signal_lost_action(number: i64) -> &'static str {
    match number {
        0 => "Off",
        1 => "Hold",
        2 => "Return home",
        3 => "Land",
        5 => "Terminate",
        6 => "Disarm",
        _ => "Unknown",
    }
}

/// How serious a message is, from its level: none for those that are there for debugging
pub(crate) fn severity(level: u8) -> Option<Severity> {
    Some(match level {
        0..=2 => Severity::Critical,
        3 => Severity::Warning,
        4 => Severity::Caution,
        5 | 6 => Severity::Info,
        _ => return None,
    })
}
