//! What the numbers of Betaflight and INAV mean: the bits of their modes, the phases of their
//! failsafe, the reasons of a disarming.

use dronerefly_model::{Severity, StateCategory};

/// The flight controller's firmware, from the header's revision
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Firmware {
    /// Major, minor and patch version: 4.5.1, or 2025.12.1 since they are named after their year
    Betaflight(u32, u32, u32),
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
        let patch = version.next().flatten().unwrap_or(0);
        match (name, major) {
            ("Betaflight", Some(major)) => Firmware::Betaflight(major, minor.unwrap_or(0), patch),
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
            Firmware::Betaflight(major, ..) if major >= 4 => 0.1,
            _ => 1.0,
        }
    }
}

/// The boxes of a firmware's modes, by their bit, as numbered in its `src/main/fc/rc_modes.h`. A
/// log's slow frames and events carry the first 32 bits of the boxes switched on
/// (`rcModeActivationMask`): a box past bit 31 is never logged, as INAV's course hold, cruise and
/// turtle or Betaflight's launch control. Betaflight numbers them anew from one version to
/// another, at the versions Blackbox Explorer tells apart; INAV, from 3.0, alike up to bit 31
#[rustfmt::skip]
fn boxes(firmware: Firmware) -> &'static [&'static str] {
    match firmware {
        Firmware::Betaflight(major, minor, patch) => {
            let version = (major, minor, patch);
            match () {
                // Without the anti-gravity
                _ if version < (3, 1, 7) => &[
                    "ARM", "ANGLE", "HORIZON", "BARO", "MAG", "HEADFREE", "HEADADJ", "CAMSTAB",
                    "CAMTRIG", "GPSHOME", "GPSHOLD", "PASSTHRU", "BEEPER", "LEDMAX", "LEDLOW",
                    "LLIGHTS", "CALIB", "GOV", "OSD", "TELEMETRY", "GTUNE", "SONAR", "SERVO1",
                    "SERVO2", "SERVO3", "BLACKBOX", "FAILSAFE", "AIRMODE", "3DDISABLE",
                    "FPVANGLEMIX", "BLACKBOXERASE", "CAMERA1",
                ],
                _ if version < (3, 3, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "BARO", "ANTIGRAVITY", "MAG", "HEADFREE", "HEADADJ",
                    "CAMSTAB", "CAMTRIG", "GPSHOME", "GPSHOLD", "PASSTHRU", "BEEPER", "LEDMAX",
                    "LEDLOW", "LLIGHTS", "CALIB", "GOV", "OSD", "TELEMETRY", "GTUNE", "SONAR",
                    "SERVO1", "SERVO2", "SERVO3", "BLACKBOX", "FAILSAFE", "AIRMODE", "3DDISABLE",
                    "FPVANGLEMIX", "BLACKBOXERASE",
                ],
                // Before the GPS rescue
                _ if version < (3, 4, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "BARO", "GPSHOME", "GPSHOLD", "HEADFREE",
                    "PASSTHRU", "RANGEFINDER", "FAILSAFE", "ANTIGRAVITY", "HEADADJ", "CAMSTAB",
                    "CAMTRIG", "BEEPER", "LEDMAX", "LEDLOW", "LLIGHTS", "CALIB", "GOV", "OSD",
                    "TELEMETRY", "GTUNE", "SERVO1", "SERVO2", "SERVO3", "BLACKBOX", "AIRMODE",
                    "3D", "FPVANGLEMIX", "BLACKBOXERASE",
                ],
                _ if version < (3, 5, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "BARO", "GPSHOME", "GPSHOLD", "HEADFREE",
                    "PASSTHRU", "RANGEFINDER", "FAILSAFE", "GPSRESCUE", "ANTIGRAVITY", "HEADADJ",
                    "CAMSTAB", "CAMTRIG", "BEEPER", "LEDMAX", "LEDLOW", "LLIGHTS", "CALIB", "GOV",
                    "OSD", "TELEMETRY", "GTUNE", "SERVO1", "SERVO2", "SERVO3", "BLACKBOX",
                    "AIRMODE", "3D", "FPVANGLEMIX",
                ],
                _ if version < (4, 0, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "BARO", "GPSHOME", "GPSHOLD", "HEADFREE",
                    "PASSTHRU", "FAILSAFE", "GPSRESCUE", "ANTIGRAVITY", "HEADADJ", "CAMSTAB",
                    "BEEPER", "LEDLOW", "CALIB", "OSD", "TELEMETRY", "SERVO1", "SERVO2", "SERVO3",
                    "BLACKBOX", "AIRMODE", "3D", "FPVANGLEMIX", "BLACKBOXERASE", "CAMERA1",
                    "CAMERA2", "CAMERA3", "FLIPOVERAFTERCRASH", "PREARM",
                ],
                _ if version < (2025, 12, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "HEADFREE", "PASSTHRU", "FAILSAFE",
                    "GPSRESCUE", "ANTIGRAVITY", "HEADADJ", "CAMSTAB", "BEEPER", "LEDLOW", "CALIB",
                    "OSD", "TELEMETRY", "SERVO1", "SERVO2", "SERVO3", "BLACKBOX", "AIRMODE", "3D",
                    "FPVANGLEMIX", "BLACKBOXERASE", "CAMERA1", "CAMERA2", "CAMERA3",
                    "FLIPOVERAFTERCRASH", "PREARM", "BEEPGPSCOUNT", "VTXPITMODE", "PARALYZE",
                ],
                // With the altitude and position hold
                _ if version < (2026, 6, 0) => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "ALTHOLD", "HEADFREE", "CHIRP", "PASSTHRU",
                    "FAILSAFE", "POSHOLD", "GPSRESCUE", "ANTIGRAVITY", "HEADADJ", "CAMSTAB",
                    "BEEPER", "LEDLOW", "CALIB", "OSD", "TELEMETRY", "SERVO1", "SERVO2", "SERVO3",
                    "BLACKBOX", "AIRMODE", "3D", "FPVANGLEMIX", "BLACKBOXERASE", "CAMERA1",
                    "CAMERA2", "CAMERA3", "CRASHFLIP", "PREARM",
                ],
                // With the autopilot
                _ => &[
                    "ARM", "ANGLE", "HORIZON", "MAG", "ALTHOLD", "HEADFREE", "CHIRP", "PASSTHRU",
                    "FAILSAFE", "POSHOLD", "GPSRESCUE", "AUTOPILOT", "ANTIGRAVITY", "HEADADJ",
                    "CAMSTAB", "BEEPER", "LEDLOW", "CALIB", "OSD", "TELEMETRY", "SERVO1", "SERVO2",
                    "SERVO3", "BLACKBOX", "AIRMODE", "3D", "FPVANGLEMIX", "BLACKBOXERASE",
                    "CAMERA1", "CAMERA2", "CAMERA3", "CRASHFLIP",
                ],
            }
        }
        Firmware::Inav(_) => &[
            "ARM", "ANGLE", "HORIZON", "NAVALTHOLD", "HEADINGHOLD", "HEADFREE", "HEADADJ",
            "CAMSTAB", "NAVRTH", "NAVPOSHOLD", "MANUAL", "BEEPERON", "LEDLOW", "LIGHTS",
            "NAVLAUNCH", "OSD", "TELEMETRY", "BLACKBOX", "FAILSAFE", "NAVWP", "AIRMODE",
            "HOMERESET", "GCSNAV", "KILLSWITCH", "SURFACE", "FLAPERON", "TURNASSIST", "AUTOTRIM",
            "AUTOTUNE", "CAMERA1", "CAMERA2", "CAMERA3",
        ],
        // Angle and horizon, numbered alike by all
        Firmware::Other => &["ARM", "ANGLE", "HORIZON"],
    }
}

