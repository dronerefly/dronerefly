//! What the numbers of the logs mean.

use dronerefly_model::{Flag, Severity, StateCategory, StateValue};

/// The name of an aircraft: some have several numbers, one per remote controller
pub(crate) fn model(drone_type: u8) -> Option<&'static str> {
    Some(match drone_type {
        1 => "EVO",
        2 | 3 | 5 | 6 => "EVO II",
        7..=9 => "EVO II V3",
        _ => return None,
    })
}

pub(crate) fn flight_mode(code: u8) -> StateValue {
    use StateCategory::{Attitude, Automatic, Landing, Other, Positioning, ReturnHome, Takeoff};
    let (label, category) = match code {
        0 => ("Disarmed", Other),
        1 => ("Motors started", Other),
        2 => ("Landing", Landing),
        3 => ("Takeoff", Takeoff),
        4 => ("Atti", Attitude),
        5 => ("GPS", Positioning),
        6 => ("Course lock", Automatic),
        7 => ("Go home", ReturnHome),
        8 => ("Go home: low battery", ReturnHome),
        9 => ("Go home: out of range", ReturnHome),
        10 => ("Go home: signal lost", ReturnHome),
        11 => ("Go home: hovering", ReturnHome),
        12 => ("Waypoints", Automatic),
        13 => ("Waypoints: paused", Automatic),
        14 => ("Go home: mission", ReturnHome),
        15 => ("Follow", Automatic),
        16 => ("Orbit", Automatic),
        17 => ("Follow: paused", Automatic),
        18 => ("Orbit: paused", Automatic),
        19 => ("360 shot", Automatic),
        20 => ("Epic", Automatic),
        21 => ("Rise", Automatic),
        22 => ("Fade away", Automatic),
        23 => ("Into the sky", Automatic),
        24 => ("Boomerang", Automatic),
        25 => ("Screw", Automatic),
        26 => ("Parabola", Automatic),
        27 => ("Asteroid", Automatic),
        28 => ("Circle", Automatic),
        29 => ("Dolly zoom", Automatic),
        30 => ("Tripod", Positioning),
        31 => ("Photographer", Automatic),
        32 => ("Rectangle mission", Automatic),
        33 => ("Rectangle mission: paused", Automatic),
        34 => ("Polygon mission", Automatic),
        35 => ("Polygon mission: paused", Automatic),
        36 => ("Motion delay", Automatic),
        37 => ("Motion delay: paused", Automatic),
        38 => ("Oblique mission", Automatic),
        39 => ("Oblique mission: paused", Automatic),
        40 => ("Panorama mission", Automatic),
        41 => ("Locked", Other),
        42 => ("Quick shot: preparing", Automatic),
        43 => ("Quick shot", Automatic),
        44 => ("Quick shot: returning", Automatic),
        49 => ("Orbit delay: preparing", Automatic),
        50 => ("Orbit delay", Automatic),
        200 => ("Track", Automatic),
        201 => ("Track: parallel", Automatic),
        202 => ("Track: locked", Automatic),
        203 | 204 => ("Point and fly", Automatic),
        _ => ("Unknown", Other),
    };
    StateValue::new(label, category).with_code(i64::from(code))
}

/// Whether the aircraft has its position, in its warnings
pub(crate) const GNSS: u32 = 1 << 4;

/// A condition, and whether the warnings tell it
type Condition = (Flag, fn(u32) -> bool);

/// The conditions its warnings tell
pub(crate) const FLAGS: [Condition; 5] = [
    (Flag::LowBattery, |warnings| warnings & 3 == 1),
    (Flag::CriticalBattery, |warnings| warnings & 3 == 2),
    (Flag::NearHeightLimit, |warnings| warnings >> 2 & 1 == 1),
    (Flag::AtDistanceLimit, |warnings| warnings >> 3 & 1 == 1),
    // 1 is a disturbance the compass copes with
    (Flag::CompassError, |warnings| {
        matches!(warnings >> 12 & 15, 2 | 3 | 15)
    }),
];

type Message = Option<(Severity, &'static str)>;

pub(crate) fn signal(warnings: u32) -> Message {
    (warnings >> 7 & 1 == 1).then_some((Severity::Warning, "Remote controller signal lost"))
}

pub(crate) fn area(warnings: u32) -> Message {
    use Severity::{Caution, Warning};
    Some(match warnings >> 8 & 15 {
        1 => (Caution, "Near an airport"),
        2 => (Caution, "In a zone of restricted height"),
        3 => (Warning, "At the highest height of the restricted zone"),
        4 | 5 => (Warning, "In a no-fly zone"),
        6 | 7 => (Caution, "In a warning zone"),
        8 => (Caution, "Near a warning zone"),
        9 | 10 => (Caution, "Near a no-fly zone"),
        _ => return None,
    })
}

pub(crate) fn heat(warnings: u32) -> Message {
    (warnings >> 22 & 1 == 1).then_some((Severity::Warning, "Flight controller too hot"))
}

pub(crate) fn battery_heat(warnings: u32) -> Message {
    (warnings >> 23 & 1 == 1).then_some((Severity::Warning, "Battery too hot"))
}

/// Why the motors don't start, or stopped
pub(crate) fn motors(more_warnings: u32) -> Message {
    use Severity::{Caution, Critical};
    Some(match more_warnings >> 8 & 255 {
        1 => (Caution, "Can't take off: no inertial sensors"),
        2 => (Caution, "Can't take off: battery critically low"),
        3 => (Caution, "Can't take off: no barometer"),
        4 => (Caution, "Can't take off: no-fly zone"),
        5 => (Caution, "Can't take off: course lock error"),
        6 => (Caution, "Can't take off: beginner mode needs the GPS"),
        7 => (Critical, "Motors stopped: the aircraft tilts too much"),
        8 => (Critical, "Motors stopped: no inertial sensors"),
        9 => (Caution, "Can't take off: inertial sensors warming up"),
        10 => (Caution, "Can't take off: compass being calibrated"),
        11 => (Caution, "Can't take off: several sensors in error"),
        12 => (Caution, "Can't take off: gimbal not ready"),
        13 => (Caution, "Can't take off: update in progress"),
        14 => (Caution, "Can't take off: inertial sensors to calibrate"),
        15 => (Caution, "Can't take off: attitude not known yet"),
        16 => (Caution, "Can't take off: RTK not ready"),
        17 => (Caution, "Can't take off: firmware not activated"),
        18 => (Caution, "Can't take off: invalid battery"),
        19 => (Caution, "Can't take off: invalid remote ID"),
        20 => (Caution, "Can't take off: battery too cold"),
        21 => (Caution, "Can't take off: battery too cold and too low"),
        22 => (Caution, "Can't take off: battery too low"),
        _ => return None,
    })
}

pub(crate) fn gimbal(state: u32) -> Message {
    use Severity::{Caution, Warning};
    Some(match state {
        1 => (Warning, "Gimbal motor too hot"),
        2 => (Warning, "Gimbal failure"),
        4 => (Caution, "Gimbal asleep"),
        6 => (Caution, "Gimbal at its limit"),
        7 => (Caution, "Gimbal asleep: the aircraft tilts too much"),
        _ => return None,
    })
}

pub(crate) fn battery(state: u8) -> Message {
    Some(match state {
        4 => (Severity::Warning, "Battery too cold"),
        8 => (Severity::Warning, "Battery too hot"),
        _ => return None,
    })
}
