//! What a flight records, named in words that apply to any drone: the log formats map their own
//! fields to these channels.

use serde::{Deserialize, Serialize};

pub use custom::{CustomChannel, CustomError};

mod custom;
mod ids;

/// A value recorded over a flight
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[non_exhaustive]
pub enum Channel {
    // Position
    /// Degrees, NaN without position
    Latitude,
    /// Degrees, NaN without position
    Longitude,
    /// Meters above the takeoff point
    HeightAboveTakeoff,
    /// Meters above sea level
    AltitudeMsl,
    /// Meters above the ground measured by the downward sensors, NaN out of their range
    HeightAboveGroundMeasured,

    // Motion
    /// Meters per second along an axis
    Velocity(Axis),
    /// Meters per second over the ground
    HorizontalSpeed,
    /// Meters per second, positive up
    VerticalSpeed,
    /// Degrees clockwise from north, NaN when the aircraft doesn't move
    DirectionOfTravel,
    /// Degrees per second the aircraft turns about its own axes, as the gyro measures it
    /// filtered: roll right, pitch nose up, yaw clockwise positive
    Rate(Angle),

    // Attitude
    /// Degrees, yaw clockwise from north in 0–360
    Attitude(Angle),
    /// Degrees, yaw clockwise from north in 0–360
    Gimbal(Angle),

    // Home
    /// Degrees, NaN until the home point is recorded; it can move during a flight
    HomeLatitude,
    /// Degrees, NaN until the home point is recorded
    HomeLongitude,
    /// Meters, horizontal
    DistanceToHome,
    /// Meters, horizontal, since the start of the log
    DistanceTraveled,
    /// Meters above the home point the aircraft climbs to before it returns, as set
    ReturnHomeHeight,
    /// Meters above takeoff the aircraft may not fly over, as set
    HeightLimit,

    // Pilot
    /// Degrees, where the app's device is, NaN without position
    PilotLatitude,
    /// Degrees, NaN without position
    PilotLongitude,

    // Batteries
    Battery(BatteryId, BatteryChannel),

    // Remote
    /// From -1 to 1
    Stick(Stick),
    /// Percent
    Signal(Link),

    // Navigation
    GnssSatellites,
    /// From 0 (no position) to 5
    GnssSignalLevel,
    /// Meters, how far off the GNSS thinks its position may be, horizontally
    GnssHorizontalAccuracy,
    /// Meters, how far off it thinks its altitude may be
    GnssVerticalAccuracy,
    /// Percent, how much the GNSS receiver finds its signals jammed
    GnssJamming,
    Rtk(RtkChannel),

    // Environment
    /// Meters per second through the air, calibrated: what the wings feel
    Airspeed,
    /// Meters per second
    WindSpeed,
    /// Degrees clockwise from north, where the wind comes from
    WindDirection,

    // Obstacles
    /// Meters to the nearest obstacle, NaN out of range
    Obstacle(Direction),
    /// The aircraft around themselves, each with its position: see [`crate::Traffic`]
    Traffic,
    /// What happened at instants: see [`crate::Event`]
    Events,
    /// The images the log holds: see [`crate::Media`]
    Media,

    // Tuning
    /// Degrees the autopilot asks for, as those of [`Channel::Attitude`], which follow it
    AttitudeSetpoint(Angle),
    /// Degrees, where the autopilot asks the aircraft to be: [`Channel::Latitude`] follows it
    LatitudeSetpoint,
    /// Degrees, with [`Channel::LatitudeSetpoint`]
    LongitudeSetpoint,
    /// Meters per second over the ground the autopilot asks for: [`Channel::Velocity`] follows it
    VelocitySetpoint(Axis),
    /// Degrees per second the flight controller asks for, in the axes of [`Channel::Rate`]
    RateSetpoint(Angle),
    /// Degrees per second of the gyro before its filters, in the axes of [`Channel::Rate`]
    RateUnfiltered(Angle),
    /// Percent of the full output, a term of the PID controller of an axis
    Pid(Term, Angle),
    /// Percent of the full output, the terms of an axis added up, before the controller holds
    /// their sum within its limit
    PidSum(Angle),
    /// A motor, numbered from 1
    Motor(u8, MotorChannel),
    /// From -1 to 1, what a servo is asked for, numbered from 1
    Servo(u8),
    /// Meters per second squared as the accelerometer measures them: 9.81 up at rest
    Acceleration(BodyAxis),
    /// Meters above takeoff the autopilot holds the aircraft at: [`Channel::HeightAboveTakeoff`]
    /// follows it
    HeightSetpoint,
    /// Meters per second up the autopilot asks for: [`Channel::VerticalSpeed`] follows it
    VerticalSpeedSetpoint,
    /// Percent of the full throttle the autopilot gives the motors, all of them together
    ThrottleOutput,
    /// Percent of the full throttle that holds the aircraft in the air, as the autopilot learns it
    HoverThrottle,
    /// Percent of the full throttle the autopilot allows, under 100 when it holds the battery's
    /// current or voltage
    ThrottleLimit,

