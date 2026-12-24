//! The charts, one per panel, which the user can tab, split and move. They share the time axis,
//! the pointer and the playhead: zooming one zooms them all, hovering one shows its time on all.
//! A click moves the playhead, a drag of the playhead line scrubs; the wheel and a drag elsewhere
//! zoom and pan the time, a double click shows it all. The charts open on a minute around the
//! playhead and, when it moves by playing or from outside them, follow it: it stays in the middle
//! and the lines move under it. The wheel widens or narrows the time they show. A click on a
//! line's name above a chart hides or shows that line.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use dronerefly_flight_map::ground;
use dronerefly_model::performance::{yaw_response, Turn};
use dronerefly_model::{
    alerts, Angle, BatteryChannel, BatteryId, BodyAxis, Channel, Direction, EkfTest, FlightLog,
    Link, MotorChannel, Quantity, RtkChannel, Stick, Term,
};
use dronerefly_session::{Call, Channels, Session};
use egui::{Id, Stroke, Ui};
use egui_plot::{AxisHints, Line, Plot, PlotPoints, Points, Polygon};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::pyramid::Pyramid;
use super::states::{self, Lane, Mode};
use super::ViewId;
use crate::theme::{self, Hue};
use crate::timeline::clock;
use crate::ui::icons::Icon;
use crate::ui::widgets;
use crate::units::Units;

/// Points drawn per point of width at most: more adds nothing visible
const POINTS_PER_PIXEL: f32 = 3.0;
/// How close to the playhead, in points, the pointer grabs it
const GRAB_DISTANCE: f32 = 5.0;
/// The height of the row of values above a chart, and with the choice of a pack
const VALUES_HEIGHT: f32 = 14.0;
const PACK_CHOICE_HEIGHT: f32 = 20.0;
/// The time shown around the playhead, in seconds, until the wheel changes it
const FOLLOW_SPAN: f64 = 60.0;
/// How opaque the relief of the ground is under the height
const GROUND_FILL: f32 = 0.18;

/// A chart, and the panel showing it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
struct Series {
    channel: Channel,
    hue: Hue,
    name: &'static str,
    drawn: bool,
    pen: Pen,
    /// The throttle stick in percent from its lowest, beside what the motors are asked for: not
    /// from its middle as the sticks' chart shows it
    throttle: bool,
}