/// The boxes that are flight modes, first the one that wins over the others, with their name
/// and kind; the others are switches (the beeper, the lights, the OSD, the cameras, the arming…)
const MODES: [(&str, &str, StateCategory); 21] = [
    ("FAILSAFE", "Failsafe", StateCategory::Landing),
    ("GPSRESCUE", "GPS Rescue", StateCategory::ReturnHome),
    ("NAVRTH", "Return home", StateCategory::ReturnHome),
    ("GPSHOME", "Return home", StateCategory::ReturnHome),
    ("AUTOPILOT", "Autopilot", StateCategory::Automatic),
    ("NAVWP", "Waypoints", StateCategory::Automatic),
    ("NAVLAUNCH", "Launch", StateCategory::Automatic),
    ("FLIPOVERAFTERCRASH", "Turtle", StateCategory::Other),
    ("CRASHFLIP", "Turtle", StateCategory::Other),
    ("NAVPOSHOLD", "Position hold", StateCategory::Positioning),
    ("POSHOLD", "Position hold", StateCategory::Positioning),
    ("GPSHOLD", "Position hold", StateCategory::Positioning),
    ("NAVALTHOLD", "Altitude hold", StateCategory::Attitude),
    ("ALTHOLD", "Altitude hold", StateCategory::Attitude),
    ("BARO", "Altitude hold", StateCategory::Attitude),
    ("MANUAL", "Manual", StateCategory::Manual),
    ("PASSTHRU", "Passthrough", StateCategory::Manual),
    ("AUTOTUNE", "Autotune", StateCategory::Other),
    ("GTUNE", "G-Tune", StateCategory::Other),
    ("ANGLE", "Angle", StateCategory::Attitude),
    ("HORIZON", "Horizon", StateCategory::Attitude),
];

