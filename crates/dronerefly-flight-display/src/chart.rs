//! The charts of a flight: the lines of each, in their colors, the scale it holds, its zones and
//! its limits, and what a host or a user changes of them.

use std::collections::BTreeSet;

use dronerefly_flight_map::ground;
use dronerefly_model::{
    alerts, Angle, BatteryChannel, BatteryId, BodyAxis, Channel, Direction, EkfTest, Flight, Link,
    MotorChannel, Quantity, RtkChannel, Stick, Term,
};
use dronerefly_session::Channels;
use serde::{Deserialize, Serialize};

use crate::format::{minutes, number};
use crate::hue::Hue;
use crate::states;
use crate::units::Units;

/// A chart, and the panel showing it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Chart {
    Height,
    Speed,
    Battery,
    /// The flight time left, and the time the flight back home needs
    FlightTime,
    DistanceToHome,
    Voltage,
    Current,
    Temperature,
    /// The cells of a pack, on aircraft with two: of the whole battery on the others
    Cells(u8),
    /// The voltage between the highest and the lowest cell, of each pack on aircraft with two
    CellImbalance,
    Attitude,
    Gimbal,
    Sticks,
    /// The yaw stick and how fast the heading turns, each turn's delay marked
    YawResponse,
    Signal,
    Gps,
    /// How far off the GPS thinks its position may be
    GpsAccuracy,
    /// How much the GPS receiver finds its signals jammed
    GpsJamming,
    Rtk,
    Obstacles,
    /// How far the aircraft is from where the autopilot asks it to be
    PositionError,
    /// The angle the autopilot asks for on an axis, and the aircraft's
    AttitudeTracking(Angle),
    /// The rate the flight controller asks for on an axis, and the gyro's
    Tracking(Angle),
    /// The terms of an axis's PID controller and their sum, its limit marked
    Pid(Angle),
    /// The gyro of an axis before its filters and after: the noise they take away
    Filtering(Angle),
    /// The D term of each axis, which the gyro's noise goes through to the motors
    DTerm,
    /// The vibrations along the three axes, the clipping above them, over the limits of
    /// ArduPilot: past the second the position suffers
    Vibration,
    /// How much the accelerometer shakes, all axes together, over the limits of PX4
    VibrationLevel,
    /// How far each sensor is from what the estimator expects, 1 where it is rejected
    EkfTests,
    /// The strength of the compass's magnetic field
    Compass,
    /// What each motor is asked for, full marked
    Motors,
    /// How fast each motor turns
    MotorSpeed,
    /// The height the autopilot holds and the aircraft's
    HeightTracking,
    /// The climb the autopilot asks for and the aircraft's
    ClimbTracking,
    /// The throttle the autopilot gives, the one that hovers, the most it allows, and the
    /// pilot's stick
    Throttle,
    /// The states as lanes, on the same time axis
    States,
    /// The lines a host gives, and nothing else
    Lines,
}

/// A line of a chart: its channel, its color, its name beside the others and its pen. A value
/// that is not `drawn` is only shown above the chart: its scale would flatten the lines.
#[derive(Debug, Clone, Copy)]
pub struct Series {
    pub channel: Channel,
    pub hue: Hue,
    pub name: &'static str,
    pub drawn: bool,
    pub pen: Pen,
    /// The throttle stick in percent from its lowest, beside what the motors are asked for: not
    /// from its middle as the sticks' chart shows it
    pub throttle: bool,
}

/// How a line is drawn: a total beside its packs thinner, the ground filled down to the bottom
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pen {
    Solid,
    Thin,
    Area,
    /// What the other lines are read against, as the noise before the filters: thin and faded,
    /// its values over the chart in full
    Faint,
}

const fn series(channel: Channel, hue: Hue, name: &'static str) -> Series {
    Series {
        channel,
        hue,
        name,
        drawn: true,
        pen: Pen::Solid,
        throttle: false,
    }
}

/// A battery channel, of the whole battery, moved to a pack
fn in_pack(channel: Channel, pack: u8) -> Channel {
    match channel {
        Channel::Battery(_, channel) => Channel::Battery(BatteryId::Pack(pack), channel),
        channel => channel,
    }
}

/// The colors of the packs, the same in every chart
pub const PACKS: [(u8, Hue, &str); 2] =
    [(1, Hue::Blue, "Battery 1"), (2, Hue::Orange, "Battery 2")];

/// The battery's line of each of two packs, in the pack's color
fn per_pack(series: &[Series]) -> Vec<Series> {
    series
        .iter()
        .flat_map(|s| {
            PACKS.map(|(pack, hue, name)| Series {
                channel: in_pack(s.channel, pack),
                hue,
                name,
                ..*s
            })
        })
        .collect()
}

const fn battery(channel: BatteryChannel) -> Channel {
    Channel::Battery(BatteryId::Total, channel)
}

const fn cell(cell: u8, hue: Hue, name: &'static str) -> Series {
    series(battery(BatteryChannel::CellVoltage(cell)), hue, name)
}

