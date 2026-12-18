//! What the numbers of the logs mean: the flight modes of each kind of vehicle, the events, the
//! errors and the reasons of a change of mode, as ArduPilot's documentation lists them.

use dronerefly_model::{Severity, StateCategory};

/// The kind of vehicle the firmware drives: the numbers of its flight modes are its own
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vehicle {
    Copter,
    Plane,
    Rover,
    Sub,
}

impl Vehicle {
    /// The vehicle of a firmware, from the message that names it: "ArduCopter V4.6.3 (3fc7011a)"
    pub(crate) fn of_firmware(message: &str) -> Option<Self> {
        let name = message.split_whitespace().next()?;
        Some(match name {
            "ArduCopter" | "APM:Copter" => Vehicle::Copter,
            "ArduPlane" | "APM:Plane" => Vehicle::Plane,
            "ArduRover" | "APMrover2" | "APM:Rover" => Vehicle::Rover,
            "ArduSub" | "APM:Sub" => Vehicle::Sub,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Vehicle::Copter => "Copter",
            Vehicle::Plane => "Plane",
            Vehicle::Rover => "Rover",
            Vehicle::Sub => "Sub",
        }
    }
}

/// The name of a flight mode and its category
pub(crate) fn flight_mode(vehicle: Vehicle, number: i64) -> Option<(&'static str, StateCategory)> {
    use StateCategory::*;
    Some(match vehicle {
        Vehicle::Copter => match number {
            0 => ("Stabilize", Attitude),
            1 => ("Acro", Manual),
            2 => ("AltHold", Attitude),
            3 => ("Auto", Automatic),
            4 => ("Guided", Automatic),
            5 => ("Loiter", Positioning),
            6 => ("RTL", ReturnHome),
            7 => ("Circle", Automatic),
            9 => ("Land", Landing),
            11 => ("Drift", Attitude),
            13 => ("Sport", Sport),
            14 => ("Flip", Manual),
            15 => ("AutoTune", Automatic),
            16 => ("PosHold", Positioning),
            17 => ("Brake", Positioning),
            18 => ("Throw", Takeoff),
            19 => ("Avoid ADSB", Automatic),
            20 => ("Guided NoGPS", Automatic),
            21 => ("Smart RTL", ReturnHome),
            22 => ("FlowHold", Positioning),
            23 => ("Follow", Automatic),
            24 => ("ZigZag", Automatic),
            25 => ("SystemID", Automatic),
            26 => ("Autorotate", Landing),
            27 => ("Auto RTL", ReturnHome),
            28 => ("Turtle", Manual),
            _ => return None,
        },
        Vehicle::Plane => match number {
            0 => ("Manual", Manual),
            1 => ("Circle", Automatic),
            2 => ("Stabilize", Attitude),
            3 => ("Training", Manual),
            4 => ("Acro", Manual),
            5 => ("FBWA", Attitude),
            6 => ("FBWB", Attitude),
            7 => ("Cruise", Attitude),
            8 => ("AutoTune", Attitude),
            10 => ("Auto", Automatic),
            11 => ("RTL", ReturnHome),
            12 => ("Loiter", Automatic),
            13 => ("Takeoff", Takeoff),
            14 => ("Avoid ADSB", Automatic),
            15 => ("Guided", Automatic),
            17 => ("QStabilize", Attitude),
            18 => ("QHover", Attitude),
            19 => ("QLoiter", Positioning),
            20 => ("QLand", Landing),
            21 => ("QRTL", ReturnHome),
            22 => ("QAutoTune", Automatic),
            23 => ("QAcro", Manual),
            24 => ("Thermal", Automatic),
            25 => ("Loiter to QLand", Landing),
            26 => ("Autoland", Landing),
            _ => return None,
        },
        Vehicle::Rover => match number {
            0 => ("Manual", Manual),
            1 => ("Acro", Manual),
            3 => ("Steering", Manual),
            4 => ("Hold", Positioning),
            5 => ("Loiter", Positioning),
            6 => ("Follow", Automatic),
            7 => ("Simple", Manual),
            8 => ("Dock", Automatic),
            9 => ("Circle", Automatic),
            10 => ("Auto", Automatic),
            11 => ("RTL", ReturnHome),
            12 => ("Smart RTL", ReturnHome),
            15 => ("Guided", Automatic),
            _ => return None,
        },
        Vehicle::Sub => match number {
            0 => ("Stabilize", Attitude),
            1 => ("Acro", Manual),
            2 => ("AltHold", Attitude),
            3 => ("Auto", Automatic),
            4 => ("Guided", Automatic),
            7 => ("Circle", Automatic),
            9 => ("Surface", ReturnHome),
            16 => ("PosHold", Positioning),
            19 => ("Manual", Manual),
            20 => ("Motor Detect", Other),
            21 => ("SurfTrak", Attitude),
            _ => return None,
        },
    })
}

/// Why the autopilot changed the mode by itself, for the reasons that aren't the pilot's
pub(crate) fn mode_reason(reason: i64) -> Option<&'static str> {
    Some(match reason {
        3 => "radio failsafe",
        4 => "battery failsafe",
        5 => "ground station failsafe",
        6 => "EKF failsafe",
        7 => "GPS glitch",
        10 => "fence breached",
        11 => "terrain failsafe",
        19 => "crash failsafe",
        25 => "failsafe",
        _ => return None,
    })
}