/// The flight modes a firmware numbers, by their bit, first the one that wins
fn modes(firmware: Firmware) -> impl Iterator<Item = (u32, &'static str, StateCategory)> {
    let boxes = boxes(firmware);
    MODES.iter().filter_map(move |(name, label, category)| {
        let bit = boxes.iter().position(|b| b == name)?;
        Some((bit as u32, *label, *category))
    })
}

/// The bits of the boxes on that are flight modes: without the switches that aren't (the beeper,
/// the lights, the OSD, the cameras, the arming…), which change no flight mode
pub(crate) fn mode_bits(firmware: Firmware, flags: u64) -> u64 {
    let mask = modes(firmware).fold(0, |mask, (bit, _, _)| mask | 1 << bit);
    flags & mask
}

/// The flight mode of the boxes on: the first known of the firmware, else acro
pub(crate) fn flight_mode(firmware: Firmware, flags: u64) -> (&'static str, StateCategory) {
    modes(firmware)
        .find(|(bit, _, _)| flags >> bit & 1 == 1)
        .map_or(("Acro", StateCategory::Manual), |(_, label, category)| {
            (label, category)
        })
}

/// The name of a setting changed in flight, by its number in the firmware's
/// `src/main/fc/rc_adjustments.h`: Betaflight's alike from 4.2 to 2025.12, which adds the LED
/// dimmer; INAV's alike from 3.0 to 8, which add the last four
#[rustfmt::skip]
pub(crate) fn adjustment(firmware: Firmware, function: u8) -> Option<&'static str> {
    let names: &[&str] = match firmware {
        Firmware::Betaflight(..) => &[
            "None", "RC rate", "RC expo", "Throttle expo", "Pitch & roll rate", "Yaw rate",
            "Pitch & roll P", "Pitch & roll I", "Pitch & roll D", "Yaw P", "Yaw I", "Yaw D",
            "Rate profile", "Pitch rate", "Roll rate", "Pitch P", "Pitch I", "Pitch D", "Roll P",
            "Roll I", "Roll D", "Yaw RC rate", "Pitch & roll feedforward",
            "Feedforward transition", "Horizon strength", "Roll RC rate", "Pitch RC rate",
            "Roll RC expo", "Pitch RC expo", "PID audio", "Pitch feedforward", "Roll feedforward",
            "Yaw feedforward", "OSD profile", "LED profile", "LED dimmer",
        ],
        Firmware::Inav(_) => &[
            "None", "RC rate", "RC expo", "Throttle expo", "Pitch & roll rate", "Yaw rate",
            "Pitch & roll P", "Pitch & roll I", "Pitch & roll D", "Pitch & roll feedforward",
            "Pitch P", "Pitch I", "Pitch D", "Pitch feedforward", "Roll P", "Roll I", "Roll D",
            "Roll feedforward", "Yaw P", "Yaw I", "Yaw D", "Yaw feedforward", "Rate profile",
            "Pitch rate", "Roll rate", "Yaw RC expo", "Manual RC expo", "Manual yaw RC expo",
            "Manual pitch & roll rate", "Manual roll rate", "Manual pitch rate",
            "Manual yaw rate", "Cruise throttle", "Pitch to throttle", "Roll board alignment",
            "Pitch board alignment", "Level P", "Level I", "Level D", "Position XY P",
            "Position XY I", "Position XY D", "Position Z P", "Position Z I", "Position Z D",
            "Heading P", "Velocity XY P", "Velocity XY I", "Velocity XY D", "Velocity Z P",
            "Velocity Z I", "Velocity Z D", "Min throttle down pitch", "VTX power level", "TPA",
            "TPA breakpoint", "Control smoothness", "TPA time constant", "Level trim",
            "Mission index", "Altitude control response",
        ],
        Firmware::Other => &[],
    };
    names.get(usize::from(function)).copied().filter(|_| function > 0)
}