/// The height, above the ground too, and the ground under the aircraft as a relief under the
/// lines, at the same scale: the takeoff's ground at 0. The ground's lines come a moment after
/// the others, with its elevation tiles.
const HEIGHT: &[Series] = &[
    Series {
        pen: Pen::Thin,
        ..series(Channel::HeightSetpoint, Hue::Amber, "Setpoint")
    },
    series(Channel::HeightAboveTakeoff, Hue::Blue, "Height"),
    series(ground::ABOVE_GROUND, Hue::Green, "AGL"),
    series(Channel::HeightAboveGroundMeasured, Hue::Orange, "VPS"),
    Series {
        pen: Pen::Area,
        ..series(ground::GROUND_HEIGHT, Hue::Gray, "Ground")
    },
];
const SPEED: &[Series] = &[
    Series {
        pen: Pen::Thin,
        ..series(
            Channel::Derived(dronerefly_model::Derived::HorizontalSpeedSetpoint),
            Hue::Amber,
            "H setpoint",
        )
    },
    series(Channel::HorizontalSpeed, Hue::Green, "H"),
    series(Channel::VerticalSpeed, Hue::Pink, "V"),
    series(Channel::Airspeed, Hue::Blue, "Air"),
    series(Channel::WindSpeed, Hue::Teal, "Wind"),
];
/// The charge, then what the aircraft needs to return home and to land, thinner: the charge
/// left to fly is the way down to the first
const BATTERY: &[Series] = &[
    series(battery(BatteryChannel::ChargeLevel), Hue::Amber, "Charge"),
    Series {
        pen: Pen::Thin,
        ..series(battery(BatteryChannel::ReturnCharge), Hue::Purple, "Return")
    },
    Series {
        pen: Pen::Thin,
        ..series(battery(BatteryChannel::LandCharge), Hue::Pink, "Land")
    },
];
const FLIGHT_TIME: &[Series] = &[
    series(
        battery(BatteryChannel::RemainingFlightTime),
        Hue::Green,
        "Left",
    ),
    series(battery(BatteryChannel::ReturnTime), Hue::Purple, "Return"),
    series(battery(BatteryChannel::LandTime), Hue::Pink, "Land"),
];
const DISTANCE: &[Series] = &[
    series(Channel::DistanceToHome, Hue::Purple, "Home"),
    // Where the log doesn't tell the one to home
    series(
        Channel::Derived(dronerefly_model::Derived::DistanceToTakeoff),
        Hue::Purple,
        "Takeoff",
    ),
    series(
        Channel::Derived(dronerefly_model::Derived::DistanceToPilot),
        Hue::Teal,
        "Pilot",
    ),
];
const VOLTAGE: &[Series] = &[series(
    battery(BatteryChannel::Voltage),
    Hue::Amber,
    "Voltage",
)];
const CURRENT: &[Series] = &[series(
    battery(BatteryChannel::Current),
    Hue::Orange,
    "Current",
)];
const TEMPERATURE: &[Series] = &[series(
    battery(BatteryChannel::Temperature),
    Hue::Pink,
    "Temperature",
)];
const CELLS: &[Series] = &[
    cell(1, Hue::Blue, "1"),
    cell(2, Hue::Green, "2"),
    cell(3, Hue::Amber, "3"),
    cell(4, Hue::Pink, "4"),
    cell(5, Hue::Purple, "5"),
    cell(6, Hue::Orange, "6"),
    cell(7, Hue::Teal, "7"),
    cell(8, Hue::Gray, "8"),
    cell(9, Hue::Blue, "9"),
    cell(10, Hue::Green, "10"),
    cell(11, Hue::Amber, "11"),
    cell(12, Hue::Pink, "12"),
    cell(13, Hue::Purple, "13"),
    cell(14, Hue::Orange, "14"),
];
/// The deviation, in a chart of its own: next to the cells, a few hundredths of a volt would
/// squash their scale
const DEVIATION: &[Series] = &[series(
    battery(BatteryChannel::CellImbalance),
    Hue::Teal,
    "Deviation",
)];
/// Volts of deviation the chart shows at least: a little over its red zone, so that a balanced
/// battery reads as low at a glance
const DEVIATION_SHOWN: f64 = 0.2;
const ATTITUDE: &[Series] = &[
    series(Channel::Attitude(Angle::Pitch), Hue::Orange, "Pitch"),
    series(Channel::Attitude(Angle::Roll), Hue::Teal, "Roll"),
    series(Channel::Attitude(Angle::Yaw), Hue::Purple, "Yaw"),
];
const GIMBAL: &[Series] = &[
    series(Channel::Gimbal(Angle::Pitch), Hue::Orange, "Pitch"),
    series(Channel::Gimbal(Angle::Roll), Hue::Teal, "Roll"),
    series(Channel::Gimbal(Angle::Yaw), Hue::Purple, "Yaw"),
];
const STICKS: &[Series] = &[
    series(Channel::Stick(Stick::Throttle), Hue::Amber, "Throttle"),
    series(Channel::Stick(Stick::Yaw), Hue::Pink, "Yaw"),
    series(Channel::Stick(Stick::Pitch), Hue::Green, "Pitch"),
    series(Channel::Stick(Stick::Roll), Hue::Blue, "Roll"),
];
/// The stick in percent and the rate in degrees per second, on one scale: both near 100 in a
/// turn
const YAW_RESPONSE: &[Series] = &[
    series(Channel::Stick(Stick::Yaw), Hue::Pink, "Stick"),
    series(
        Channel::Rate(dronerefly_model::Angle::Yaw),
        Hue::Purple,
        "Rate",
    ),
];
/// The least the yaw response chart shows each side of 0: the stick's full travel
const YAW_SHOWN: f64 = 100.0;
const SIGNAL: &[Series] = &[
    series(Channel::Signal(Link::Uplink), Hue::Blue, "Up"),
    series(Channel::Signal(Link::Downlink), Hue::Teal, "Down"),
    // The one value of the logs that don't tell the two apart
    series(Channel::Signal(Link::Overall), Hue::Purple, "Signal"),
];
const GPS: &[Series] = &[
    series(Channel::GnssSatellites, Hue::Blue, "Satellites"),
    series(Channel::GnssSignalLevel, Hue::Amber, "Level"),
    series(Channel::Rtk(RtkChannel::Satellites), Hue::Teal, "RTK"),
];
const GPS_ACCURACY: &[Series] = &[
    series(Channel::GnssHorizontalAccuracy, Hue::Blue, "H"),
    series(Channel::GnssVerticalAccuracy, Hue::Amber, "V"),
];
const GPS_JAMMING: &[Series] = &[series(Channel::GnssJamming, Hue::Pink, "Jamming")];
const POSITION_ERROR: &[Series] = &[series(
    Channel::Derived(dronerefly_model::Derived::PositionError),
    Hue::Pink,
    "Error",
)];
const RTK: &[Series] = &[
    series(
        Channel::Rtk(RtkChannel::LatitudeDeviation),
        Hue::Blue,
        "Lat",
    ),
    series(
        Channel::Rtk(RtkChannel::LongitudeDeviation),
        Hue::Green,
        "Lon",
    ),
    series(
        Channel::Rtk(RtkChannel::AltitudeDeviation),
        Hue::Teal,
        "Alt",
    ),
];
/// Meters the obstacles chart shows up to, the sensors reporting far more when they see nothing
const OBSTACLES_SHOWN: f64 = 15.0;