/// How a line is drawn: a total beside its packs thinner, the ground filled down to the bottom
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pen {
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
const PACKS: [(u8, Hue, &str); 2] = [(1, Hue::Blue, "Battery 1"), (2, Hue::Orange, "Battery 2")];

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
    series(Channel::Satellites, Hue::Blue, "Satellites"),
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
/// Meters the obstacles chart shows up to, the sensors reporting far more when they see nothing;
/// and within which an obstacle is near, then close: the amber and the red zones under its lines
const OBSTACLES_SHOWN: f64 = 15.0;
const OBSTACLES_ZONES: [(f64, f64, bool); 2] = [
    (0.0, alerts::OBSTACLE.danger, true),
    (alerts::OBSTACLE.danger, alerts::OBSTACLE.caution, false),
];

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
fn vibration_zones(flight: &FlightLog) -> Option<(f64, f64)> {
    (flight.meta.source.format != "PX4 log").then_some(VIBRATION_ZONES)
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
    const LINES: [Chart; 43] = [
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
    fn series(self, two_packs: bool) -> Vec<Series> {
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
    fn has_zones(self) -> bool {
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
    pub fn has_data(self, flight: &FlightLog) -> bool {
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
                .any(|s| flight.series(s.channel).is_some_and(|s| s.has_values())),
        }
    }

    /// Decimals of the values shown
    fn precision(self, channel: Channel) -> usize {
        match self {
            Chart::Height | Chart::Speed => 1,
            // In percent, rather than from -1 to 1
            Chart::Battery | Chart::DistanceToHome | Chart::Sticks | Chart::YawResponse => 0,
            _ => channel.info().precision.into(),
        }
    }
}

/// How far each side of 0 the yaw response chart shows: the stick's travel, or the heading's
/// fastest turns in the air, but a glitch of the heading
fn yaw_shown(flight: &FlightLog) -> f64 {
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

/// Seconds as minutes and seconds
fn minutes(seconds: f64) -> String {
    let seconds = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Whether the battery is two packs, whose lines are drawn apart
fn two_packs(flight: &FlightLog) -> bool {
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

/// The colors of the host's lines that have none, in turn
/// The color of a motor, numbered from 1, in its charts and on the attitude's aircraft
pub(super) fn motor_hue(motor: u8) -> Hue {
    PALETTE[usize::from(motor.max(1) - 1) % PALETTE.len()]
}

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

/// A line as drawn this frame: the chart's own, or a host's, in its color, on its scale
#[derive(Debug, Clone)]
struct Trace {
    channel: Channel,
    color: egui::Color32,
    name: String,
    drawn: bool,
    pen: Pen,
    /// On the scale on the right: the second unit of a host's lines
    right: bool,
    /// See [`Series::throttle`]
    throttle: bool,
}

/// A value of a line as the chart shows it: in the user's units, the throttle from its lowest
fn line_value(line: &Trace, units: Units, value: f64) -> f64 {
    match line.throttle {
        true => (value + 1.0) * 50.0,
        false => shown(line.channel, units, value),
    }
}

/// The lines of a chart: the host's, else its own
fn traces(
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
                color: theme::hue(s.hue),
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
                || theme::hue(PALETTE[i % PALETTE.len()]),
                |[r, g, b, a]| egui::Color32::from_rgba_unmultiplied(r, g, b, a),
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

/// From the values of the right scale to the place on the left one they are drawn at, and back
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rescale {
    right: (f64, f64),
    left: (f64, f64),
}

impl Rescale {
    fn to_left(self, value: f64) -> f64 {
        let (r0, r1) = self.right;
        let (l0, l1) = self.left;
        l0 + (value - r0) * (l1 - l0) / (r1 - r0)
    }

    fn to_right(self, value: f64) -> f64 {
        let (r0, r1) = self.right;
        let (l0, l1) = self.left;
        r0 + (value - l0) * (r1 - r0) / (l1 - l0)
    }
}

/// The lowest and highest values of lines over the time shown, as drawn, a little room around
/// them; none without values
fn extent<'a>(
    view: &ChartsView,
    lines: impl Iterator<Item = &'a Trace>,
    (from, to): (f64, f64),
    max: usize,
    units: Units,
) -> Option<(f64, f64)> {
    let (low, high) = lines
        .flat_map(|line| {
            view.pyramid(line.channel)
                .into_iter()
                .flat_map(move |pyramid| pyramid.visible(from, to, max).iter())
                .map(move |point| line_value(line, units, point[1]))
        })
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    if low > high {
        return None;
    }
    let room = if high > low { (high - low) * 0.05 } else { 1.0 };
    Some((low - room, high + room))
}

/// The labels of a scale whose marks fall anywhere, as the right one's: decimals enough for a
/// step between them
fn decimals_for(span: f64) -> usize {
    let step = (span / 5.0).abs();
    if step >= 10.0 || step == 0.0 || !step.is_finite() {
        0
    } else {
        (-step.log10().floor()).clamp(0.0, 4.0) as usize
    }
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

/// What the charts share between frames
#[derive(Default)]
pub struct ChartsView {
    flight: Option<Arc<FlightLog>>,
    /// The ground's channels whose levels are among them, once known
    ground: Option<Arc<FlightLog>>,
    /// The levels of each drawn channel
    pyramids: Vec<(Channel, Pyramid)>,
    /// The lanes of the states
    lanes: Vec<Lane>,
    /// The flight modes behind the lines
    modes: Vec<Mode>,
    /// The turns of the yaw response, and how far each side of 0 its chart shows
    yaw_turns: Vec<Turn>,
    yaw_shown: f64,
    /// The top of the lanes shown that the scroll bar of a view asks for, from the next frame on
    lanes_top: Option<(ViewId, f64)>,
    /// The charts whose scale the user set, by dragging it: theirs to keep and to move up and
    /// down, until a double click or another flight
    scaled: HashSet<(ViewId, Chart)>,
    /// The time under the pointer, on any chart, last frame: every chart shows its values there
    hover: Option<f64>,
    /// The pointer was close enough to the playhead to grab it, last frame
    near_playhead: bool,
    /// The view whose playhead is being dragged
    scrubbing: Option<ViewId>,
    /// The viewport of its chart: a host may draw each view in a viewport of its own, whose
    /// input the others' passes don't have
    scrubbing_in: Option<egui::ViewportId>,
    /// What the charts see this frame, shown from the next one
    next_hover: Option<f64>,
    next_near_playhead: bool,
    /// The time shown around the playhead when following it, in seconds
    span: f64,
    /// The playhead and the time shown, last frame: what moved since
    playhead: Option<f64>,
    width: Option<f64>,
    /// Where the charts last sent the playhead: they don't follow a move of their own
    seeked: Option<f64>,
    /// What the charts see this frame, kept for the next one
    next_playhead: Option<f64>,
    next_width: Option<f64>,
    /// The time the charts show, from the last frame one was drawn in
    shown: Option<(f64, f64)>,
    next_shown: Option<(f64, f64)>,
}

impl ChartsView {
    /// The time the charts show, from `from` to `to` seconds: the last a chart showed, else the
    /// span they follow the playhead with, around it
    pub fn time_shown(&self, flight: &Arc<FlightLog>, playhead: f64) -> (f64, f64) {
        let same = self.flight.as_ref().is_some_and(|f| Arc::ptr_eq(f, flight));
        match self.shown.filter(|_| same) {
            Some(shown) => shown,
            None => {
                let span = if same { self.span } else { FOLLOW_SPAN };
                following(playhead, span.min(flight.end()), 0.0, flight.end())
            }
        }
    }

    fn pyramid(&self, channel: Channel) -> Option<&Pyramid> {
        self.pyramids
            .iter()
            .find(|(c, _)| *c == channel)
            .map(|(_, p)| p)
    }

    /// The levels of a channel none of the charts has, as a host's line: once it has values
    fn ensure(&mut self, channel: Channel, channels: Channels) {
        if self.pyramid(channel).is_some() {
            return;
        }
        let log = channels.log(channel);
        if let Some((timeline, series)) = log.sampled(channel).filter(|(_, s)| s.has_values()) {
            let pyramid = Pyramid::new(timeline, series);
            self.pyramids.push((channel, pyramid));
        }
    }

    /// The levels of the flight's channels, built once per flight, and of its ground's once
    /// they come
    fn prepare(&mut self, flight: &Arc<FlightLog>, ground: Option<&Arc<FlightLog>>) {
        self.prepare_flight(flight);
        let same = match (ground, &self.ground) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.pyramids.retain(|(channel, _)| flight.has(*channel));
        if let Some(ground) = ground {
            // Those the log recorded stay
            let only_ground = |channel: &Channel| !flight.has(*channel);
            for channel in [ground::GROUND_HEIGHT, ground::ABOVE_GROUND]
                .into_iter()
                .filter(only_ground)
            {
                if self.pyramid(channel).is_some() {
                    continue;
                }
                let sampled = ground.sampled(channel).filter(|(_, s)| s.has_values());
                if let Some((timeline, series)) = sampled {
                    let pyramid = Pyramid::new(timeline, series);
                    self.pyramids.push((channel, pyramid));
                }
            }
        }
        self.ground = ground.cloned();
    }

    fn prepare_flight(&mut self, flight: &Arc<FlightLog>) {
        if self.flight.as_ref().is_some_and(|f| Arc::ptr_eq(f, flight)) {
            return;
        }
        self.ground = None;
        let two = two_packs(flight);
        // A channel in two charts has its levels once
        let channels: BTreeSet<Channel> = Chart::LINES
            .iter()
            .chain(&[Chart::Cells(2)])
            .flat_map(|chart| chart.series(two))
            .map(|s| s.channel)
            .collect();
        self.pyramids = channels
            .into_iter()
            .filter_map(|channel| {
                let (timeline, series) = flight.sampled(channel).filter(|(_, s)| s.has_values())?;
                Some((channel, Pyramid::new(timeline, series)))
            })
            .collect();
        self.lanes = states::lanes(flight);
        self.modes = states::modes(flight);
        self.yaw_turns = yaw_response(flight)
            .map(|yaw| yaw.turns)
            .unwrap_or_default();
        self.yaw_shown = yaw_shown(flight);
        self.scaled.clear();
        self.shown = None;
        self.span = FOLLOW_SPAN;
        self.playhead = None;
        self.width = None;
        self.seeked = None;
        self.flight = Some(flight.clone());
    }

    /// Once every panel is drawn: what the charts saw becomes what they show. A chart drawn
    /// before the hovered one learns the time a frame late, so a change asks for one more.
    pub fn end_frame(&mut self, ctx: &egui::Context) {
        if self.next_hover != self.hover || self.next_near_playhead != self.near_playhead {
            ctx.request_repaint();
        }
        // A drag ended while its chart wasn't drawn, in the viewport whose input this is: in
        // another, its chart ends it once drawn, as the button's release draws it
        let same = self.scrubbing_in == Some(ctx.viewport_id());
        if same && !ctx.input(|i| i.pointer.primary_down()) {
            self.scrubbing = None;
        }
        if let Some(playhead) = self.next_playhead.take() {
            self.playhead = Some(playhead);
        }
        if let Some(width) = self.next_width.take() {
            self.width = Some(width);
        }
        if let Some(shown) = self.next_shown.take() {
            self.shown = Some(shown);
        }
        self.hover = self.next_hover.take();
        self.near_playhead = std::mem::take(&mut self.next_near_playhead);
    }
}

#[profiling::function]
#[expect(clippy::too_many_arguments, reason = "what a chart is drawn from")]
pub fn ui(
    ui: &mut Ui,
    view: &mut ChartsView,
    id: ViewId,
    options: &mut ChartOptions,
    session: &Session,
    ground: Option<&Arc<FlightLog>>,
    units: Units,
    calls: &mut Vec<Call>,
    pane: &mut Chart,
) {
    let Some(flight) = session.flight() else {
        return;
    };
    let chart = *pane;
    view.prepare(flight, ground);
    let channels = Channels {
        flight,
        ground: ground.map(|g| &**g),
    };
    let two_packs = two_packs(flight);
    let mut series = traces(chart, options, two_packs, channels, units);
    for line in &series {
        view.ensure(line.channel, channels);
    }
    // The lines the user hid are only named above the chart, struck through
    let hidden: Vec<bool> = series
        .iter()
        .map(|s| s.drawn && options.hidden.contains(&s.channel.id()))
        .collect();
    let has_data = match chart {
        Chart::States => !view.lanes.is_empty(),
        _ => series.iter().any(|s| view.pyramid(s.channel).is_some()),
    };
    if !has_data {
        let detail = if options.lines.is_some() || chart == Chart::Lines {
            "This log has none of the chart's channels".to_owned()
        } else {
            format!("This log has no {}", lower_first(chart.title()))
        };
        widgets::placeholder(ui, Icon::Chart, chart.title(), &detail);
        return;
    }

    let area = ui.max_rect();
    let start = 0.0;
    let end = flight.end();
    let playhead = session.playhead();
    let scrubbing = view.scrubbing.is_some();
    // The values shown: under the pointer, on any chart, else at the playhead
    let hover = view.hover.filter(|_| !scrubbing);
    let grab = view.near_playhead || scrubbing;
    // The time shown follows the playhead when it plays or moves from elsewhere, and from the
    // first frame, so that playing keeps the scale: not when the charts move it, under the pointer
    let duration = (end - start).max(f64::EPSILON);
    let moved = view.playhead.is_none_or(|p| p != playhead)
        && !view.seeked.is_some_and(|t| (t - playhead).abs() < 1e-9);
    let follow = (session.is_playing() || moved) && !scrubbing;
    view.next_playhead = Some(playhead);
    let window = follow.then(|| following(playhead, view.span.min(duration), start, end));
    // The vertical lines are known once the chart is drawn, but go under its curves: their place
    // is kept here, before them
    let lines = ui.painter().add(egui::Shape::Noop);

    ui.spacing_mut().item_spacing.y = 0.0;
    if chart != Chart::States && options.legend {
        let pack = match chart {
            Chart::Cells(pack) if two_packs => Some(pack),
            _ => None,
        };
        let (chosen, toggled) = legend(ui, &series, &hidden, channels, pack);
        if let Some(pack) = chosen {
            *pane = Chart::Cells(pack);
        }
        if let Some(channel) = toggled {
            let channel = channel.id();
            if !options.hidden.remove(&channel) {
                options.hidden.insert(channel);
            }
        }
    }
    for (line, hidden) in series.iter_mut().zip(&hidden) {
        line.drawn &= !hidden;
    }
    let scaled = view.scaled.contains(&(id, chart));
    // The scale the host set, or two of them for its lines of two units: worked out each frame
    // from what the time shown has, rather than fitted by the plot
    let right_drawn = series.iter().any(|s| s.right && s.drawn);
    let given_scale = options.range.is_some() || right_drawn;
    let left_quantity = series
        .iter()
        .find(|s| !s.right)
        .map(|s| s.channel.info().quantity);
    let from_si = move |value: f64| left_quantity.map_or(value, |q| units.convert(q, value));
    let rescale: std::rc::Rc<std::cell::Cell<Option<Rescale>>> = Default::default();
    // One group per flight, so that a new flight starts unzoomed
    let group = Id::unique(("charts", Arc::as_ptr(flight)));
    let plot = Plot::new(("chart", chart, Arc::as_ptr(flight)))
        .height(ui.available_height())
        .link_axis(group, [true, false])
        .default_x_bounds(start, end)
        // The time is zoomed and moved in the plot, held within the flight
        .allow_zoom([false, false])
        .allow_scroll([false, false])
        .allow_axis_zoom_drag([false, true])
        // Up and down once the scale is the user's: it no longer holds all the values by
        // itself. Grabbing the playhead drags it rather than the scale
        .allow_drag([false, !grab && scaled])
        .allow_boxed_zoom(false)
        .show_background(false)
        .show_crosshair(false)
        .grid_color(theme::line())
        .grid_spacing(egui::Rangef::new(14.0, 120.0))
        .custom_x_axes(vec![axis(AxisHints::new_x())
            .formatter(move |mark, _| signed_clock(mark.value - start))
            // Closer than the default, for charts side by side
            .label_spacing(egui::Rangef::new(40.0, 56.0))])
        .label_formatter(|_| None);
    let plot = if given_scale {
        let mut axes = vec![axis(AxisHints::new_y())
            .label_spacing(egui::Rangef::new(14.0, 20.0))
            .min_thickness(36.0)];
        if right_drawn {
            let rescale = rescale.clone();
            axes.push(
                axis(AxisHints::new_y())
                    .placement(egui_plot::HPlacement::Right)
                    .formatter(move |mark, _| {
                        rescale.get().map_or_else(String::new, |scale| {
                            let decimals = decimals_for(scale.right.1 - scale.right.0);
                            format!("{:.*}", decimals, scale.to_right(mark.value))
                        })
                    })
                    .label_spacing(egui::Rangef::new(14.0, 20.0))
                    .min_thickness(36.0),
            );
        }
        plot.auto_bounds([false, false]).custom_y_axes(axes)
    } else if chart == Chart::States {
        // One lane per unit of the y axis, the first at the top, named above its bar: no axis
        // on the left, the bars take the whole width
        let count = view.lanes.len();
        plot.default_y_bounds(0.0, count as f64)
            .show_grid([false, false])
            .show_axes([true, false])
    } else if chart == Chart::FlightTime {
        // From none to the most of the whole flight, a minute over it: not only what the time
        // shown has, so that the scale holds still as it moves; in minutes and seconds, a line
        // every minute or five as the time shown grows
        let most = FLIGHT_TIME
            .iter()
            .filter_map(|line| flight.series(line.channel))
            .flat_map(|series| series.iter().filter(|v| v.is_finite()))
            .fold(0.0_f64, f64::max);
        let top = ((most / 60.0).floor() + 1.0) * 60.0;
        plot.auto_bounds([false, false])
            .default_y_bounds(0.0, top)
            .y_grid_spacer(egui_plot::uniform_grid_spacer(|input| {
                let span = input.bounds.1 - input.bounds.0;
                if span > 1200.0 {
                    [60.0, 300.0, 900.0]
                } else if span > 300.0 {
                    [30.0, 60.0, 300.0]
                } else {
                    [10.0, 30.0, 60.0]
                }
            }))
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .formatter(|mark, _| minutes(mark.value))
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else if chart == Chart::Motors {
        // From stopped to full, a little over it to see them reach it
        plot.auto_bounds([false, false])
            .default_y_bounds(0.0, 105.0)
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else if chart == Chart::Battery {
        plot.auto_bounds([false, false])
            .default_y_bounds(0.0, 100.0)
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else if chart == Chart::CellImbalance {
        // From none to the most of the whole flight, past the red zone: not only what the time
        // shown has, so that the scale holds still as it moves, and the zones are seen
        let most = series
            .iter()
            .filter_map(|line| flight.series(line.channel))
            .flat_map(|series| series.iter().filter(|v| v.is_finite()))
            .fold(0.0_f64, f64::max);
        let top = DEVIATION_SHOWN.max((most * 100.0).ceil() / 100.0 + 0.01);
        plot.auto_bounds([false, false])
            .default_y_bounds(0.0, top)
            // A line at each edge of the zones, a faint one every hundredth
            .y_grid_spacer(egui_plot::uniform_grid_spacer(|_| [0.01, 0.05, 0.1]))
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .formatter(|mark, _| format!("{:.2}", mark.value))
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else if chart == Chart::YawResponse {
        // 0 in the middle, the turns to the left under it and to the right over it
        plot.auto_bounds([false, false])
            .default_y_bounds(-view.yaw_shown, view.yaw_shown)
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else if chart == Chart::Obstacles {
        let length = |meters| units.convert(Quantity::Length, meters);
        plot.auto_bounds([false, false])
            .default_y_bounds(0.0, length(OBSTACLES_SHOWN))
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    } else {
        plot.auto_bounds([false, true])
            .custom_y_axes(vec![axis(AxisHints::new_y())
                .label_spacing(egui::Rangef::new(14.0, 20.0))
                .min_thickness(36.0)])
    };
    // The charts whose scale holds the values of the time shown, until the user sets it
    let fitted = !scaled
        && !given_scale
        && !matches!(
            chart,
            Chart::States
                | Chart::FlightTime
                | Chart::Battery
                | Chart::Obstacles
                | Chart::CellImbalance
                | Chart::YawResponse
        );
    let lane_count = view.lanes.len();
    let lanes_top = view
        .lanes_top
        .take_if(|(of, _)| *of == id)
        .map(|(_, top)| top);
    let response = plot.show(ui, |plot_ui| {
        // Before the time shown is set, which this would else undo
        if fitted {
            fit_values(plot_ui);
        }
        if let Some((from, to)) = time_shown(plot_ui, window, area, follow, grab, start, end) {
            plot_ui.set_plot_bounds_x(from..=to);
        }
        if chart == Chart::States {
            // As many lanes as fit at their least height, from the first one at first, scrolled
            // up and down here rather than by the plot: it would move them past the first or
            // the last before they are held back, and they would shake there
            let height = plot_ui.transform().frame().height();
            let shown = states::lanes_shown(height, lane_count);
            // Over the lanes or their scroll bar, which is over them
            let scroll = if plot_ui.response().contains_pointer() {
                plot_ui.ctx().input(|i| i.smooth_scroll_delta.y)
            } else {
                0.0
            };
            let top = lanes_top.unwrap_or(plot_ui.plot_bounds().max()[1])
                + f64::from(scroll / height.max(1.0)) * shown;
            // From the first lane, which stays at the top when they all fit
            let count = lane_count as f64;
            let top = top.clamp(shown.min(count), count);
            plot_ui.set_plot_bounds_y(top - shown..=top);
        }
        // The time shown: the one just set, where the plot still has the last frame's
        let bounds = plot_ui.plot_bounds();
        let (from, to) = window.unwrap_or((bounds.min()[0], bounds.max()[0]));
        let width = plot_ui.response().rect.width();
        let max = (width * POINTS_PER_PIXEL).max(64.0) as usize;
        // The bounds of the left scale this frame, which the plot tells from the next one on
        let mut given_left = None;
        if given_scale {
            let left = series.iter().filter(|s| s.drawn && !s.right);
            let data = extent(view, left, (from, to), max, units);
            let range = options.range.unwrap_or_default();
            let low = range.min.map(from_si).or(data.map(|d| d.0));
            let high = range.max.map(from_si).or(data.map(|d| d.1));
            let last = plot_ui.plot_bounds();
            let mut left = (last.min()[1], last.max()[1]);
            if let (false, Some(low), Some(high)) = (scaled, low, high) {
                if high > low {
                    // The plot shows them from now on, but tells the last frame's until then
                    plot_ui.set_plot_bounds_y(low..=high);
                    left = (low, high);
                    given_left = Some(left);
                }
            }
            let right = series.iter().filter(|s| s.drawn && s.right);
            rescale.set(
                extent(view, right, (from, to), max, units).map(|right| Rescale { right, left }),
            );
        }
        let bounds = plot_ui.plot_bounds();
        let rescale = rescale.get();
        let drawn_at = |line: &Trace, value: f64| {
            let value = line_value(line, units, value);
            match (line.right, rescale) {
                (true, Some(scale)) => scale.to_left(value),
                _ => value,
            }
        };
        if let Some(zones) = &options.zones {
            for zone in zones {
                let color = match zone.tone {
                    Tone::Caution => theme::warning(),
                    Tone::Danger => theme::error(),
                };
                let (low, high) = (from_si(zone.from), from_si(zone.to));
                plot_ui.polygon(
                    Polygon::new(
                        "zone",
                        PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                    )
                    .id(("given zone", low.to_bits(), high.to_bits()))
                    .fill_color(color.gamma_multiply(0.1))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
            }
        }
        let own_zones = options.zones.is_none();
        if chart == Chart::Battery && own_zones {
            // Under the critical warning red, under the low one amber, as the pilot set them
            let set = |channel| {
                flight
                    .series(battery(channel))?
                    .iter()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .last()
            };
            let critical = set(BatteryChannel::CriticalThreshold);
            let low = set(BatteryChannel::LowThreshold);
            let zones = [
                critical.map(|c| (0.0, c, theme::error())),
                low.map(|l| (critical.unwrap_or(0.0), l, theme::warning())),
            ];
            for (low, high, color) in zones.into_iter().flatten() {
                plot_ui.polygon(
                    Polygon::new(
                        "warning",
                        PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                    )
                    .id(("warning", low.to_bits()))
                    .fill_color(color.gamma_multiply(0.1))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
            }
        }
        // Past the limit of the sum of the terms, as the flight controller holds it; at full, a
        // motor can't give more
        let limit = match chart {
            Chart::Pid(axis) => flight.meta.tuning.as_ref().and_then(|tuning| match axis {
                Angle::Yaw => tuning.pid_sum_limit_yaw,
                _ => tuning.pid_sum_limit,
            }),
            Chart::Motors => Some(100.0),
            _ => None,
        };
        if let (Some(limit), true) = (limit, own_zones) {
            let both = matches!(chart, Chart::Pid(_));
            for at in [limit, -limit].into_iter().take(if both { 2 } else { 1 }) {
                plot_ui.hline(
                    egui_plot::HLine::new("limit", at)
                        .id(("limit", at.to_bits()))
                        .color(theme::error().gamma_multiply(0.6))
                        .style(DASHED)
                        .allow_hover(false),
                );
            }
        }
        if chart == Chart::Obstacles && own_zones {
            // The near and close zones, faint, under the lines
            for (low, high, close) in OBSTACLES_ZONES {
                let color = if close {
                    theme::error()
                } else {
                    theme::warning()
                };
                let (low, high) = (
                    units.convert(Quantity::Length, low),
                    units.convert(Quantity::Length, high),
                );
                plot_ui.polygon(
                    Polygon::new(
                        "zone",
                        PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                    )
                    .id(("zone", low.to_bits()))
                    .fill_color(color.gamma_multiply(0.1))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
            }
        }
        let upper = match chart {
            Chart::Vibration => {
                vibration_zones(flight).map(|zones| (zones, Quantity::Acceleration))
            }
            Chart::VibrationLevel => Some((VIBRATION_LEVEL_ZONES, Quantity::Acceleration)),
            Chart::EkfTests => Some((EKF_ZONES, Quantity::Ratio)),
            _ => None,
        };
        if let (Some(((caution, danger), quantity)), true) = (upper, own_zones) {
            // Amber, then red half as far again, or up to the highest value shown when it goes
            // past: not the chart's top, as the zones set its scale when it fits itself
            let lines = series.iter().filter(|s| s.drawn && !s.right);
            let highest = extent(view, lines, (from, to), max, units).map_or(0.0, |(_, high)| high);
            let (caution, danger) = (
                units.convert(quantity, caution),
                units.convert(quantity, danger),
            );
            let ceiling = highest.max(danger * 1.5);
            for (low, high, bad) in [(caution, danger, false), (danger, ceiling, true)] {
                let color = if bad {
                    theme::error()
                } else {
                    theme::warning()
                };
                plot_ui.polygon(
                    Polygon::new(
                        "zone",
                        PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                    )
                    .id(("upper zone", low.to_bits()))
                    .fill_color(color.gamma_multiply(0.1))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
            }
        }
        if chart == Chart::CellImbalance && own_zones {
            // The unbalanced and the badly unbalanced zones, faint, under the lines: the red
            // one up past the top of the chart, however far its scale is dragged
            let ceiling = bounds.max()[1] + bounds.height();
            let alerts::Zones {
                caution, danger, ..
            } = alerts::CELL_IMBALANCE;
            for (low, high, bad) in [(caution, danger, false), (danger, ceiling, true)] {
                let color = if bad {
                    theme::error()
                } else {
                    theme::warning()
                };
                plot_ui.polygon(
                    Polygon::new(
                        "zone",
                        PlotPoints::new(vec![[from, low], [to, low], [to, high], [from, high]]),
                    )
                    .id(("zone", low.to_bits()))
                    .fill_color(color.gamma_multiply(0.1))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
            }
        }
        if chart == Chart::YawResponse {
            // Each turn measured: a band from the stick leaving the center to the heading
            // turning, under the lines, its delay at the top
            let (low, high) = (bounds.min()[1], bounds.max()[1]);
            let shown = view
                .yaw_turns
                .iter()
                .filter(|turn| turn.t + turn.delay >= from && turn.t <= to);
            for turn in shown {
                let (start, end) = (turn.t, turn.t + turn.delay);
                plot_ui.polygon(
                    Polygon::new(
                        "turn",
                        PlotPoints::new(vec![[start, low], [end, low], [end, high], [start, high]]),
                    )
                    .id(("turn", start.to_bits()))
                    .fill_color(theme::hue(Hue::Pink).gamma_multiply(0.15))
                    .stroke(egui::Stroke::NONE)
                    .allow_hover(false),
                );
                let delay = egui::RichText::new(format!("{:.2} s", turn.delay))
                    .size(10.0)
                    .color(theme::ink_3());
                plot_ui.text(
                    egui_plot::Text::new("delay", egui_plot::PlotPoint::new(start, high), delay)
                        .id(("delay", start.to_bits()))
                        .anchor(egui::Align2::LEFT_TOP)
                        .allow_hover(false),
                );
            }
        }
        // The ground under the lines, filled down to the bottom of the chart: its scale holds
        // the ground's lowest, so that nothing is under it
        let bottom = given_left.map_or(bounds.min()[1], |(low, _)| low) as f32;
        let areas_first = series
            .iter()
            .filter(|s| s.pen == Pen::Area)
            .chain(series.iter().filter(|s| s.pen != Pen::Area));
        for line in areas_first.filter(|s| s.drawn) {
            let channel = line.channel;
            let Some(pyramid) = view.pyramid(channel) else {
                continue;
            };
            if line.right && rescale.is_none() {
                continue;
            }
            let color = match line.pen {
                Pen::Faint => line.color.gamma_multiply(0.55),
                _ => line.color,
            };
            let wraps = channel.info().wraps;
            for (part, mut points) in runs(pyramid.visible(from, to, max), wraps).enumerate() {
                for point in &mut points {
                    point[1] = drawn_at(line, point[1]);
                }
                let width = match line.pen {
                    Pen::Solid => 1.5,
                    Pen::Thin | Pen::Area | Pen::Faint => 1.0,
                };
                let mut drawn = Line::new(channel.label(), PlotPoints::new(points))
                    .id(("line", channel.id(), part))
                    .color(color)
                    .width(width)
                    // The pyramid already thins the points: egui_plot's own bands draw
                    // steep segments thinner than flat ones
                    .allow_band(false)
                    .allow_hover(false);
                if line.pen == Pen::Area {
                    drawn = drawn.fill(bottom).fill_alpha(GROUND_FILL);
                }
                plot_ui.line(drawn);
            }
        }
        if let Some(t) = hover {
            for line in series.iter().filter(|s| s.drawn) {
                let channel = line.channel;
                let Some(value) = channels.value_at(channel, t).filter(|v| v.is_finite()) else {
                    continue;
                };
                plot_ui.points(
                    Points::new(channel.label(), vec![[t, drawn_at(line, value)]])
                        .id(("hover", channel.id()))
                        .color(line.color)
                        .radius(3.5)
                        .allow_hover(false),
                );
            }
        }
    });
    let transform = response.transform;
    let frame = *transform.frame();
    // The wheel zooms the time shown, a double click shows it all: the width the charts follow
    // the playhead with from then on
    let width = transform.bounds().width();
    let expected = if follow {
        Some(view.span.min(duration))
    } else {
        view.width
    };
    // The scale dragged: the user's from then on, back to the chart's own with a double click
    let dragged_from = ui.input(|i| {
        (i.pointer.primary_down() && i.pointer.is_decidedly_dragging())
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if chart != Chart::States && dragged_from.is_some_and(|at| on_scale(at, area, frame)) {
        view.scaled.insert((id, chart));
    }
    if response.response.double_clicked() {
        view.scaled.remove(&(id, chart));
    }
    if follow && response.response.double_clicked() {
        view.span = duration;
    } else if expected.is_some_and(|w| (w - width).abs() > 1e-6 * duration) {
        view.span = width.clamp(1.0, duration);
    }
    view.next_width = Some(width);
    view.next_shown = Some((transform.bounds().min()[0], transform.bounds().max()[0]));
    let x_of = |t: f64| transform.position_from_point_x(t);
    let t_of = |x: f32| {
        transform
            .value_from_position(egui::pos2(x, frame.center().y))
            .x
    };

    // The pointer counts anywhere over the panel, values included, at the time under it
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|p| frame.x_range().contains(p.x) && ui.rect_contains_pointer(area));
    let near_playhead = pointer.is_some_and(|p| (p.x - x_of(playhead)).abs() <= GRAB_DISTANCE);
    if let Some(p) = pointer {
        view.next_hover = Some(t_of(p.x));
        // The values at that time beside the pointer, over the curves only
        if chart != Chart::States && frame.contains(p) && !scrubbing {
            let response = &response.response;
            let t = t_of(p.x);
            let time = signed_clock(t - start);
            // The mode too, whose name may not fit behind the lines
            let title = match states::mode_at(&view.modes, t).filter(|_| options.modes) {
                Some(mode) => format!("{time}  {}", mode.label),
                None => time,
            };
            values_tooltip(response, chart, &series, channels, units, t, &title);
        }
    }
    view.next_near_playhead |= near_playhead;

    let mut seek = None;
    if response.response.clicked() {
        seek = response.response.interact_pointer_pos().map(|p| t_of(p.x));
    }
    // A press on the playhead drags it until the button is released, wherever the pointer goes
    if view.near_playhead && near_playhead && ui.input(|i| i.pointer.primary_pressed()) {
        view.scrubbing = Some(id);
        view.scrubbing_in = Some(ui.ctx().viewport_id());
    }
    if view.scrubbing == Some(id) {
        let (down, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
        match (down, at) {
            (true, Some(at)) => seek = Some(t_of(at.x)),
            _ => view.scrubbing = None,
        }
    }
    if scrubbing || near_playhead {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }

    // The pointer's line, and the playhead's over it
    let line = |x: f32, stroke: Stroke| {
        frame
            .x_range()
            .contains(x)
            .then(|| egui::Shape::vline(x, frame.y_range(), stroke))
    };
    let pointer_x = pointer.map(|p| p.x).or(hover.map(x_of));
    let width = if grab || near_playhead { 2.0 } else { 1.0 };
    let shapes: Vec<egui::Shape> = [
        pointer_x
            .filter(|_| !scrubbing)
            .and_then(|x| line(x, Stroke::new(1.0, theme::ink_4()))),
        line(x_of(playhead), Stroke::new(width, theme::ink())),
        (frame.x_range().contains(x_of(playhead)))
            .then(|| widgets::playhead_head(egui::pos2(x_of(playhead), frame.top()), theme::ink())),
    ]
    .into_iter()
    .flatten()
    .collect();
    // The spans of the states go under the lines, their names over them
    let shapes = if chart == Chart::States {
        let mut all = states::fills(&view.lanes, &transform);
        all.extend(shapes);
        states::labels(&ui.painter().with_clip_rect(frame), &view.lanes, &transform);
        state_tooltip(
            &view.lanes,
            &response.response,
            pointer,
            &t_of,
            &transform,
            start,
        );
        all
    } else if options.modes && options.zones.is_none() && !chart.has_zones() {
        let mut all = states::mode_bands(ui.painter(), &view.modes, &transform);
        all.extend(shapes);
        all
    } else {
        shapes
    };
    ui.painter().set(lines, egui::Shape::Vec(shapes));
    if chart == Chart::States {
        let over = response.response.contains_pointer();
        let scrolling = over && ui.input(|i| i.smooth_scroll_delta.y != 0.0);
        let bar = response.response.id.with("lanes_scroll");
        // In the panel's margin, on its edge
        let edge = ui.clip_rect().right();
        if let Some(top) =
            states::scroll_bar(ui, bar, edge, &transform, lane_count, over, scrolling)
        {
            view.lanes_top = Some((id, top));
        }
    }

    if let Some(t) = seek {
        let t = t.clamp(start, end);
        view.seeked = Some(t);
        calls.push(Call::new("playback_seek", json!({ "t": t })));
    }
}

/// The time shown around the `playhead` while it plays: `span` long with the playhead in the
/// middle, but never past the ends of the flight
fn following(playhead: f64, span: f64, start: f64, end: f64) -> (f64, f64) {
    let from = (playhead - span / 2.0).clamp(start, (end - span).max(start));
    (from, from + span)
}

/// The value of each channel in its color at a time: the hovered one, else the playhead. The chart's name is on its tab. With the `pack` shown, the choice of the other,
/// returned once made. With several lines drawn, a click on one's name hides or shows it: the
/// channel clicked, returned. A hidden line keeps its value, struck through; the last line drawn
/// can't be hidden.
fn legend(
    ui: &mut Ui,
    series: &[Trace],
    hidden: &[bool],
    channels: Channels,
    pack: Option<u8>,
) -> (Option<u8>, Option<Channel>) {
    let mut chosen = None;
    let mut toggled = None;
    let has_values = |channel| channels.series(channel).is_some_and(|s| s.has_values());
    // The lines that can be hidden: drawn, with values, more than one
    let drawn = series
        .iter()
        .filter(|s| s.drawn && has_values(s.channel))
        .count();
    let visible = series
        .iter()
        .zip(hidden)
        .filter(|(s, hidden)| s.drawn && !**hidden && has_values(s.channel))
        .count();
    // A row of text, not of controls: as high as the text, right under the tab
    let previous = ui.spacing().interact_size.y;
    // Higher with the choice of the pack, a control
    let height = if pack.is_some() {
        PACK_CHOICE_HEIGHT
    } else {
        VALUES_HEIGHT
    };
    ui.spacing_mut().interact_size.y = height;
    ui.horizontal(|ui| {
        ui.set_height(height);
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(pack) = pack {
            chosen = pack_choice(ui, pack);
            // Apart from the values, which belong to the pack chosen
            ui.add_space(8.0);
        }
        for (line, &hidden) in series.iter().zip(hidden) {
            let channel = line.channel;
            if !has_values(channel) {
                continue;
            }
            let toggles = line.drawn && drawn > 1;
            let keyed = widgets::keyed(ui, Some(line.color), hidden, &line.name, "");
            // A hidden line can always come back; the last one shown stays
            if hidden || (toggles && visible > 1) {
                let verb = if hidden { "Show" } else { "Hide" };
                let response = ui
                    .interact(keyed.rect, keyed.id.with("toggle"), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("{verb} {}", line.name));
                if response.clicked() {
                    toggled = Some(channel);
                }
            }
        }
    });
    ui.spacing_mut().interact_size.y = previous;
    (chosen, toggled)
}

/// The choice of the pack whose cells are drawn. Returns the other once chosen.
fn pack_choice(ui: &mut Ui, shown: u8) -> Option<u8> {
    let names = PACKS.map(|(_, _, name)| name);
    let selected = PACKS
        .iter()
        .position(|(pack, ..)| *pack == shown)
        .unwrap_or(0);
    widgets::segmented_sized(ui, &names, selected, 11.0, PACK_CHOICE_HEIGHT)
        .map(|index| PACKS[index].0)
}

/// A line's value at `t` as its legend's tooltip shows it, with its unit
fn value_text(chart: Chart, line: &Trace, channels: Channels, units: Units, t: f64) -> String {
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
    format!(
        "{}{unit}",
        widgets::number(line_value(line, units, v), decimals)
    )
}

/// The values of the lines drawn at the time under the pointer, by their color and name, as
/// dashboards show them: the legend over the chart has only the names
fn values_tooltip(
    response: &egui::Response,
    chart: Chart,
    series: &[Trace],
    channels: Channels,
    units: Units,
    t: f64,
    title: &str,
) {
    let has_values = |channel| channels.series(channel).is_some_and(|s| s.has_values());
    let rows: Vec<(&Trace, String)> = (series.iter())
        .filter(|line| line.drawn && has_values(line.channel))
        .map(|line| (line, value_text(chart, line, channels, units, t)))
        .collect();
    if rows.is_empty() {
        return;
    }
    let rows: Vec<_> = (rows.into_iter())
        .map(|(line, value)| (line.color, line.name.clone(), value))
        .collect();
    widgets::values_tooltip(response, title, &rows);
}

/// The value under the pointer, with its times, on the lanes of the states
fn state_tooltip(
    lanes: &[Lane],
    response: &egui::Response,
    pointer: Option<egui::Pos2>,
    t_of: &dyn Fn(f32) -> f64,
    transform: &egui_plot::PlotTransform,
    start: f64,
) {
    let Some(p) = pointer.filter(|p| transform.frame().contains(*p)) else {
        return;
    };
    let y = transform.value_from_position(p).y;
    let Some(span) =
        states::lane_at(y, lanes.len()).and_then(|i| states::span_at(&lanes[i], t_of(p.x)))
    else {
        return;
    };
    let text = format!(
        "{}  {} – {}",
        span.label,
        signed_clock(span.from - start),
        signed_clock(span.to - start)
    );
    // At once and while the pointer moves, not after it rests as egui's tooltips do
    egui::Tooltip::for_widget(response).at_pointer().show(|ui| {
        // On one line: the tooltip keeps the width of the last text, which may be narrower
        let text = egui::RichText::new(text)
            .font(theme::mono(11.0))
            .color(theme::ink());
        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
    });
}

/// A time from the start of the log, negative before it
fn signed_clock(seconds: f64) -> String {
    if seconds < -0.5 {
        format!("-{}", clock(-seconds))
    } else {
        clock(seconds)
    }
}

/// The one dash of every dashed line over a plot, limits, references and ranges alike, as
/// `egui::Shape::dashed_line(.., 4.0, 2.5)` draws them on the maps: 4 points on, a little less off
pub(crate) const DASHED: egui_plot::LineStyle = egui_plot::LineStyle::Dashed { length: 4.0 };

/// Tick labels small and quiet, in the mono font of the values
pub(crate) fn axis(hints: AxisHints<'_>) -> AxisHints<'_> {
    hints
        .tick_label_font(theme::mono(10.0))
        .tick_label_color(theme::ink_3())
}

/// A title in a sentence: its first letter in lower case, unless it is an acronym (GPS, RTK)
fn lower_first(title: &str) -> String {
    let mut chars = title.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if !second.is_uppercase() => {
            first.to_lowercase().chain(title.chars().skip(1)).collect()
        }
        _ => title.to_owned(),
    }
}

/// The runs of known values, so that the line breaks where values are missing, and where an
/// angle that `wraps` goes round (from 359° to 0°)
fn runs(points: &[[f64; 2]], wraps: bool) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
    points
        .split(|p| p[1].is_nan())
        .filter(|run| !run.is_empty())
        .flat_map(move |run| {
            run.chunk_by(move |a, b| !wraps || (b[1] - a[1]).abs() <= 180.0)
                .map(<[_]>::to_vec)
        })
}

/// Whether a place of a chart's panel is on its scale: left of the plot's frame, beside it
fn on_scale(at: egui::Pos2, panel: egui::Rect, frame: egui::Rect) -> bool {
    (panel.left()..frame.left()).contains(&at.x) && frame.y_range().contains(at.y)
}

/// The time a chart shows this frame, moved here rather than by the plot, which would show it
/// past the start or the end of the flight for a frame before it is held back: the time
/// `window` sets when it follows the playhead, else the last frame's, zoomed by the wheel or a
/// drag of the time axis, and moved by a drag or a sideways scroll unless it follows or the
/// playhead is grabbed. `None` when the plot keeps its own.
fn time_shown(
    plot_ui: &egui_plot::PlotUi<'_>,
    window: Option<(f64, f64)>,
    panel: egui::Rect,
    follow: bool,
    grab: bool,
    start: f64,
    end: f64,
) -> Option<(f64, f64)> {
    let last = plot_ui.plot_bounds();
    let (last_from, last_to) = (last.min()[0], last.max()[0]);
    let known = last_from.is_finite() && last_to.is_finite() && last_to > last_from;
    let (mut from, mut to) = window.or(known.then_some((last_from, last_to)))?;
    let transform = plot_ui.transform();
    let frame = *transform.frame();
    let per_point = transform.dvalue_dpos()[0];
    let time_at = |x: f32| {
        transform
            .value_from_position(egui::pos2(x, frame.center().y))
            .x
    };
    let response = plot_ui.response();
    let (pointer, delta, wheel, scroll, axis_drag) = plot_ui.ctx().input(|i| {
        let dragging = i.pointer.primary_down() && i.pointer.is_decidedly_dragging();
        let axis_drag = i
            .pointer
            .press_origin()
            .filter(|at| dragging && at.y > frame.bottom() && panel.contains(*at));
        (
            i.pointer.hover_pos(),
            i.pointer.delta().x,
            i.zoom_delta_2d().x,
            i.smooth_scroll_delta.x,
            axis_drag,
        )
    });
    let mut shift = 0.0;
    let mut zoom = (1.0_f32, 0.0);
    if !follow && !grab && response.dragged_by(egui::PointerButton::Primary) {
        plot_ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        shift -= f64::from(response.drag_delta().x) * per_point;
    }
    if let Some(at) = axis_drag {
        zoom = (1.0 + (0.02 * delta).clamp(-1.0, 1.0), time_at(at.x));
    }
    if let (true, Some(at)) = (response.contains_pointer(), pointer) {
        if wheel != 1.0 {
            zoom = (zoom.0 * wheel, time_at(at.x));
        }
        if !follow {
            shift -= f64::from(scroll) * per_point;
        }
    }
    from += shift;
    to += shift;
    let (factor, center) = zoom;
    if factor != 1.0 && factor > 0.0 {
        from = center + (from - center) / f64::from(factor);
        to = center + (to - center) / f64::from(factor);
    }
    let shown = within(from, to, start, end);
    (window.is_some() || shown != (last_from, last_to)).then_some(shown)
}

/// The time from `from` to `to` moved into the flight, from `start` to `end`, and cut to it
fn within(from: f64, to: f64, start: f64, end: f64) -> (f64, f64) {
    let span = (to - from).min(end - start);
    let from = from.clamp(start, (end - span).max(start));
    (from, from + span)
}

/// Keeps a plot's scale on the values it is given. egui_plot stops fitting both axes for good
/// once the time shown is scrolled, though only the time moved: the scale then stays the one
/// of the values shown at that time, and those of another time go out of the chart. Its time
/// axis is left as it is.
fn fit_values(plot_ui: &mut egui_plot::PlotUi<'_>) {
    let fitted = plot_ui.auto_bounds();
    plot_ui.set_auto_bounds([fitted.x, true]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Pane;

    #[test]
    fn a_drag_is_on_the_scale_left_of_the_plot_beside_it() {
        let panel = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(700.0, 400.0));
        let frame = egui::Rect::from_min_max(egui::pos2(136.0, 80.0), egui::pos2(700.0, 380.0));
        assert!(on_scale(egui::pos2(118.0, 200.0), panel, frame));
        // On the plot, on the values over it, on the times under it, on the panel beside
        assert!(!on_scale(egui::pos2(300.0, 200.0), panel, frame));
        assert!(!on_scale(egui::pos2(118.0, 60.0), panel, frame));
        assert!(!on_scale(egui::pos2(118.0, 390.0), panel, frame));
        assert!(!on_scale(egui::pos2(90.0, 200.0), panel, frame));
    }

    #[test]
    fn the_scale_holds_the_values_shown_after_the_time_is_scrolled() {
        let ctx = egui::Context::default();
        // A frame of a chart as ours, with values from `low` up, and its scale
        let frame = |events: Vec<egui::Event>, low: f64| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut scale = (0.0, 0.0);
            let mut output = ctx.run_ui(input, |ui| {
                let response = Plot::new("chart")
                    .auto_bounds([false, true])
                    .default_x_bounds(0.0, 10.0)
                    .allow_zoom([true, false])
                    .allow_scroll([true, false])
                    .allow_drag([true, false])
                    .show(ui, |plot_ui| {
                        fit_values(plot_ui);
                        let points = vec![[0.0, low], [10.0, low + 1.0]];
                        plot_ui.line(Line::new("line", PlotPoints::new(points)));
                    });
                let bounds = response.transform.bounds();
                scale = (bounds.min()[1], bounds.max()[1]);
            });
            output.textures_delta.clear();
            scale
        };
        let holds = |scale: (f64, f64), low: f64| scale.0 <= low && scale.1 >= low + 1.0;
        assert!(holds(
            frame(
                vec![egui::Event::PointerMoved(egui::pos2(300.0, 200.0))],
                0.0
            ),
            0.0
        ));
        // The time scrolled, over the chart
        let scroll = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(40.0, 0.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        };
        frame(vec![scroll], 0.0);
        for _ in 0..5 {
            frame(vec![], 0.0);
        }
        // Other values later, as the playhead takes the time shown elsewhere
        let scale = frame(vec![], 20.0);
        assert!(holds(scale, 20.0), "{scale:?}");
    }

    #[test]
    fn following_keeps_the_playhead_in_the_middle_but_the_flight_in_view() {
        assert_eq!(following(100.0, 60.0, 0.0, 600.0), (70.0, 130.0));
        assert_eq!(following(10.0, 60.0, 0.0, 600.0), (0.0, 60.0));
        assert_eq!(following(590.0, 60.0, 0.0, 600.0), (540.0, 600.0));
        assert_eq!(following(20.0, 60.0, 0.0, 40.0), (0.0, 60.0));
    }

    #[test]
    fn the_time_shown_stays_within_the_flight() {
        assert_eq!(within(100.0, 160.0, 0.0, 600.0), (100.0, 160.0));
        assert_eq!(within(-20.0, 40.0, 0.0, 600.0), (0.0, 60.0));
        assert_eq!(within(580.0, 640.0, 0.0, 600.0), (540.0, 600.0));
        assert_eq!(within(-100.0, 900.0, 0.0, 600.0), (0.0, 600.0));
    }

    #[test]
    fn lines_break_at_gaps_and_where_angles_go_round() {
        let nan = f64::NAN;
        let points = [
            [0.0, 350.0],
            [1.0, 355.0],
            [2.0, 2.0],
            [3.0, nan],
            [4.0, 5.0],
        ];
        assert_eq!(runs(&points, true).count(), 3);
        assert_eq!(runs(&points, false).count(), 2);
    }

    #[test]
    fn titles_in_sentences_keep_acronyms() {
        assert_eq!(lower_first("Pitch, roll, yaw"), "pitch, roll, yaw");
        assert_eq!(lower_first("GPS"), "GPS");
        assert_eq!(lower_first("RTK precision"), "RTK precision");
    }

    #[test]
    fn every_line_chart_has_lines_and_an_id() {
        for chart in Chart::LINES {
            assert!(!chart.series(false).is_empty(), "{chart:?}");
            assert!(!chart.series(true).is_empty(), "{chart:?}");
        }
    }

    #[test]
    fn a_hosts_lines_take_a_scale_per_unit_the_third_only_named() {
        let flight = FlightLog::new(dronerefly_model::FlightData::default());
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
    fn the_right_scale_is_drawn_over_the_left_one_and_read_back() {
        let scale = Rescale {
            right: (70.0, 90.0),
            left: (0.0, 10.0),
        };
        assert_eq!(scale.to_left(80.0), 5.0);
        assert_eq!(scale.to_right(scale.to_left(73.0)), 73.0);
        assert_eq!((decimals_for(20.0), decimals_for(0.3)), (0, 2));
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
        assert_eq!(
            Pane::from("chart_cell_imbalance".to_owned()),
            Pane::Chart(Chart::CellImbalance)
        );
    }

    #[test]
    fn the_cells_of_each_pack_are_saved_apart() {
        assert_eq!(Chart::Cells(1).id(), "cells");
        assert_eq!(Chart::Cells(2).id(), "cells_2");
    }
}