/// Where the header of a log has the value a setting changed in flight starts from: the name of
/// its line, and the place of the value in it
pub(crate) fn adjustment_start(firmware: Firmware, function: u8) -> Option<(&'static str, usize)> {
    let axis = |base: u8| usize::from(function - base);
    Some(match (firmware, function) {
        (Firmware::Betaflight(..), 3) => ("thr_expo", 0),
        (Firmware::Betaflight(..), 5) => ("rates", 2),
        (Firmware::Betaflight(..), 9..=11) => ("yawPID", axis(9)),
        (Firmware::Betaflight(..), 13) => ("rates", 1),
        (Firmware::Betaflight(..), 14) => ("rates", 0),
        (Firmware::Betaflight(..), 15..=17) => ("pitchPID", axis(15)),
        (Firmware::Betaflight(..), 18..=20) => ("rollPID", axis(18)),
        (Firmware::Betaflight(..), 21) => ("rc_rates", 2),
        (Firmware::Betaflight(..), 23) => ("feedforward_transition", 0),
        (Firmware::Betaflight(..), 25) => ("rc_rates", 0),
        (Firmware::Betaflight(..), 26) => ("rc_rates", 1),
        (Firmware::Betaflight(..), 27) => ("rc_expo", 0),
        (Firmware::Betaflight(..), 28) => ("rc_expo", 1),
        (Firmware::Betaflight(..), 30) => ("feedforward_weight", 1),
        (Firmware::Betaflight(..), 31) => ("feedforward_weight", 0),
        (Firmware::Betaflight(..), 32) => ("feedforward_weight", 2),
        (Firmware::Inav(_), 2) => ("rc_expo", 0),
        (Firmware::Inav(_), 3) => ("thr_expo", 0),
        (Firmware::Inav(_), 5) => ("rates", 2),
        (Firmware::Inav(_), 10..=12) => ("pitchPID", axis(10)),
        (Firmware::Inav(_), 14..=16) => ("rollPID", axis(14)),
        (Firmware::Inav(_), 18..=20) => ("yawPID", axis(18)),
        (Firmware::Inav(_), 23) => ("rates", 1),
        (Firmware::Inav(_), 24) => ("rates", 0),
        (Firmware::Inav(_), 25) => ("rc_yaw_expo", 0),
        (Firmware::Inav(_), 36..=38) => ("levelPID", axis(36)),
        (Firmware::Inav(_), 54) => ("tpa_rate", 0),
        (Firmware::Inav(_), 55) => ("tpa_breakpoint", 0),
        _ => return None,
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
        assert_eq!(betaflight, Firmware::Betaflight(4, 2, 9));
        assert_eq!(
            Firmware::of_revision("INAV 3.0.1 (753c4479) MATEKF405SE"),
            Firmware::Inav(3)
        );
        assert_eq!(
            Firmware::of_revision("Betaflight 2025.12.1 (abc) STM32H743"),
            Firmware::Betaflight(2025, 12, 1)
        );
        // Armed alone: acro
        assert_eq!(flight_mode(betaflight, 1).0, "Acro");
        assert_eq!(flight_mode(betaflight, 1 | 1 << 1).0, "Angle");
        assert_eq!(flight_mode(betaflight, 1 | 1 << 1 | 1 << 7).0, "GPS Rescue");
        // Betaflight 2025.12 numbers them anew: 7 is no longer the rescue
        let year = Firmware::Betaflight(2025, 12, 1);
        assert_eq!(flight_mode(year, 1 << 7).0, "Passthrough");
        assert_eq!(flight_mode(year, 1 | 1 << 1 | 1 << 10).0, "GPS Rescue");
        assert_eq!(flight_mode(year, 1 | 1 << 9).0, "Position hold");
        // Its beeper, 14, changes no mode
        assert_eq!(mode_bits(year, 1 | 1 << 14), 0);
        // 2026.6 inserts the autopilot at 11, and moves the turtle to 31
        let autopilot = Firmware::Betaflight(2026, 6, 0);
        assert_eq!(flight_mode(autopilot, 1 | 1 << 11).0, "Autopilot");
        assert_eq!(flight_mode(autopilot, 1 << 31).0, "Turtle");
        assert_eq!(flight_mode(year, 1 << 31).0, "Acro");
        // Betaflight 3: the failsafe at 26 until 3.1.6, 27 until 3.3, 10, then 9 from 3.5
        let failsafe_bit = |version: (u32, u32, u32)| {
            let firmware = Firmware::Betaflight(version.0, version.1, version.2);
            (0..32).find(|bit| flight_mode(firmware, 1 << bit).0 == "Failsafe")
        };
        assert_eq!(failsafe_bit((3, 1, 6)), Some(26));
        assert_eq!(failsafe_bit((3, 2, 0)), Some(27));
        assert_eq!(failsafe_bit((3, 4, 1)), Some(10));
        assert_eq!(failsafe_bit((3, 5, 7)), Some(9));
        assert_eq!(failsafe_bit((4, 5, 1)), Some(6));
        // Every numbering has its 32 bits
        for version in [
            (3, 1, 0),
            (3, 2, 0),
            (3, 3, 0),
            (3, 4, 0),
            (3, 5, 0),
            (4, 0, 0),
            (2025, 12, 0),
            (2026, 6, 0),
        ] {
            let firmware = Firmware::Betaflight(version.0, version.1, version.2);
            assert_eq!(boxes(firmware).len(), 32, "{version:?}");
        }
        assert_eq!(boxes(Firmware::Inav(3)).len(), 32);
        // The settings changed in flight, numbered by each
        assert_eq!(adjustment(betaflight, 18), Some("Roll P"));
        assert_eq!(adjustment(betaflight, 35), Some("LED dimmer"));
        assert_eq!(adjustment(Firmware::Inav(3), 18), Some("Yaw P"));
        assert_eq!(
            adjustment(Firmware::Inav(8), 60),
            Some("Altitude control response")
        );
        assert_eq!(adjustment(betaflight, 0), None);
        assert_eq!(adjustment(betaflight, 36), None);
        // Where each starts from in the header
        assert_eq!(adjustment_start(betaflight, 19), Some(("rollPID", 1)));
        assert_eq!(adjustment_start(Firmware::Inav(3), 19), Some(("yawPID", 1)));
        assert_eq!(adjustment_start(betaflight, 12), None);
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