// The setpoint over what follows it, as the rates'
const HEIGHT_TRACKING: &[Series] = &[
    series(Channel::HeightAboveTakeoff, Hue::Blue, "Height"),
    series(Channel::HeightSetpoint, Hue::Amber, "Setpoint"),
];
const CLIMB_TRACKING: &[Series] = &[
    series(Channel::VerticalSpeed, Hue::Blue, "Climb"),
    series(Channel::VerticalSpeedSetpoint, Hue::Amber, "Setpoint"),
];
// What the autopilot gives against what hovers and what it allows; the pilot's stick thin and
// gray behind
const THROTTLE: &[Series] = &[
    Series {
        pen: Pen::Thin,
        throttle: true,
        ..series(Channel::Stick(Stick::Throttle), Hue::Gray, "Stick")
    },
    series(Channel::ThrottleOutput, Hue::Blue, "Output"),
    Series {
        pen: Pen::Thin,
        ..series(Channel::HoverThrottle, Hue::Green, "Hover")
    },
    Series {
        pen: Pen::Thin,
        ..series(Channel::ThrottleLimit, Hue::Pink, "Limit")
    },
];

const VIBRATION: &[Series] = &[
    series(Channel::Vibration(BodyAxis::Front), Hue::Blue, "X"),
    series(Channel::Vibration(BodyAxis::Right), Hue::Green, "Y"),
    series(Channel::Vibration(BodyAxis::Up), Hue::Amber, "Z"),
    // A count since the start, on another scale: above the chart only
    Series {
        drawn: false,
        ..series(Channel::Clipping, Hue::Pink, "Clipping")
    },
];
/// Meters per second squared of vibration, the bad and the very bad: ArduPilot's own advice
const VIBRATION_ZONES: (f64, f64) = (30.0, 60.0);

/// The bad and the very bad vibration along an axis, none where the autopilot has no limits of
/// it: PX4's are of all three together
fn vibration_zones(flight: &Flight) -> Option<(f64, f64)> {
    (flight.meta.source.format != "px4").then_some(VIBRATION_ZONES)
}

const VIBRATION_LEVEL: &[Series] = &[series(Channel::VibrationLevel, Hue::Blue, "Level")];
/// Meters per second squared of vibration level, the bad and the very bad: half the gravity and
/// all of it, PX4's own advice
const VIBRATION_LEVEL_ZONES: (f64, f64) = (4.905, 9.81);

const EKF_TESTS: &[Series] = &[
    series(
        Channel::EkfTestRatio(EkfTest::Velocity),
        Hue::Blue,
        "Velocity",
    ),
    series(
        Channel::EkfTestRatio(EkfTest::Position),
        Hue::Green,
        "Position",
    ),
    series(Channel::EkfTestRatio(EkfTest::Height), Hue::Amber, "Height"),
    series(
        Channel::EkfTestRatio(EkfTest::Compass),
        Hue::Purple,
        "Compass",
    ),
];
/// Test ratios near the limit, and past it, where the sensor is rejected
const EKF_ZONES: (f64, f64) = (0.5, 1.0);

const COMPASS: &[Series] = &[series(Channel::MagneticField, Hue::Purple, "Field")];

const OBSTACLES: &[Series] = &[
    series(Channel::Obstacle(Direction::Front), Hue::Blue, "Front"),
    series(Channel::Obstacle(Direction::Back), Hue::Green, "Back"),
    series(Channel::Obstacle(Direction::Left), Hue::Amber, "Left"),
    series(Channel::Obstacle(Direction::Right), Hue::Pink, "Right"),
    series(Channel::Obstacle(Direction::Up), Hue::Purple, "Up"),
    series(Channel::Obstacle(Direction::Down), Hue::Teal, "Down"),
];

const MOTOR_NAMES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];

impl Chart {
    /// Every chart, those of both packs
    pub fn all() -> impl Iterator<Item = Chart> {
        Chart::LINES
            .into_iter()
            .chain([Chart::Cells(2), Chart::States, Chart::Lines])
    }