/// The message of an event the log records by its number, none for those the channels tell:
/// armed and disarmed, landed and not
pub(crate) fn event(id: i64) -> Option<(Severity, &'static str)> {
    use Severity::*;
    Some(match id {
        19 => (Warning, "GPS lost"),
        21 => (Info, "Flip started"),
        22 => (Info, "Flip ended"),
        25 => (Info, "Home set"),
        30 => (Info, "AutoTune started"),
        31 => (Info, "AutoTune off"),
        32 => (Info, "AutoTune restarted"),
        33 => (Info, "AutoTune succeeded"),
        34 => (Warning, "AutoTune failed"),
        35 => (Caution, "AutoTune reached a limit"),
        36 => (Info, "AutoTune: pilot testing"),
        37 => (Info, "AutoTune gains saved"),
        38 => (Info, "Trim saved"),
        41 => (Info, "Fence enabled"),
        42 => (Info, "Fence disabled"),
        46 => (Info, "Gripper grabbed"),
        47 => (Info, "Gripper released"),
        49 => (Info, "Parachute disabled"),
        50 => (Info, "Parachute enabled"),
        51 => (Critical, "Parachute released"),
        52 => (Info, "Landing gear deployed"),
        53 => (Info, "Landing gear retracted"),
        54 => (Critical, "Motors stopped in an emergency"),
        55 => (Info, "Motors emergency stop cleared"),
        60 => (Caution, "EKF altitude reset"),
        61 => (Info, "Landing cancelled by the pilot"),
        62 => (Caution, "EKF yaw reset"),
        67 => (Caution, "Primary GPS changed"),
        _ => return None,
    })
}

/// What an error of a subsystem tells: its code 0 most often means it is resolved
pub(crate) fn error(subsystem: i64, code: i64) -> (Severity, String) {
    let name = match subsystem {
        1 => "Main",
        2 => "Radio",
        3 => "Compass",
        4 => "Optical flow",
        5 => "Radio failsafe",
        6 => "Battery failsafe",
        7 => "GPS failsafe",
        8 => "Ground station failsafe",
        9 => "Fence failsafe",
        10 => "Flight mode",
        11 => "GPS",
        12 => "Crash check",
        13 => "Flip",
        14 => "AutoTune",
        15 => "Parachute",
        16 => "EKF check",
        17 => "EKF failsafe",
        18 => "Barometer",
        19 => "CPU load",
        20 => "ADS-B failsafe",
        21 => "Terrain data",
        22 => "Navigation",
        23 => "Terrain failsafe",
        24 => "EKF primary",
        25 => "Thrust loss check",
        26 => "Sensor failsafe",
        27 => "Leak failsafe",
        28 => "Pilot input failsafe",
        29 => "Vibration failsafe",
        30 => "Internal error",
        31 => "Dead reckoning failsafe",
        _ => {
            return (
                Severity::Caution,
                format!("Error {code} of subsystem {subsystem}"),
            )
        }
    };
    use Severity::*;
    let (severity, what) = match (subsystem, code) {
        (10, mode) => (Caution, format!("could not enter mode {mode}")),
        (12, 1) => (Critical, "crash".to_owned()),
        (12, 2) => (Critical, "loss of control".to_owned()),
        (12, 3) => (Warning, "parachute released".to_owned()),
        (11, 2) => (Warning, "glitch".to_owned()),
        (16, 2) => (Warning, "bad variance".to_owned()),
        (24, _) => (Caution, format!("lane {code}")),
        (_, 0) => (Info, "resolved".to_owned()),
        (5..=9 | 17 | 20 | 23 | 25..=29 | 31, _) => (Warning, "triggered".to_owned()),
        (_, code) => (Warning, format!("error {code}")),
    };
    (severity, format!("{name}: {what}"))
}