    // Sensors
    /// Meters per second squared, how much the accelerometer shakes along an axis of the
    /// aircraft: its vibration
    Vibration(BodyAxis),
    /// Meters per second squared, how much the accelerometer changes from one measure to the
    /// next, all axes together, as the autopilot follows it: what its own limits are of
    VibrationLevel,
    /// How many times the accelerometer measured past its range since the start: each one a
    /// shake it couldn't tell
    Clipping,
    /// How far a sensor is from what the autopilot's estimator expects, 1 at the limit past
    /// which it is rejected
    EkfTestRatio(EkfTest),
    /// Milligauss, the strength of the magnetic field the compass measures: the earth's alone
    /// stays even
    MagneticField,

    // States
    FlightMode,
    ReturnHomeStatus,
    MotorsOn,
    OnGround,
    GimbalMode,
    /// Whether the camera records a video
    CameraRecording,
    RemoteModeSwitch,
    PositionSource,
    RtkSolution,
    /// Why the aircraft doesn't use its GNSS position, off while it does
    GnssUnused,
    /// Why the motors failed to start, off while they didn't
    MotorStartFailure,
    /// Why the motors failed, off while they didn't
    MotorFailure,
    /// What is wrong with the camera's storage, off while it is sound
    CameraStorageState,
    /// What the aircraft does when it loses the remote, as set
    SignalLostAction,
    Flag(Flag),
    /// On the ground, in flight or returning home: always computed, see [`crate::Phase`]
    Phase,

    /// Computed from other channels when the model is built
    Derived(Derived),