    /// The charts drawn as lines, every one but the states
    pub const LINES: [Chart; 43] = [
        Chart::Height,
        Chart::Speed,
        Chart::Battery,
        Chart::FlightTime,
        Chart::DistanceToHome,
        Chart::Voltage,
        Chart::Current,
        Chart::Temperature,
        Chart::Cells(1),
        Chart::CellImbalance,
        Chart::Attitude,
        Chart::Gimbal,
        Chart::Sticks,
        Chart::YawResponse,
        Chart::Signal,
        Chart::Gps,
        Chart::GpsAccuracy,
        Chart::GpsJamming,
        Chart::Rtk,
        Chart::Obstacles,
        Chart::PositionError,
        Chart::AttitudeTracking(Angle::Roll),
        Chart::AttitudeTracking(Angle::Pitch),
        Chart::AttitudeTracking(Angle::Yaw),
        Chart::Tracking(Angle::Roll),
        Chart::Tracking(Angle::Pitch),
        Chart::Tracking(Angle::Yaw),
        Chart::Pid(Angle::Roll),
        Chart::Pid(Angle::Pitch),
        Chart::Pid(Angle::Yaw),
        Chart::Filtering(Angle::Roll),
        Chart::Filtering(Angle::Pitch),
        Chart::Filtering(Angle::Yaw),
        Chart::DTerm,
        Chart::VibrationLevel,
        Chart::Vibration,
        Chart::EkfTests,
        Chart::Compass,
        Chart::Motors,
        Chart::MotorSpeed,
        Chart::HeightTracking,
        Chart::ClimbTracking,
        Chart::Throttle,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Chart::Height => "Height",
            Chart::Speed => "Speed",
            Chart::Battery => "Charge",
            Chart::FlightTime => "Flight time left",
            Chart::DistanceToHome => "Distance",
            Chart::Voltage => "Voltage",
            Chart::Current => "Current",
            Chart::Temperature => "Temperature",
            Chart::Cells(_) => "Cell voltages",
            Chart::CellImbalance => "Cell imbalance",
            // Apart from the attitude instrument
            Chart::Attitude => "Pitch, roll, yaw",
            Chart::Gimbal => "Gimbal",
            // Apart from the sticks instrument
            Chart::Sticks => "Stick inputs",
            Chart::YawResponse => "Yaw response",
            Chart::Signal => "Radio link",
            Chart::Gps => "GPS",
            Chart::GpsAccuracy => "GPS accuracy",
            Chart::GpsJamming => "GPS jamming",
            Chart::PositionError => "Position error",
            Chart::Rtk => "RTK precision",
            Chart::Obstacles => "Obstacles",
            Chart::AttitudeTracking(Angle::Roll) => "Roll angle",
            Chart::AttitudeTracking(Angle::Pitch) => "Pitch angle",
            Chart::AttitudeTracking(Angle::Yaw) => "Yaw angle",
            Chart::Tracking(Angle::Roll) => "Roll tracking",
            Chart::Tracking(Angle::Pitch) => "Pitch tracking",
            Chart::Tracking(Angle::Yaw) => "Yaw tracking",
            Chart::Pid(Angle::Roll) => "Roll PID",
            Chart::Pid(Angle::Pitch) => "Pitch PID",
            Chart::Pid(Angle::Yaw) => "Yaw PID",
            Chart::Filtering(Angle::Roll) => "Roll filtering",
            Chart::Filtering(Angle::Pitch) => "Pitch filtering",
            Chart::Filtering(Angle::Yaw) => "Yaw filtering",
            Chart::DTerm => "D term",
            Chart::VibrationLevel => "Vibration level",
            Chart::Vibration => "Vibration",
            Chart::EkfTests => "EKF innovations",
            Chart::Compass => "Compass",
            Chart::Motors => "Motors",
            Chart::MotorSpeed => "Motor speed",
            Chart::HeightTracking => "Height tracking",
            Chart::ClimbTracking => "Climb tracking",
            Chart::Throttle => "Throttle",
            Chart::States => "Flight states",
            Chart::Lines => "Chart",
        }
    }

    /// Whether `id` is its own, or the one of the cells of the other pack: one panel
    fn is(self, id: &str) -> bool {
        id == self.id()
            || matches!(self, Chart::Cells(_))
                && [Chart::Cells(1), Chart::Cells(2)]
                    .map(Chart::id)
                    .contains(&id)
    }

    /// The id its panel is saved by, after `chart_`
    pub fn id(self) -> &'static str {
        match self {
            Chart::Height => "height",
            Chart::Speed => "speed",
            Chart::Battery => "battery",
            Chart::FlightTime => "flight_time",
            Chart::DistanceToHome => "distance_to_home",
            Chart::Voltage => "voltage",
            Chart::Current => "current",
            Chart::Temperature => "temperature",
            Chart::Cells(2) => "cells_2",
            Chart::Cells(_) => "cells",
            Chart::CellImbalance => "cell_imbalance",
            Chart::Attitude => "attitude",
            Chart::Gimbal => "gimbal",
            Chart::Sticks => "sticks",
            Chart::YawResponse => "yaw_response",
            Chart::Signal => "signal",
            Chart::Gps => "gps",
            Chart::GpsAccuracy => "gps_accuracy",
            Chart::GpsJamming => "gps_jamming",
            Chart::PositionError => "position_error",
            Chart::Rtk => "rtk",
            Chart::Obstacles => "obstacles",
            Chart::AttitudeTracking(Angle::Roll) => "attitude_tracking_roll",
            Chart::AttitudeTracking(Angle::Pitch) => "attitude_tracking_pitch",
            Chart::AttitudeTracking(Angle::Yaw) => "attitude_tracking_yaw",
            Chart::Tracking(Angle::Roll) => "tracking_roll",
            Chart::Tracking(Angle::Pitch) => "tracking_pitch",
            Chart::Tracking(Angle::Yaw) => "tracking_yaw",
            Chart::Pid(Angle::Roll) => "pid_roll",
            Chart::Pid(Angle::Pitch) => "pid_pitch",
            Chart::Pid(Angle::Yaw) => "pid_yaw",
            Chart::Filtering(Angle::Roll) => "filtering_roll",
            Chart::Filtering(Angle::Pitch) => "filtering_pitch",
            Chart::Filtering(Angle::Yaw) => "filtering_yaw",
            Chart::DTerm => "d_term",
            Chart::VibrationLevel => "vibration_level",
            Chart::Vibration => "vibration",
            Chart::EkfTests => "ekf_tests",
            Chart::Compass => "compass",
            Chart::Motors => "motors",
            Chart::MotorSpeed => "motor_speed",
            Chart::HeightTracking => "height_tracking",
            Chart::ClimbTracking => "climb_tracking",
            Chart::Throttle => "throttle",
            Chart::States => "states",
            Chart::Lines => "lines",
        }
    }

    /// The lines drawn, on a flight with `two_packs` of batteries or one
    pub fn series(self, two_packs: bool) -> Vec<Series> {
        if two_packs {
            match self {
                // The total, which the pilot's app shows, thinner than its packs
                Chart::Battery => {
                    let total = Series {
                        name: "Total",
                        hue: Hue::Gray,
                        pen: Pen::Thin,
                        ..BATTERY[0]
                    };
                    // What it needs is the aircraft's, not a pack's
                    return std::iter::once(total)
                        .chain(per_pack(&BATTERY[..1]))
                        .chain(BATTERY[1..].iter().copied())
                        .collect();
                }
                Chart::Voltage | Chart::Current | Chart::Temperature | Chart::CellImbalance => {
                    return per_pack(self.series(false).as_slice());
                }
                Chart::Cells(pack) => {
                    return CELLS
                        .iter()
                        .map(|s| Series {
                            channel: in_pack(s.channel, pack),
                            ..*s
                        })
                        .collect();
                }
                _ => {}
            }
        }
        match self {
            Chart::AttitudeTracking(axis) => {
                // The angle over the setpoint, which jumps more: the aircraft smooths it
                return vec![
                    series(Channel::AttitudeSetpoint(axis), Hue::Amber, "Setpoint"),
                    series(Channel::Attitude(axis), Hue::Blue, "Angle"),
                ];
            }
            Chart::Tracking(axis) => {
                // The setpoint over the gyro, which follows it
                return vec![
                    series(Channel::Rate(axis), Hue::Blue, "Gyro"),
                    series(Channel::RateSetpoint(axis), Hue::Amber, "Setpoint"),
                ];
            }
            Chart::Pid(axis) => {
                let terms = [
                    (Term::P, Hue::Green, "P"),
                    (Term::I, Hue::Amber, "I"),
                    (Term::D, Hue::Pink, "D"),
                    (Term::F, Hue::Purple, "F"),
                    (Term::S, Hue::Teal, "S"),
                ];
                return terms
                    .into_iter()
                    .map(|(term, hue, name)| Series {
                        pen: Pen::Thin,
                        ..series(Channel::Pid(term, axis), hue, name)
                    })
                    .chain([series(Channel::PidSum(axis), Hue::Blue, "Sum")])
                    .collect();
            }
            Chart::Filtering(axis) => {
                // The filtered gyro over what it was before, the noise left grey around it
                return vec![
                    Series {
                        pen: Pen::Faint,
                        ..series(Channel::RateUnfiltered(axis), Hue::Gray, "Unfiltered")
                    },
                    series(Channel::Rate(axis), Hue::Blue, "Filtered"),
                ];
            }
            Chart::DTerm => {
                return [
                    (Angle::Roll, Hue::Teal, "Roll"),
                    (Angle::Pitch, Hue::Orange, "Pitch"),
                    (Angle::Yaw, Hue::Purple, "Yaw"),
                ]
                .into_iter()
                .map(|(axis, hue, name)| series(Channel::Pid(Term::D, axis), hue, name))
                .collect();
            }
            Chart::Motors | Chart::MotorSpeed => {
                let channel = match self {
                    Chart::Motors => MotorChannel::Output,
                    _ => MotorChannel::Rpm,
                };
                return (1..=8)
                    .zip(MOTOR_NAMES)
                    .map(|(motor, name)| {
                        series(Channel::Motor(motor, channel), motor_hue(motor), name)
                    })
                    .collect();
            }
            _ => {}
        }
        let series: &[Series] = match self {
            Chart::Height => HEIGHT,
            Chart::Speed => SPEED,
            Chart::Battery => BATTERY,
            Chart::FlightTime => FLIGHT_TIME,
            Chart::DistanceToHome => DISTANCE,
            Chart::Voltage => VOLTAGE,
            Chart::Current => CURRENT,
            Chart::Temperature => TEMPERATURE,
            Chart::Cells(_) => CELLS,
            Chart::CellImbalance => DEVIATION,
            Chart::Attitude => ATTITUDE,
            Chart::Gimbal => GIMBAL,
            Chart::Sticks => STICKS,
            Chart::YawResponse => YAW_RESPONSE,
            Chart::Signal => SIGNAL,
            Chart::Gps => GPS,
            Chart::GpsAccuracy => GPS_ACCURACY,
            Chart::GpsJamming => GPS_JAMMING,
            Chart::PositionError => POSITION_ERROR,
            Chart::Rtk => RTK,
            Chart::Obstacles => OBSTACLES,
            Chart::VibrationLevel => VIBRATION_LEVEL,
            Chart::Vibration => VIBRATION,
            Chart::EkfTests => EKF_TESTS,
            Chart::Compass => COMPASS,
            Chart::HeightTracking => HEIGHT_TRACKING,
            Chart::ClimbTracking => CLIMB_TRACKING,
            Chart::Throttle => THROTTLE,
            Chart::States
            | Chart::Lines
            | Chart::AttitudeTracking(_)
            | Chart::Tracking(_)
            | Chart::Pid(_)
            | Chart::Filtering(_)
            | Chart::DTerm
            | Chart::Motors
            | Chart::MotorSpeed => &[],
        };
        series.to_vec()
    }

    /// Whether it draws colored bands of its own under its lines
    pub fn has_zones(self) -> bool {
        matches!(
            self,
            Chart::Battery
                | Chart::CellImbalance
                | Chart::Obstacles
                | Chart::Vibration
                | Chart::VibrationLevel
                | Chart::EkfTests
                | Chart::YawResponse
        )
    }

    /// Whether the flight has something to draw in it
    pub fn has_data(self, flight: &Flight) -> bool {
        match self {
            Chart::States => !states::lanes(flight).is_empty(),
            // Of the host's lines, which the chart knows only when drawn
            Chart::Lines => true,
            // What a chart of tracking or filtering is about: without its setpoint or its gyro
            // before the filters, the line left is only what other charts show
            Chart::AttitudeTracking(axis) => flight.has(Channel::AttitudeSetpoint(axis)),
            Chart::Tracking(axis) => flight.has(Channel::RateSetpoint(axis)),
            Chart::Filtering(axis) => flight.has(Channel::RateUnfiltered(axis)),
            Chart::HeightTracking => flight.has(Channel::HeightSetpoint),
            Chart::ClimbTracking => flight.has(Channel::VerticalSpeedSetpoint),
            // The stick alone makes no chart of the throttle
            _ => self
                .series(two_packs(flight))
                .iter()
                .filter(|s| !s.throttle)
                .any(|s| flight.values(s.channel).is_some_and(|s| s.has_values())),
        }
    }

    /// Decimals of the values shown
    pub fn precision(self, channel: Channel) -> usize {
        match self {
            Chart::Height | Chart::Speed => 1,
            // In percent, rather than from -1 to 1
            Chart::Battery | Chart::DistanceToHome | Chart::Sticks | Chart::YawResponse => 0,
            _ => channel.info().precision.into(),
        }
    }

    /// The scale it holds whatever the time shown, so that it stays still as the time moves: its
    /// lowest and highest, in the user's units. None for the charts that follow their values.
    pub fn scale(
        self,
        flight: &Flight,
        lines: &[Trace],
        units: Units,
        yaw_shown: f64,
    ) -> Option<(f64, f64)> {
        let most = |channels: &mut dyn Iterator<Item = Channel>| {
            channels
                .filter_map(|channel| flight.values(channel))
                .flat_map(|series| series.iter().filter(|v| v.is_finite()))
                .fold(0.0_f64, f64::max)
        };
        match self {
            // From none to the most of the whole flight, a minute over it
            Chart::FlightTime => {
                let most = most(&mut FLIGHT_TIME.iter().map(|line| line.channel));
                Some((0.0, ((most / 60.0).floor() + 1.0) * 60.0))
            }
            // From stopped to full, a little over it to see them reach it
            Chart::Motors => Some((0.0, 105.0)),
            Chart::Battery => Some((0.0, 100.0)),
            // From none to the most of the whole flight, past the red zone, so that the zones
            // are seen
            Chart::CellImbalance => {
                let most = most(&mut lines.iter().map(|line| line.channel));
                let top = DEVIATION_SHOWN.max((most * 100.0).ceil() / 100.0 + 0.01);
                Some((0.0, top))
            }
            // 0 in the middle, the turns to the left under it and to the right over it
            Chart::YawResponse => Some((-yaw_shown, yaw_shown)),
            Chart::Obstacles => Some((0.0, units.convert(Quantity::Length, OBSTACLES_SHOWN))),
            _ => None,
        }
    }

    /// The bands of its own under its lines, in the user's units. The last one goes up to
    /// `highest`, the highest value shown, when it goes past the band; the cells' imbalance's to
    /// `ceiling`, over the top of the chart.
    pub fn zones(
        self,
        flight: &Flight,
        units: Units,
        highest: impl FnOnce() -> f64,
        ceiling: f64,
    ) -> Vec<Zone> {
        let zone = |from, to, tone| Zone { from, to, tone };
        let upper = |(caution, danger): (f64, f64), quantity| {
            // Amber, then red half as far again, or up to the highest value shown when it goes
            // past: not the chart's top, as the zones set its scale when it fits itself
            let caution = units.convert(quantity, caution);
            let danger = units.convert(quantity, danger);
            vec![
                zone(caution, danger, Tone::Caution),
                zone(danger, highest().max(danger * 1.5), Tone::Danger),
            ]
        };
        match self {
            Chart::Battery => {
                // Under the critical warning red, under the low one amber, as the pilot set them
                let set = |channel| {
                    flight
                        .values(battery(channel))?
                        .iter()
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .last()
                };
                let critical = set(BatteryChannel::CriticalThreshold);
                let low = set(BatteryChannel::LowThreshold);
                [
                    critical.map(|c| zone(0.0, c, Tone::Danger)),
                    low.map(|l| zone(critical.unwrap_or(0.0), l, Tone::Caution)),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
            Chart::Obstacles => {
                let length = |meters| units.convert(Quantity::Length, meters);
                let alerts::Zones {
                    caution, danger, ..
                } = alerts::OBSTACLE;
                vec![
                    zone(0.0, length(danger), Tone::Danger),
                    zone(length(danger), length(caution), Tone::Caution),
                ]
            }
            Chart::Vibration => vibration_zones(flight)
                .map(|zones| upper(zones, Quantity::Acceleration))
                .unwrap_or_default(),
            Chart::VibrationLevel => upper(VIBRATION_LEVEL_ZONES, Quantity::Acceleration),
            Chart::EkfTests => upper(EKF_ZONES, Quantity::Ratio),
            Chart::CellImbalance => {
                let alerts::Zones {
                    caution, danger, ..
                } = alerts::CELL_IMBALANCE;
                vec![
                    zone(caution, danger, Tone::Caution),
                    zone(danger, ceiling, Tone::Danger),
                ]
            }
            _ => Vec::new(),
        }
    }

    /// The values its lines can't go past, marked: the limit of the sum of the terms, as the
    /// flight controller holds it; a motor at full
    pub fn limits(self, flight: &Flight) -> Vec<f64> {
        match self {
            Chart::Pid(axis) => {
                let limit = flight.meta.tuning.as_ref().and_then(|tuning| match axis {
                    Angle::Yaw => tuning.pid_sum_limit_yaw,
                    _ => tuning.pid_sum_limit,
                });
                limit.map_or_else(Vec::new, |limit| vec![limit, -limit])
            }
            Chart::Motors => vec![100.0],
            _ => Vec::new(),
        }
    }
}

/// How far each side of 0 the yaw response chart shows: the stick's travel, or the heading's
/// fastest turns in the air, but a glitch of the heading
pub(crate) fn yaw_shown(flight: &Flight) -> f64 {
    let in_air = |t: f64| {
        flight
            .phase_at(t)
            .is_some_and(|phase| phase != dronerefly_model::Phase::Ground)
    };
    let yaw_rate = Channel::Rate(dronerefly_model::Angle::Yaw);
    let Some((timeline, rate)) = flight.sampled(yaw_rate) else {
        return YAW_SHOWN;
    };
    let mut rates: Vec<f64> = (0..rate.len())
        .filter(|&i| in_air(timeline.t[i]))
        .map(|i| rate.get(i).abs())
        .filter(|v| v.is_finite())
        .collect();
    rates.sort_by(f64::total_cmp);
    // The 99.5th percentile, up to the next 50
    let fast = rates.get(rates.len() * 995 / 1000).copied().unwrap_or(0.0);
    YAW_SHOWN.max((fast / 50.0).ceil() * 50.0)
}

/// Whether the battery is two packs, whose lines are drawn apart
pub fn two_packs(flight: &Flight) -> bool {
    flight.meta.batteries.len() > 1
}

/// A value as drawn: in the user's units
fn shown(channel: Channel, units: Units, value: f64) -> f64 {
    units.convert(channel.info().quantity, value)
}

/// What the user chose of a chart, and what its host gave it in place of its own: lines, a scale,
/// zones
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartOptions {
    /// The lines hidden, by channel id
    pub hidden: BTreeSet<String>,
    /// In place of the chart's. They share a scale by unit, the first on the left, the second on
    /// the right: a third unit is only named above the chart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<LineSpec>>,
    /// The bounds of the left scale, in SI units: one that isn't there follows the values
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<ValueRange>,
    /// Bands under the lines, on the left scale, in place of the chart's
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<Zone>>,
    /// The names and values above the lines
    #[serde(skip_serializing_if = "is_true")]
    pub legend: bool,
    /// The flight modes behind the lines, but in a chart with zones, whose colors they would be
    /// mistaken for
    #[serde(skip_serializing_if = "is_true")]
    pub modes: bool,
}

impl Default for ChartOptions {
    fn default() -> Self {
        ChartOptions {
            hidden: BTreeSet::new(),
            lines: None,
            range: None,
            zones: None,
            legend: true,
            modes: true,
        }
    }
}

fn is_true(value: &bool) -> bool {
    *value
}

/// A line a host gives a chart: its channel, by id, and how it is drawn
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineSpec {
    pub channel: String,
    /// The channel's by default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Red, green, blue and opacity; the next of the palette by default, which follows the theme
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 4]>,
    #[serde(default)]
    pub style: LineStyle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineStyle {
    #[default]
    Solid,
    Thin,
    /// Filled down to the bottom of the chart
    Area,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ValueRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// A band under the lines, in SI units
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub from: f64,
    pub to: f64,
    pub tone: Tone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Caution,
    Danger,
}

impl ChartOptions {
    /// Those of `chart` among the lines last hidden in every chart, as `chart/channel`
    pub fn of(chart: Chart, lines: &BTreeSet<String>) -> Self {
        let hidden = lines
            .iter()
            .filter_map(|line| line.split_once('/'))
            .filter(|(id, _)| chart.is(id))
            .map(|(_, channel)| channel.to_owned())
            .collect();
        ChartOptions {
            hidden,
            ..ChartOptions::default()
        }
    }

    /// Puts them among the lines last hidden, in the place of the chart's
    pub fn keep(&self, chart: Chart, lines: &mut BTreeSet<String>) {
        lines.retain(|line| !line.split_once('/').is_some_and(|(id, _)| chart.is(id)));
        let id = chart.id();
        lines.extend(self.hidden.iter().map(|channel| format!("{id}/{channel}")));
    }
}

/// The color of a motor, numbered from 1, in its charts and on the attitude's aircraft
pub fn motor_hue(motor: u8) -> Hue {
    PALETTE[usize::from(motor.max(1) - 1) % PALETTE.len()]
}

/// The colors of the host's lines that have none, in turn
const PALETTE: [Hue; 8] = [
    Hue::Blue,
    Hue::Green,
    Hue::Amber,
    Hue::Pink,
    Hue::Purple,
    Hue::Teal,
    Hue::Orange,
    Hue::Gray,
];

/// The color of a line: one of ours, or red, green, blue and opacity as its host gave them
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineColor {
    Hue(Hue),
    Given([u8; 4]),
}

/// A line as drawn this frame: the chart's own, or a host's, in its color, on its scale
#[derive(Debug, Clone)]
pub struct Trace {
    pub channel: Channel,
    pub color: LineColor,
    pub name: String,
    pub drawn: bool,
    pub pen: Pen,
    /// On the scale on the right: the second unit of a host's lines
    pub right: bool,
    /// See [`Series::throttle`]
    pub throttle: bool,
}

/// A value of a line as the chart shows it: in the user's units, the throttle from its lowest
pub fn line_value(line: &Trace, units: Units, value: f64) -> f64 {
    match line.throttle {
        true => (value + 1.0) * 50.0,
        false => shown(line.channel, units, value),
    }
}

/// The lines of a chart: the host's, else its own
pub fn traces(
    chart: Chart,
    options: &ChartOptions,
    two_packs: bool,
    channels: Channels,
    units: Units,
) -> Vec<Trace> {
    let Some(specs) = &options.lines else {
        return chart
            .series(two_packs)
            .into_iter()
            .map(|s| Trace {
                channel: s.channel,
                color: LineColor::Hue(s.hue),
                name: s.name.to_owned(),
                drawn: s.drawn,
                pen: s.pen,
                right: false,
                throttle: s.throttle,
            })
            .collect();
    };
    let mut scales: Vec<&str> = Vec::new();
    specs
        .iter()
        .enumerate()
        .filter_map(|(i, spec)| {
            let channel = Channel::from_id(&spec.channel)
                .or_else(|| channels.channels().find(|c| c.id() == spec.channel))?;
            // A scale per unit, in their order: past the second, only named above the chart
            let unit = units.channel_unit(channel);
            let scale = scales.iter().position(|u| *u == unit).unwrap_or_else(|| {
                scales.push(unit);
                scales.len() - 1
            });
            let color = spec.color.map_or_else(
                || LineColor::Hue(PALETTE[i % PALETTE.len()]),
                LineColor::Given,
            );
            Some(Trace {
                channel,
                color,
                name: spec.label.clone().unwrap_or_else(|| channel.label()),
                drawn: scale < 2,
                pen: match spec.style {
                    LineStyle::Solid => Pen::Solid,
                    LineStyle::Thin => Pen::Thin,
                    LineStyle::Area => Pen::Area,
                },
                right: scale == 1,
                throttle: false,
            })
        })
        .collect()
}

/// A line's value at `t` as its legend's tooltip shows it, with its unit
pub fn value_text(chart: Chart, line: &Trace, channels: Channels, units: Units, t: f64) -> String {
    let channel = line.channel;
    let duration = channel.info().quantity == Quantity::Duration;
    let Some(v) = channels.value_at(channel, t).filter(|v| v.is_finite()) else {
        return "—".to_owned();
    };
    if duration {
        return minutes(v);
    }
    // The throttle stick as precise as the output it is beside
    let decimals = match line.throttle {
        true => 1,
        false => chart.precision(channel),
    };
    // Degrees of an angle stick to the number; other units, °C included, after a space
    let unit = match units.channel_unit(channel) {
        "°" => "°".to_owned(),
        "" => String::new(),
        unit => format!(" {unit}"),
    };
    format!("{}{unit}", number(line_value(line, units, v), decimals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_chart_has_lines_and_an_id() {
        for chart in Chart::LINES {
            assert!(!chart.series(false).is_empty(), "{chart:?}");
            assert!(!chart.series(true).is_empty(), "{chart:?}");
        }
    }

    #[test]
    fn a_hosts_lines_take_a_scale_per_unit_the_third_only_named() {
        let flight = Flight::new(dronerefly_model::FlightData::default());
        let channels = Channels {
            flight: &flight,
            ground: None,
        };
        let spec = |channel: &str| LineSpec {
            channel: channel.to_owned(),
            label: None,
            color: None,
            style: LineStyle::Solid,
        };
        let options = ChartOptions {
            lines: Some(vec![
                spec("height_above_takeoff"),
                spec("battery_charge_level"),
                spec("horizontal_speed"),
                spec("height_above_ground_measured"),
                spec("no_such_channel"),
            ]),
            ..ChartOptions::default()
        };
        let lines = traces(Chart::Lines, &options, false, channels, Units::Metric);
        let scales: Vec<(bool, bool)> = lines.iter().map(|t| (t.drawn, t.right)).collect();
        // Meters on the left, percent on the right, the speed only named, the other height on
        // the left: a channel this flight hasn't is left out
        assert_eq!(
            scales,
            [(true, false), (true, true), (false, false), (true, false)]
        );
        assert_eq!(lines[0].name, Channel::HeightAboveTakeoff.label());
        // Without lines, the chart's own
        let own = traces(
            Chart::Speed,
            &ChartOptions::default(),
            false,
            channels,
            Units::Metric,
        );
        assert_eq!(own.len(), SPEED.len());
    }

    #[test]
    fn two_packs_draw_a_line_each() {
        let pack = |series: &[Series], pack| {
            series
                .iter()
                .filter(
                    |s| matches!(s.channel, Channel::Battery(BatteryId::Pack(p), _) if p == pack),
                )
                .count()
        };
        let voltage = Chart::Voltage.series(true);
        assert_eq!((pack(&voltage, 1), pack(&voltage, 2)), (1, 1));
        // The total, a line per pack, then the charges to return and to land, the aircraft's
        let battery = Chart::Battery.series(true);
        assert_eq!(
            (battery.len(), pack(&battery, 1), pack(&battery, 2)),
            (5, 1, 1)
        );
        let cells = Chart::Cells(2).series(true);
        assert!(cells.len() > 1 && pack(&cells, 2) == cells.len());
        assert_eq!(pack(&Chart::Voltage.series(false), 1), 0);
        // The deviation of each pack, in a chart of its own
        let deviation = Chart::CellImbalance.series(true);
        assert_eq!(
            (deviation.len(), pack(&deviation, 1), pack(&deviation, 2)),
            (2, 1, 1)
        );
    }

    #[test]
    fn the_deviation_is_in_its_own_chart_not_with_the_cells() {
        let is_deviation = |s: &Series| {
            matches!(
                s.channel,
                Channel::Battery(_, BatteryChannel::CellImbalance)
            )
        };
        for two in [false, true] {
            assert!(!Chart::Cells(1).series(two).iter().any(is_deviation));
            assert!(Chart::CellImbalance.series(two).iter().all(is_deviation));
        }
    }

    #[test]
    fn the_cells_of_each_pack_are_saved_apart() {
        assert_eq!(Chart::Cells(1).id(), "cells");
        assert_eq!(Chart::Cells(2).id(), "cells_2");
    }

    /// A flight of three seconds with channels of a value each second
    fn flight(channels: &[(Channel, [f32; 3])]) -> Flight {
        let mut data = dronerefly_model::FlightData::default();
        let series = channels
            .iter()
            .map(|(channel, values)| (*channel, dronerefly_model::Values::F32(values.to_vec())));
        data.streams.push(dronerefly_model::Stream::sampled(
            "main",
            vec![0.0, 1.0, 2.0],
            series.collect(),
        ));
        Flight::new(data)
    }

    #[test]
    fn a_scale_that_holds_still_has_the_most_of_the_whole_flight() {
        let left = battery(BatteryChannel::RemainingFlightTime);
        let imbalance = battery(BatteryChannel::CellImbalance);
        let flight = flight(&[
            (left, [610.0, 300.0, 20.0]),
            (imbalance, [0.01, 0.31, 0.02]),
        ]);
        let channels = Channels {
            flight: &flight,
            ground: None,
        };
        let scale = |chart: Chart, units| {
            let lines = traces(chart, &ChartOptions::default(), false, channels, units);
            chart.scale(&flight, &lines, units, 150.0)
        };
        assert_eq!(scale(Chart::FlightTime, Units::Metric), Some((0.0, 660.0)));
        let (low, high) = scale(Chart::CellImbalance, Units::Metric).unwrap();
        assert!(low == 0.0 && (0.31..0.34).contains(&high), "{high}");
        assert_eq!(
            scale(Chart::YawResponse, Units::Metric),
            Some((-150.0, 150.0))
        );
        let feet = scale(Chart::Obstacles, Units::Imperial).unwrap().1;
        assert!((feet - 49.2126).abs() < 1e-3);
        assert_eq!(scale(Chart::Height, Units::Metric), None);
    }

    #[test]
    fn the_zones_go_up_to_the_values_past_them() {
        let flight = flight(&[
            (battery(BatteryChannel::LowThreshold), [30.0; 3]),
            (battery(BatteryChannel::CriticalThreshold), [10.0; 3]),
        ]);
        let zones = |chart: Chart, highest: f64| {
            let zones = chart.zones(&flight, Units::Metric, || highest, 9.0);
            let told = zones.iter().map(|zone| (zone.from, zone.to, zone.tone));
            told.collect::<Vec<_>>()
        };
        let (caution, danger) = (Tone::Caution, Tone::Danger);
        assert_eq!(
            zones(Chart::Battery, 0.0),
            [(0.0, 10.0, danger), (10.0, 30.0, caution)]
        );
        assert_eq!(
            zones(Chart::Vibration, 20.0),
            [(30.0, 60.0, caution), (60.0, 90.0, danger)]
        );
        assert_eq!(zones(Chart::Vibration, 200.0)[1], (60.0, 200.0, danger));
        // A ratio, in percent
        assert_eq!(zones(Chart::EkfTests, 0.0)[0], (50.0, 100.0, caution));
        assert_eq!(zones(Chart::CellImbalance, 0.0)[1].1, 9.0);
        assert!(zones(Chart::Height, 0.0).is_empty());
        assert_eq!(Chart::Motors.limits(&flight), [100.0]);
    }
}