    /// A channel this version doesn't know, as the file it comes from describes it
    Custom(&'static CustomChannel),
}

/// A sensor the autopilot's estimator checks against what it expects
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum EkfTest {
    Velocity,
    Position,
    Height,
    Compass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Axis {
    North,
    East,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
pub enum Angle {
    Pitch,
    Roll,
    Yaw,
}

/// The whole battery, or one of the packs of a drone with two
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BatteryId {
    #[default]
    Total,
    Pack(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum BatteryChannel {
    /// Percent
    ChargeLevel,
    /// Volts
    Voltage,
    /// Amperes, positive when discharging
    Current,
    /// Degrees Celsius
    Temperature,
    /// Milliampere-hours left
    RemainingCapacity,
    /// Volts of a cell, from 1
    CellVoltage(u8),
    /// Volts between the highest and the lowest cell
    CellImbalance,
    /// Seconds of flight left, as the aircraft estimates them
    RemainingFlightTime,
    /// Seconds the aircraft needs to return home
    ReturnTime,
    /// Percent of charge the aircraft needs to return home
    ReturnCharge,
    /// Percent of charge the aircraft needs to land where it is
    LandCharge,
    /// Seconds the aircraft needs to land where it is
    LandTime,
    /// Percent of charge of the low battery warning, as the pilot set it
    LowThreshold,
    /// Percent of charge of the critical battery warning, as the pilot set it
    CriticalThreshold,
}

/// The sticks, named after what they do in the usual mode 2
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Stick {
    /// Right stick in mode 2, horizontal
    Roll,
    /// Right stick in mode 2, vertical
    Pitch,
    /// Left stick in mode 2, vertical
    Throttle,
    /// Left stick in mode 2, horizontal
    Yaw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Link {
    /// From the remote to the aircraft
    Uplink,
    /// From the aircraft to the remote
    Downlink,
    /// Of a log that gives one strength, without telling which way
    Overall,
}

/// A term of a PID controller
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Term {
    /// Proportional to the error
    P,
    /// Of the error over time
    I,
    /// Of the change of the measure
    D,
    /// Feedforward: of the change of the setpoint
    F,
    /// Of the setpoint itself, on flying wings
    S,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum MotorChannel {
    /// Percent, from 0 to 100: what the motor is asked for
    Output,
    /// Revolutions per minute
    Rpm,
}

/// The aircraft's own axes
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum BodyAxis {
    Front,
    Right,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum RtkChannel {
    /// Meters, standard deviation
    LatitudeDeviation,
    /// Meters, standard deviation
    LongitudeDeviation,
    /// Meters, standard deviation
    AltitudeDeviation,
    Satellites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Direction {
    Front,
    Back,
    Left,
    Right,
    Up,
    Down,
}

/// Conditions the aircraft reports as on or off
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Flag {
    CompassError,
    Vibrating,
    OutOfLimit,
    MotorBlocked,
    InsufficientThrust,
    LowBattery,
    CriticalBattery,
    AvoidingObstacle,
    ObstacleBraking,
    NearDistanceLimit,
    NearHeightLimit,
    AtDistanceLimit,
    AscentLimited,
    LandingConfirmation,
    AccelerometerOverRange,
    BarometerFailure,
    PropellerFellOff,
    GimbalStuck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Derived {
    /// Meters per second, horizontal and vertical
    Speed3d,
    /// Watts drawn from the battery
    BatteryPower,
    /// Watt-hours drawn since the start of the log
    BatteryEnergyUsed,
    /// Meters above the ground under the aircraft, from elevation data out of the log
    HeightAboveGround,
    /// Meters of the ground under the aircraft above the ground at the takeoff, from elevation
    /// data out of the log
    GroundHeight,
    /// Meters, horizontal, from where it took off, in the logs that don't tell the distance to home
    DistanceToTakeoff,
    /// Meters, horizontal, from the pilot's device
    DistanceToPilot,
    /// Meters per second over the ground the autopilot asks for
    HorizontalSpeedSetpoint,
    /// Meters, horizontal, from where the autopilot asks the aircraft to be
    PositionError,
}

/// A name of the code in words: `CompassError` is "Compass error"
fn words(name: &str) -> String {
    let mut words = String::new();
    for (index, letter) in name.chars().enumerate() {
        if letter.is_uppercase() && index > 0 {
            words.push(' ');
            words.extend(letter.to_lowercase());
        } else {
            words.push(letter);
        }
    }
    words
}

/// What a channel measures, to show it in the user's units
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    /// Degrees of latitude or longitude
    Coordinate,
    /// Meters
    Length,
    /// Meters per second
    Speed,
    /// Degrees
    Angle,
    /// Degrees per second
    AngularSpeed,
    /// Revolutions per minute
    RotationSpeed,
    /// Meters per second squared
    Acceleration,
    /// Volts
    Voltage,
    /// Amperes
    Current,
    /// Degrees Celsius
    Temperature,
    /// Milligauss
    MagneticField,
    /// Milliampere-hours
    Charge,
    /// Watts
    Power,
    /// Watt-hours
    Energy,
    /// Seconds
    Duration,
    Percent,
    /// A part of a whole, 1 for all of it, negative the other way: without unit
    Ratio,
    Count,
    /// A value from a list: flight mode, status
    State,
    /// Records with fields of their own: the aircraft around
    Records,
    /// A measure of a later version: the channel tells its unit
    #[serde(other)]
    Other,
}

impl Quantity {
    /// The unit values are stored in
    pub fn unit(self) -> &'static str {
        match self {
            Quantity::Coordinate | Quantity::Angle => "°",
            Quantity::Length => "m",
            Quantity::Speed => "m/s",
            Quantity::AngularSpeed => "°/s",
            Quantity::RotationSpeed => "rpm",
            Quantity::Acceleration => "m/s²",
            Quantity::Voltage => "V",
            Quantity::Current => "A",
            Quantity::Temperature => "°C",
            Quantity::MagneticField => "mG",
            Quantity::Charge => "mAh",
            Quantity::Power => "W",
            Quantity::Energy => "Wh",
            Quantity::Duration => "s",
            Quantity::Percent => "%",
            Quantity::Ratio
            | Quantity::Count
            | Quantity::State
            | Quantity::Records
            | Quantity::Other => "",
        }
    }

    /// What an event's value measures, from its unit in a file
    pub fn from_unit(unit: &str) -> Quantity {
        const MEASURES: [Quantity; 15] = [
            Quantity::Length,
            Quantity::Speed,
            Quantity::Angle,
            Quantity::AngularSpeed,
            Quantity::RotationSpeed,
            Quantity::Acceleration,
            Quantity::Voltage,
            Quantity::Current,
            Quantity::Temperature,
            Quantity::MagneticField,
            Quantity::Charge,
            Quantity::Power,
            Quantity::Energy,
            Quantity::Duration,
            Quantity::Percent,
        ];
        let known = MEASURES
            .into_iter()
            .find(|quantity| quantity.unit() == unit);
        known.unwrap_or(if unit.is_empty() {
            Quantity::Count
        } else {
            Quantity::Other
        })
    }
}

/// How a channel is stored and read
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// One value per record of its stream, interpolated between records
    Sampled,
    /// A value that holds until the next change
    State,
    /// Any number of records at a time, each with several fields, at times of their own: see
    /// [`crate::Records`]
    Records,
}

/// How to show and read a channel
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelInfo {
    pub quantity: Quantity,
    /// The unit values are stored in
    pub unit: &'static str,
    pub kind: ChannelKind,
    /// Decimals shown
    pub precision: u8,
    /// An angle that wraps at 360°: interpolated the short way round
    pub wraps: bool,
}

impl Channel {
    pub fn info(&self) -> ChannelInfo {
        use Channel::*;
        let (quantity, precision) = match self {
            Latitude | Longitude | HomeLatitude | HomeLongitude | PilotLatitude
            | PilotLongitude | LatitudeSetpoint | LongitudeSetpoint => (Quantity::Coordinate, 7),
            HeightAboveTakeoff
            | AltitudeMsl
            | HeightAboveGroundMeasured
            | DistanceToHome
            | DistanceTraveled => (Quantity::Length, 1),
            ReturnHomeHeight | HeightLimit => (Quantity::Length, 0),
            Velocity(_) | VelocitySetpoint(_) | HorizontalSpeed | VerticalSpeed | WindSpeed
            | Airspeed => (Quantity::Speed, 1),
            GnssHorizontalAccuracy | GnssVerticalAccuracy => (Quantity::Length, 2),
            GnssJamming => (Quantity::Percent, 0),
            DirectionOfTravel | Attitude(_) | Gimbal(_) | AttitudeSetpoint(_) => {
                (Quantity::Angle, 1)
            }
            WindDirection => (Quantity::Angle, 0),
            Battery(_, channel) => match channel {
                BatteryChannel::ChargeLevel => (Quantity::Percent, 0),
                BatteryChannel::Voltage => (Quantity::Voltage, 2),
                BatteryChannel::CellVoltage(_) | BatteryChannel::CellImbalance => {
                    (Quantity::Voltage, 3)
                }
                BatteryChannel::Current => (Quantity::Current, 1),
                BatteryChannel::Temperature => (Quantity::Temperature, 1),
                BatteryChannel::RemainingCapacity => (Quantity::Charge, 0),
                BatteryChannel::RemainingFlightTime
                | BatteryChannel::ReturnTime
                | BatteryChannel::LandTime => (Quantity::Duration, 0),
                BatteryChannel::ReturnCharge
                | BatteryChannel::LandCharge
                | BatteryChannel::LowThreshold
                | BatteryChannel::CriticalThreshold => (Quantity::Percent, 0),
            },
            Stick(_) => (Quantity::Ratio, 2),
            Signal(_) => (Quantity::Percent, 0),
            GnssSatellites | GnssSignalLevel => (Quantity::Count, 0),
            Rtk(RtkChannel::Satellites) => (Quantity::Count, 0),
            Rtk(_) => (Quantity::Length, 3),
            Obstacle(_) => (Quantity::Length, 1),
            Derived(self::Derived::Speed3d | self::Derived::HorizontalSpeedSetpoint) => {
                (Quantity::Speed, 1)
            }
            Derived(self::Derived::BatteryPower) => (Quantity::Power, 0),
            Derived(self::Derived::BatteryEnergyUsed) => (Quantity::Energy, 2),
            Rate(_) | RateSetpoint(_) | RateUnfiltered(_) => (Quantity::AngularSpeed, 1),
            Pid(..) | PidSum(_) => (Quantity::Percent, 1),
            Motor(_, MotorChannel::Output) => (Quantity::Percent, 1),
            Motor(_, MotorChannel::Rpm) => (Quantity::RotationSpeed, 0),
            Servo(_) => (Quantity::Ratio, 2),
            Acceleration(_) => (Quantity::Acceleration, 2),
            Vibration(_) | VibrationLevel => (Quantity::Acceleration, 1),
            Clipping => (Quantity::Count, 0),
            EkfTestRatio(_) => (Quantity::Ratio, 0),
            MagneticField => (Quantity::MagneticField, 0),
            HeightSetpoint => (Quantity::Length, 1),
            VerticalSpeedSetpoint => (Quantity::Speed, 1),
            ThrottleOutput | HoverThrottle | ThrottleLimit => (Quantity::Percent, 0),
            Derived(
                self::Derived::HeightAboveGround
                | self::Derived::GroundHeight
                | self::Derived::DistanceToTakeoff
                | self::Derived::DistanceToPilot
                | self::Derived::PositionError,
            ) => (Quantity::Length, 1),
            FlightMode | ReturnHomeStatus | MotorsOn | OnGround | GimbalMode | CameraRecording
            | RemoteModeSwitch | PositionSource | RtkSolution | GnssUnused | MotorStartFailure
            | MotorFailure | CameraStorageState | SignalLostAction | Flag(_) | Phase => {
                (Quantity::State, 0)
            }
            Traffic | Events | Media => (Quantity::Records, 0),
            Custom(channel) => match channel.kind() {
                ChannelKind::Sampled => (Quantity::Other, 2),
                ChannelKind::State => (Quantity::State, 0),
                ChannelKind::Records => (Quantity::Records, 0),
            },
        };
        let unit = match self {
            Custom(channel) => channel.unit(),
            _ => quantity.unit(),
        };
        let kind = match quantity {
            Quantity::State => ChannelKind::State,
            Quantity::Records => ChannelKind::Records,
            _ => ChannelKind::Sampled,
        };
        let wraps = matches!(
            self,
            DirectionOfTravel
                | WindDirection
                | Attitude(self::Angle::Yaw | self::Angle::Roll)
                | Gimbal(self::Angle::Yaw | self::Angle::Roll)
                | AttitudeSetpoint(self::Angle::Yaw | self::Angle::Roll)
        );
        ChannelInfo {
            quantity,
            unit,
            kind,
            precision,
            wraps,
        }
    }

    /// Name shown to people, without the unit
    pub fn label(&self) -> String {
        use Channel::*;
        match self {
            Latitude => "Latitude".into(),
            Longitude => "Longitude".into(),
            HeightAboveTakeoff => "Height above takeoff".into(),
            AltitudeMsl => "Altitude".into(),
            HeightAboveGroundMeasured => "Measured height above ground".into(),
            Velocity(Axis::North) => "Velocity north".into(),
            Velocity(Axis::East) => "Velocity east".into(),
            HorizontalSpeed => "Horizontal speed".into(),
            VerticalSpeed => "Vertical speed".into(),
            DirectionOfTravel => "Direction of travel".into(),
            Attitude(angle) => format!("{angle:?}"),
            Gimbal(angle) => format!("Gimbal {}", format!("{angle:?}").to_lowercase()),
            HomeLatitude => "Home latitude".into(),
            HomeLongitude => "Home longitude".into(),
            DistanceToHome => "Distance to home".into(),
            DistanceTraveled => "Distance traveled".into(),
            ReturnHomeHeight => "Return home height".into(),
            HeightLimit => "Height limit".into(),
            PilotLatitude => "Pilot latitude".into(),
            PilotLongitude => "Pilot longitude".into(),
            Battery(id, channel) => {
                let channel = match channel {
                    BatteryChannel::ChargeLevel => "charge level".into(),
                    BatteryChannel::Voltage => "voltage".into(),
                    BatteryChannel::Current => "current".into(),
                    BatteryChannel::Temperature => "temperature".into(),
                    BatteryChannel::RemainingCapacity => "remaining capacity".into(),
                    BatteryChannel::CellVoltage(cell) => format!("cell {cell} voltage"),
                    BatteryChannel::CellImbalance => "cell imbalance".into(),
                    BatteryChannel::RemainingFlightTime => "remaining flight time".into(),
                    BatteryChannel::ReturnTime => "time to return home".into(),
                    BatteryChannel::ReturnCharge => "charge to return home".into(),
                    BatteryChannel::LandCharge => "charge to land".into(),
                    BatteryChannel::LandTime => "time to land".into(),
                    BatteryChannel::LowThreshold => "low threshold".into(),
                    BatteryChannel::CriticalThreshold => "critical threshold".into(),
                };
                match id {
                    BatteryId::Total => format!("Battery {channel}"),
                    BatteryId::Pack(pack) => format!("Battery {pack} {channel}"),
                }
            }
            Stick(stick) => format!("{stick:?} stick"),
            Signal(Link::Uplink) => "Uplink signal".into(),
            Signal(Link::Downlink) => "Downlink signal".into(),
            Signal(Link::Overall) => "Signal".into(),
            GnssSatellites => "Satellites".into(),
            GnssSignalLevel => "GPS signal level".into(),
            Rtk(RtkChannel::LatitudeDeviation) => "RTK latitude deviation".into(),
            Rtk(RtkChannel::LongitudeDeviation) => "RTK longitude deviation".into(),
            Rtk(RtkChannel::AltitudeDeviation) => "RTK altitude deviation".into(),
            Rtk(RtkChannel::Satellites) => "RTK satellites".into(),
            WindSpeed => "Wind speed".into(),
            Traffic => "Traffic".into(),
            Events => "Events".into(),
            Media => "Images".into(),
            Obstacle(direction) => format!("Obstacle {}", format!("{direction:?}").to_lowercase()),
            FlightMode => "Flight mode".into(),
            ReturnHomeStatus => "Return home status".into(),
            MotorsOn => "Motors on".into(),
            OnGround => "On ground".into(),
            GimbalMode => "Gimbal mode".into(),
            CameraRecording => "Camera recording".into(),
            RemoteModeSwitch => "Mode switch".into(),
            PositionSource => "Position source".into(),
            RtkSolution => "RTK solution".into(),
            WindDirection => "Wind direction".into(),
            GnssUnused => "GPS not used".into(),
            MotorStartFailure => "Motor start failure".into(),
            MotorFailure => "Motor failure".into(),
            CameraStorageState => "Camera storage".into(),
            SignalLostAction => "Signal lost action".into(),
            Flag(flag) => words(&format!("{flag:?}")),
            Phase => "Phase".into(),
            Derived(self::Derived::Speed3d) => "3D speed".into(),
            Derived(self::Derived::BatteryPower) => "Battery power".into(),
            Derived(self::Derived::BatteryEnergyUsed) => "Battery energy used".into(),
            Derived(self::Derived::HeightAboveGround) => "Height above ground".into(),
            Derived(self::Derived::GroundHeight) => "Ground height above takeoff".into(),
            Derived(self::Derived::DistanceToTakeoff) => "Distance to takeoff".into(),
            Derived(self::Derived::DistanceToPilot) => "Distance to pilot".into(),
            Rate(angle) => format!("{angle:?} rate"),
            LatitudeSetpoint => "Latitude setpoint".into(),
            LongitudeSetpoint => "Longitude setpoint".into(),
            VelocitySetpoint(self::Axis::North) => "North speed setpoint".into(),
            VelocitySetpoint(self::Axis::East) => "East speed setpoint".into(),
            GnssHorizontalAccuracy => "GPS horizontal accuracy".into(),
            GnssVerticalAccuracy => "GPS vertical accuracy".into(),
            GnssJamming => "GPS jamming".into(),
            Airspeed => "Airspeed".into(),
            Derived(self::Derived::HorizontalSpeedSetpoint) => "Horizontal speed setpoint".into(),
            Derived(self::Derived::PositionError) => "Position error".into(),
            AttitudeSetpoint(angle) => format!("{angle:?} setpoint"),
            RateSetpoint(angle) => format!("{angle:?} rate setpoint"),
            RateUnfiltered(angle) => format!("{angle:?} rate unfiltered"),
            Pid(term, angle) => {
                let term = match term {
                    Term::P => "P term",
                    Term::I => "I term",
                    Term::D => "D term",
                    Term::F => "feedforward",
                    Term::S => "S term",
                };
                format!("{angle:?} {term}")
            }
            PidSum(angle) => format!("{angle:?} PID sum"),
            Motor(motor, MotorChannel::Output) => format!("Motor {motor} output"),
            Motor(motor, MotorChannel::Rpm) => format!("Motor {motor} speed"),
            Servo(servo) => format!("Servo {servo}"),
            Acceleration(axis) => format!("Acceleration {}", format!("{axis:?}").to_lowercase()),
            Vibration(axis) => format!("Vibration {}", format!("{axis:?}").to_lowercase()),
            VibrationLevel => "Vibration level".into(),
            Clipping => "Accelerometer clipping".into(),
            EkfTestRatio(test) => format!("EKF {} test ratio", format!("{test:?}").to_lowercase()),
            MagneticField => "Magnetic field".into(),
            HeightSetpoint => "Height setpoint".into(),
            VerticalSpeedSetpoint => "Vertical speed setpoint".into(),
            ThrottleOutput => "Throttle output".into(),
            HoverThrottle => "Hover throttle".into(),
            ThrottleLimit => "Throttle limit".into(),
            Custom(channel) => channel.label().into(),
        }
    }

    /// What it is, in a sentence for people: what its name leaves out
    pub fn description(&self) -> &'static str {
        use Channel::*;
        match self {
            Latitude | Longitude => {
                "Where the aircraft is, from its GPS; empty without a position."
            }
            HeightAboveTakeoff => "How high the aircraft is above the point it took off from.",
            AltitudeMsl => "How high the aircraft is above sea level.",
            HeightAboveGroundMeasured => {
                "The height above the ground measured by the downward sensors; empty out of their \
                 range."
            }
            Velocity(Axis::North) => "The speed toward the north, negative toward the south.",
            Velocity(Axis::East) => "The speed toward the east, negative toward the west.",
            HorizontalSpeed => "The speed over the ground.",
            VerticalSpeed => "The speed up, negative down.",
            DirectionOfTravel => {
                "Where the aircraft heads over the ground, clockwise from north; empty when it \
                 doesn't move."
            }
            Attitude(self::Angle::Pitch) => "The aircraft's nose up, negative down.",
            Attitude(self::Angle::Roll) => "The aircraft leaning right, negative left.",
            Attitude(self::Angle::Yaw) => "Where the aircraft's nose points, clockwise from north.",
            Gimbal(self::Angle::Pitch) => "The camera tilted up, negative down.",
            Gimbal(self::Angle::Roll) => "The camera leaning right, negative left.",
            Gimbal(self::Angle::Yaw) => "Where the camera points, clockwise from north.",
            HomeLatitude | HomeLongitude => {
                "The home point the aircraft returns to; it can move during a flight."
            }
            DistanceToHome => "How far the aircraft is from the home point, horizontally.",
            DistanceTraveled => "How far the aircraft flew since the start of the log.",
            ReturnHomeHeight => {
                "The height above the home point the aircraft climbs to before it returns, as set."
            }
            HeightLimit => "The height above takeoff the aircraft may not fly over, as set.",
            PilotLatitude | PilotLongitude => {
                "Where the device of the app that flew the aircraft is, from its own GPS."
            }
            Battery(_, channel) => match channel {
                BatteryChannel::ChargeLevel => "The charge left, as the battery reports it.",
                BatteryChannel::Voltage => "The voltage of the whole battery.",
                BatteryChannel::Current => "The current drawn, positive when discharging.",
                BatteryChannel::Temperature => "The battery's temperature.",
                BatteryChannel::RemainingCapacity => "The capacity left, in milliampere-hours.",
                BatteryChannel::CellVoltage(_) => "The voltage of one cell of the battery.",
                BatteryChannel::CellImbalance => {
                    "The voltage between the highest and the lowest cell: a high one means an \
                     unbalanced battery."
                }
                BatteryChannel::RemainingFlightTime => {
                    "The flight time left, as the aircraft estimates it."
                }
                BatteryChannel::ReturnTime => "The time the aircraft needs to return home.",
                BatteryChannel::ReturnCharge => "The charge the aircraft needs to return home.",
                BatteryChannel::LandCharge => "The charge the aircraft needs to land where it is.",
                BatteryChannel::LandTime => "The time the aircraft needs to land where it is.",
                BatteryChannel::LowThreshold => "The charge under which the aircraft warns of a low battery, as set.",
                BatteryChannel::CriticalThreshold => {
                    "The charge of the critical battery warning, as set."
                }
            },
            Stick(self::Stick::Roll) => "The stick that rolls the aircraft, the right one in mode 2: right positive.",
            Stick(self::Stick::Pitch) => "The stick that pitches the aircraft, the right one in mode 2: forward positive.",
            Stick(self::Stick::Throttle) => "The stick that makes the aircraft climb, the left one in mode 2: up positive.",
            Stick(self::Stick::Yaw) => "The stick that turns the aircraft, the left one in mode 2: right positive.",
            Signal(Link::Uplink) => "The strength of the signal from the remote to the aircraft.",
            Signal(Link::Downlink) => "The strength of the signal from the aircraft to the remote.",
            Signal(Link::Overall) => {
                "The strength of the signal between the remote and the aircraft, when the log gives \
                 one."
            }
            GnssSatellites => "The satellites the aircraft's GPS uses.",
            GnssSignalLevel => "How good the GPS signal is, from 0 (none) to 5: the bars the apps show.",
            Rtk(RtkChannel::Satellites) => "The satellites the RTK module uses.",
            Rtk(_) => "How precise the RTK position is: its standard deviation.",
            WindSpeed => "The wind's speed, as the aircraft estimates it.",
            WindDirection => "Where the wind comes from, clockwise from north.",
            Traffic => "The aircraft the drone receives around it, each with its position, its height and its heading.",
            Events => "What happened at an instant: a photo, a message of the app, a takeoff…",
            Media => "The images the log holds: what the pilot saw on the screen, kept by the app.",
            Obstacle(_) => {
                "How far the nearest obstacle is on this side; empty out of the sensors' range."
            }
            FlightMode => "How the aircraft flies: with GPS, sport, attitude, returning home…",
            ReturnHomeStatus => "Where the return home is at, while the aircraft returns.",
            MotorsOn => "Whether the motors turn.",
            OnGround => "Whether the aircraft stands on the ground.",
            GimbalMode => "How the camera follows the aircraft.",
            CameraRecording => "Whether the camera records a video.",
            RemoteModeSwitch => "The position of the flight mode switch on the remote.",
            PositionSource => "Where the position comes from: GPS, RTK, vision…",
            RtkSolution => "How the RTK position was solved: fixed, float, single…",
            GnssUnused => {
                "Why the aircraft doesn't fly on its GPS position: too few satellites, a \
                 compass or yaw error…"
            }
            MotorStartFailure => "Why the motors refused to start.",
            MotorFailure => "Why the motors failed.",
            CameraStorageState => "What is wrong with the camera's memory card: full, slow, missing…",
            SignalLostAction => {
                "What the aircraft does when it loses the remote's signal: return home, land or \
                 hover, as set."
            }
            Flag(self::Flag::CompassError) => "The compass is disturbed or fails.",
            Flag(self::Flag::Vibrating) => "The aircraft vibrates too much.",
            Flag(self::Flag::OutOfLimit) => "The aircraft is past a limit set for it.",
            Flag(self::Flag::MotorBlocked) => "A motor is blocked.",
            Flag(self::Flag::InsufficientThrust) => "The motors can't give the thrust asked for.",
            Flag(self::Flag::LowBattery) => "The charge is under the low warning.",
            Flag(self::Flag::CriticalBattery) => "The charge is under the critical warning.",
            Flag(self::Flag::AvoidingObstacle) => "The aircraft is going around an obstacle.",
            Flag(self::Flag::ObstacleBraking) => "The aircraft brakes before an obstacle.",
            Flag(self::Flag::NearDistanceLimit) => "The aircraft is near its distance limit.",
            Flag(self::Flag::NearHeightLimit) => "The aircraft is near its height limit.",
            Flag(self::Flag::AtDistanceLimit) => "The aircraft is at its distance limit.",
            Flag(self::Flag::AscentLimited) => {
                "An obstacle above keeps the aircraft from climbing."
            }
            Flag(self::Flag::LandingConfirmation) => {
                "The aircraft waits for the pilot to confirm the landing."
            }
            Flag(self::Flag::AccelerometerOverRange) => {
                "The accelerometer measures past its range: a shock or strong vibrations."
            }
            Flag(self::Flag::BarometerFailure) => "The barometer failed in the air.",
            Flag(self::Flag::PropellerFellOff) => "A propeller came off.",
            Flag(self::Flag::GimbalStuck) => "The gimbal is stuck.",
            Phase => "On the ground, in flight or returning home, as worked out from the log.",
            Derived(self::Derived::Speed3d) => {
                "The speed horizontally and vertically together, computed from the log."
            }
            Derived(self::Derived::BatteryPower) => {
                "The power drawn from the battery, from its voltage and current."
            }
            Derived(self::Derived::BatteryEnergyUsed) => {
                "The energy drawn from the battery since the start of the log."
            }
            Derived(self::Derived::HeightAboveGround) => {
                "How high the aircraft is above the ground under it, from elevation data: an \
                 estimate, as good as that data."
            }
            Derived(self::Derived::GroundHeight) => {
                "How high the ground under the aircraft is above the ground it took off from, \
                 from elevation data."
            }
            Derived(self::Derived::DistanceToTakeoff) => {
                "How far the aircraft is from where it took off, horizontally: the log doesn't \
                 tell its home point."
            }
            Derived(self::Derived::DistanceToPilot) => {
                "How far the aircraft is from the pilot's device, horizontally."
            }
            Rate(self::Angle::Roll) => "How fast the aircraft rolls, right positive, from its gyro.",
            Rate(self::Angle::Pitch) => "How fast the nose rises, negative when it drops, from the gyro.",
            Rate(self::Angle::Yaw) => {
                "How fast the nose turns, right positive: from the gyro, else computed from the \
                 heading."
            }
            LatitudeSetpoint | LongitudeSetpoint => {
                "Where the autopilot asks the aircraft to be: its position follows it."
            }
            VelocitySetpoint(self::Axis::North) => {
                "The speed toward the north the autopilot asks for, negative toward the south."
            }
            VelocitySetpoint(self::Axis::East) => {
                "The speed toward the east the autopilot asks for, negative toward the west."
            }
            GnssHorizontalAccuracy => "How far off the GPS thinks its position may be.",
            GnssVerticalAccuracy => "How far off the GPS thinks its altitude may be.",
            GnssJamming => "How much the GPS receiver finds its signals jammed, from its maker's scale.",
            Airspeed => {
                "The speed through the air a sensor measures, calibrated: what holds the wings up."
            }
            Derived(self::Derived::HorizontalSpeedSetpoint) => {
                "The speed over the ground the autopilot asks for: the horizontal speed follows it."
            }
            Derived(self::Derived::PositionError) => {
                "How far the aircraft is from where the autopilot asks it to be, horizontally."
            }
            AttitudeSetpoint(_) => "The angle the autopilot asks for: the attitude follows it.",
            RateSetpoint(_) => "The rate the flight controller asks for: the gyro follows it.",
            RateUnfiltered(_) => "The rate the gyro measures before its filters: with its noise.",
            Pid(Term::P, _) => "The part of the correction proportional to the error.",
            Pid(Term::I, _) => "The part of the correction that adds up the error over time.",
            Pid(Term::D, _) => "The part of the correction that damps the change of the rate.",
            Pid(Term::F, _) => "The part of the correction that follows the sticks as they move.",
            Pid(Term::S, _) => "The part of the correction proportional to the setpoint, on flying wings.",
            PidSum(_) => {
                "The terms added up: the correction the motors are asked for, before the flight \
                 controller holds it within its limit."
            }
            Motor(_, MotorChannel::Output) => "What the flight controller asks of the motor.",
            Motor(_, MotorChannel::Rpm) => "How fast the motor turns, as its controller reports.",
            Servo(_) => "What the flight controller asks of the servo, from one end to the other.",
            Acceleration(_) => {
                "What the accelerometer measures along this axis of the aircraft: 9.81 up at rest."
            }
            Vibration(_) => {
                "How much the accelerometer shakes along this axis: under 30 is fine, over 60 \
                 troubles the position."
            }
            VibrationLevel => {
                "How much the accelerometer changes from one measure to the next, as PX4 follows \
                 it: under 5 is fine, over 10 is too much."
            }
            Clipping => "How many times the accelerometer measured past its range since the start.",
            EkfTestRatio(_) => {
                "How far the sensor is from what the estimator expects: past 1 it is rejected."
            }
            MagneticField => {
                "The strength of the field the compass measures: a change with the throttle is \
                 the motors' current."
            }
            HeightSetpoint => "The height the autopilot holds the aircraft at: the height follows it.",
            VerticalSpeedSetpoint => {
                "The speed up the autopilot asks for: the vertical speed follows it."
            }
            ThrottleOutput => "The throttle the autopilot gives the motors, all together.",
            HoverThrottle => "The throttle that holds the aircraft in the air, as learnt in flight.",
            ThrottleLimit => {
                "The most throttle the autopilot allows: under 100 it spares the battery."
            }
            Custom(_) => "A channel this version doesn't know, named by the file.",
        }
    }
}
