//! The ids of the channels, written in the files and the scripts of users: one can be added, none
//! is ever changed nor given to another channel, whatever becomes of the label.

use super::{
    Angle, Axis, BatteryChannel, BatteryId, BodyAxis, Channel, Derived, Direction, EkfTest, Flag,
    Link, MotorChannel, RtkChannel, Stick, Term,
};

/// The channels with an id of their own, and that id; the batteries and the custom channels make
/// theirs
macro_rules! ids {
    ($($name:ident $(($($of:path),+))? => $id:literal,)*) => {
        const FIXED: &[Channel] = &[$(Channel::$name $(($($of),+))?),*];

        impl Channel {
            /// Stable id for files, commands and exports, in snake case: `height_above_takeoff`,
            /// `battery_1_cell_3_voltage`, `flag_compass_error`
            pub fn id(&self) -> String {
                match self {
                    $(Channel::$name $(($($of),+))? => $id.to_owned(),)*
                    Channel::Battery(BatteryId::Total, channel) => {
                        format!("battery_{}", battery_id(*channel))
                    }
                    Channel::Battery(BatteryId::Pack(pack), channel) => {
                        format!("battery_{pack}_{}", battery_id(*channel))
                    }
                    Channel::Motor(motor, MotorChannel::Output) => format!("motor_{motor}_output"),
                    Channel::Motor(motor, MotorChannel::Rpm) => format!("motor_{motor}_rpm"),
                    Channel::Servo(servo) => format!("servo_{servo}_output"),
                    Channel::Custom(channel) => channel.id().to_owned(),
                }
            }
        }
    };
}

ids! {
    Latitude => "latitude",
    Longitude => "longitude",
    HeightAboveTakeoff => "height_above_takeoff",
    AltitudeMsl => "altitude_msl",
    HeightAboveGroundMeasured => "height_above_ground_measured",
    Velocity(Axis::North) => "velocity_north",
    Velocity(Axis::East) => "velocity_east",
    HorizontalSpeed => "horizontal_speed",
    VerticalSpeed => "vertical_speed",
    DirectionOfTravel => "direction_of_travel",
    Attitude(Angle::Pitch) => "attitude_pitch",
    Attitude(Angle::Roll) => "attitude_roll",
    Attitude(Angle::Yaw) => "attitude_yaw",
    Gimbal(Angle::Pitch) => "gimbal_pitch",
    Gimbal(Angle::Roll) => "gimbal_roll",
    Gimbal(Angle::Yaw) => "gimbal_yaw",
    HomeLatitude => "home_latitude",
    HomeLongitude => "home_longitude",
    DistanceToHome => "distance_to_home",
    DistanceTraveled => "distance_traveled",
    ReturnHomeHeight => "return_home_height",
    HeightLimit => "height_limit",
    PilotLatitude => "pilot_latitude",
    PilotLongitude => "pilot_longitude",
    Stick(Stick::Roll) => "stick_roll",
    Stick(Stick::Pitch) => "stick_pitch",
    Stick(Stick::Throttle) => "stick_throttle",
    Stick(Stick::Yaw) => "stick_yaw",
    Signal(Link::Uplink) => "signal_uplink",
    Signal(Link::Downlink) => "signal_downlink",
    Signal(Link::Overall) => "signal_strength",
    GnssSatellites => "gnss_satellites",
    GnssSignalLevel => "gnss_signal_level",
    Rtk(RtkChannel::LatitudeDeviation) => "rtk_latitude_deviation",
    Rtk(RtkChannel::LongitudeDeviation) => "rtk_longitude_deviation",
    Rtk(RtkChannel::AltitudeDeviation) => "rtk_altitude_deviation",
    Rtk(RtkChannel::Satellites) => "rtk_satellites",
    WindSpeed => "wind_speed",
    WindDirection => "wind_direction",
    Obstacle(Direction::Front) => "obstacle_front",
    Obstacle(Direction::Back) => "obstacle_back",
    Obstacle(Direction::Left) => "obstacle_left",
    Obstacle(Direction::Right) => "obstacle_right",
    Obstacle(Direction::Up) => "obstacle_up",
    Obstacle(Direction::Down) => "obstacle_down",
    Traffic => "traffic",
    Events => "events",
    Media => "media",
    FlightMode => "flight_mode",
    ReturnHomeStatus => "return_home_status",
    MotorsOn => "motors_on",
    OnGround => "on_ground",
    GimbalMode => "gimbal_mode",
    CameraRecording => "camera_recording",
    RemoteModeSwitch => "remote_mode_switch",
    PositionSource => "position_source",
    RtkSolution => "rtk_solution",
    GnssUnused => "gnss_unused",
    MotorStartFailure => "motor_start_failure",
    MotorFailure => "motor_failure",
    CameraStorageState => "camera_storage_state",
    SignalLostAction => "signal_lost_action",
    Flag(Flag::CompassError) => "flag_compass_error",
    Flag(Flag::Vibrating) => "flag_vibrating",
    Flag(Flag::OutOfLimit) => "flag_out_of_limit",
    Flag(Flag::MotorBlocked) => "flag_motor_blocked",
    Flag(Flag::InsufficientThrust) => "flag_insufficient_thrust",
    Flag(Flag::LowBattery) => "flag_low_battery",
    Flag(Flag::CriticalBattery) => "flag_critical_battery",
    Flag(Flag::AvoidingObstacle) => "flag_avoiding_obstacle",
    Flag(Flag::ObstacleBraking) => "flag_obstacle_braking",
    Flag(Flag::NearDistanceLimit) => "flag_near_distance_limit",
    Flag(Flag::NearHeightLimit) => "flag_near_height_limit",
    Flag(Flag::AtDistanceLimit) => "flag_at_distance_limit",
    Flag(Flag::AscentLimited) => "flag_ascent_limited",
    Flag(Flag::LandingConfirmation) => "flag_landing_confirmation",
    Flag(Flag::AccelerometerOverRange) => "flag_accelerometer_over_range",
    Flag(Flag::BarometerFailure) => "flag_barometer_failure",
    Flag(Flag::PropellerFellOff) => "flag_propeller_fell_off",
    Flag(Flag::GimbalStuck) => "flag_gimbal_stuck",
    Phase => "phase",
    Derived(Derived::Speed3d) => "speed_3d",
    Derived(Derived::BatteryPower) => "battery_power",
    Derived(Derived::BatteryEnergyUsed) => "battery_energy_used",
    Derived(Derived::HeightAboveGround) => "height_above_ground",
    Derived(Derived::GroundHeight) => "ground_height_above_takeoff",
    Derived(Derived::DistanceToTakeoff) => "distance_to_takeoff",
    Derived(Derived::DistanceToPilot) => "distance_to_pilot",
    Rate(Angle::Yaw) => "yaw_rate",
    Rate(Angle::Roll) => "roll_rate",
    Rate(Angle::Pitch) => "pitch_rate",
    LatitudeSetpoint => "latitude_setpoint",
    LongitudeSetpoint => "longitude_setpoint",
    VelocitySetpoint(Axis::North) => "velocity_north_setpoint",
    VelocitySetpoint(Axis::East) => "velocity_east_setpoint",
    GnssHorizontalAccuracy => "gnss_horizontal_accuracy",
    GnssVerticalAccuracy => "gnss_vertical_accuracy",
    GnssJamming => "gnss_jamming",
    Airspeed => "airspeed",
    Derived(Derived::HorizontalSpeedSetpoint) => "horizontal_speed_setpoint",
    Derived(Derived::PositionError) => "position_error",
    AttitudeSetpoint(Angle::Roll) => "attitude_roll_setpoint",
    AttitudeSetpoint(Angle::Pitch) => "attitude_pitch_setpoint",
    AttitudeSetpoint(Angle::Yaw) => "attitude_yaw_setpoint",
    RateSetpoint(Angle::Roll) => "roll_rate_setpoint",
    RateSetpoint(Angle::Pitch) => "pitch_rate_setpoint",
    RateSetpoint(Angle::Yaw) => "yaw_rate_setpoint",
    RateUnfiltered(Angle::Roll) => "roll_rate_unfiltered",
    RateUnfiltered(Angle::Pitch) => "pitch_rate_unfiltered",
    RateUnfiltered(Angle::Yaw) => "yaw_rate_unfiltered",
    Pid(Term::P, Angle::Roll) => "pid_p_roll",
    Pid(Term::P, Angle::Pitch) => "pid_p_pitch",
    Pid(Term::P, Angle::Yaw) => "pid_p_yaw",
    Pid(Term::I, Angle::Roll) => "pid_i_roll",
    Pid(Term::I, Angle::Pitch) => "pid_i_pitch",
    Pid(Term::I, Angle::Yaw) => "pid_i_yaw",
    Pid(Term::D, Angle::Roll) => "pid_d_roll",
    Pid(Term::D, Angle::Pitch) => "pid_d_pitch",
    Pid(Term::D, Angle::Yaw) => "pid_d_yaw",
    Pid(Term::F, Angle::Roll) => "pid_f_roll",
    Pid(Term::F, Angle::Pitch) => "pid_f_pitch",
    Pid(Term::F, Angle::Yaw) => "pid_f_yaw",
    Pid(Term::S, Angle::Roll) => "pid_s_roll",
    Pid(Term::S, Angle::Pitch) => "pid_s_pitch",
    Pid(Term::S, Angle::Yaw) => "pid_s_yaw",
    PidSum(Angle::Roll) => "pid_sum_roll",
    PidSum(Angle::Pitch) => "pid_sum_pitch",
    PidSum(Angle::Yaw) => "pid_sum_yaw",
    Acceleration(BodyAxis::Front) => "acceleration_front",
    Acceleration(BodyAxis::Right) => "acceleration_right",
    Acceleration(BodyAxis::Up) => "acceleration_up",
    Vibration(BodyAxis::Front) => "vibration_front",
    Vibration(BodyAxis::Right) => "vibration_right",
    Vibration(BodyAxis::Up) => "vibration_up",
    VibrationLevel => "vibration_level",
    Clipping => "accelerometer_clipping",
    EkfTestRatio(EkfTest::Velocity) => "ekf_velocity_test_ratio",
    EkfTestRatio(EkfTest::Position) => "ekf_position_test_ratio",
    EkfTestRatio(EkfTest::Height) => "ekf_height_test_ratio",
    EkfTestRatio(EkfTest::Compass) => "ekf_compass_test_ratio",
    MagneticField => "magnetic_field",
    HeightSetpoint => "height_setpoint",
    VerticalSpeedSetpoint => "vertical_speed_setpoint",
    ThrottleOutput => "throttle_output",
    HoverThrottle => "hover_throttle",
    ThrottleLimit => "throttle_limit",
}

/// The channels of a battery but its cells, and their id after the battery's
macro_rules! battery_ids {
    ($($name:ident => $id:literal,)*) => {
        const BATTERY: &[BatteryChannel] = &[$(BatteryChannel::$name),*];

        fn battery_id(channel: BatteryChannel) -> String {
            match channel {
                $(BatteryChannel::$name => $id.to_owned(),)*
                BatteryChannel::CellVoltage(cell) => format!("cell_{cell}_voltage"),
            }
        }
    };
}

battery_ids! {
    ChargeLevel => "charge_level",
    Voltage => "voltage",
    Current => "current",
    Temperature => "temperature",
    RemainingCapacity => "remaining_capacity",
    CellImbalance => "cell_imbalance",
    RemainingFlightTime => "remaining_flight_time",
    ReturnTime => "time_to_return_home",
    ReturnCharge => "charge_to_return_home",
    LandCharge => "charge_to_land",
    LandTime => "time_to_land",
    LowThreshold => "low_threshold",
    CriticalThreshold => "critical_threshold",
}

impl Channel {
    /// The channels of the format: those with an id of their own, then those of the whole
    /// battery. A pack's, a cell's, a motor's and a servo's are numbered: see [`Channel::id`].
    pub fn catalog() -> impl Iterator<Item = Channel> {
        let battery = BATTERY
            .iter()
            .map(|&c| Channel::Battery(BatteryId::Total, c));
        FIXED.iter().copied().chain(battery)
    }

    /// The channel of an id, none when this version doesn't know it: see [`Channel::custom`]
    pub fn from_id(id: &str) -> Option<Channel> {
        if ABANDONED.contains(&id) {
            return None;
        }
        FIXED
            .iter()
            .copied()
            .find(|channel| channel.id() == id)
            .or_else(|| battery(id))
            .or_else(|| numbered(id))
    }
}

/// The ids of channels abandoned: never given again, to this version's channels nor to others
pub(crate) const ABANDONED: &[&str] = &[
    // The records of `traffic` tell how many aircraft there are
    "traffic_count",
];

fn battery(id: &str) -> Option<Channel> {
    let rest = id.strip_prefix("battery_")?;
    let (battery, channel) = match rest.split_once('_') {
        Some((pack, channel)) if pack.bytes().all(|b| b.is_ascii_digit()) => {
            (BatteryId::Pack(pack.parse().ok()?), channel)
        }
        _ => (BatteryId::Total, rest),
    };
    let cell = || {
        let cell = channel.strip_prefix("cell_")?.strip_suffix("_voltage")?;
        Some(BatteryChannel::CellVoltage(cell.parse().ok()?))
    };
    let channel = BATTERY
        .iter()
        .copied()
        .find(|known| battery_id(*known) == channel)
        .or_else(cell)?;
    // One way only to write a number: `battery_01_voltage` isn't an id
    Some(Channel::Battery(battery, channel)).filter(|channel| channel.id() == id)
}

/// A motor's or a servo's channel, from 1 to 255
fn numbered(id: &str) -> Option<Channel> {
    let (device, rest) = id.split_once('_')?;
    let (number, channel) = rest.split_once('_')?;
    let number: u8 = number.parse().ok().filter(|n| *n > 0)?;
    let channel = match (device, channel) {
        ("motor", "output") => Channel::Motor(number, MotorChannel::Output),
        ("motor", "rpm") => Channel::Motor(number, MotorChannel::Rpm),
        ("servo", "output") => Channel::Servo(number),
        _ => return None,
    };
    // One way only to write a number: `motor_01_output` isn't an id
    Some(channel).filter(|channel| channel.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids of the files and the scripts already written. Add to the end; never change, move
    /// nor remove one.
    const FROZEN: &str = "
        Latitude = latitude
        Longitude = longitude
        HeightAboveTakeoff = height_above_takeoff
        AltitudeMsl = altitude_msl
        HeightAboveGroundMeasured = height_above_ground_measured
        Velocity(North) = velocity_north
        Velocity(East) = velocity_east
        HorizontalSpeed = horizontal_speed
        VerticalSpeed = vertical_speed
        DirectionOfTravel = direction_of_travel
        Attitude(Pitch) = attitude_pitch
        Attitude(Roll) = attitude_roll
        Attitude(Yaw) = attitude_yaw
        Gimbal(Pitch) = gimbal_pitch
        Gimbal(Roll) = gimbal_roll
        Gimbal(Yaw) = gimbal_yaw
        HomeLatitude = home_latitude
        HomeLongitude = home_longitude
        DistanceToHome = distance_to_home
        DistanceTraveled = distance_traveled
        ReturnHomeHeight = return_home_height
        HeightLimit = height_limit
        PilotLatitude = pilot_latitude
        PilotLongitude = pilot_longitude
        Stick(Roll) = stick_roll
        Stick(Pitch) = stick_pitch
        Stick(Throttle) = stick_throttle
        Stick(Yaw) = stick_yaw
        Signal(Uplink) = signal_uplink
        Signal(Downlink) = signal_downlink
        Signal(Overall) = signal_strength
        GnssSatellites = gnss_satellites
        GnssSignalLevel = gnss_signal_level
        Rtk(LatitudeDeviation) = rtk_latitude_deviation
        Rtk(LongitudeDeviation) = rtk_longitude_deviation
        Rtk(AltitudeDeviation) = rtk_altitude_deviation
        Rtk(Satellites) = rtk_satellites
        WindSpeed = wind_speed
        WindDirection = wind_direction
        Obstacle(Front) = obstacle_front
        Obstacle(Back) = obstacle_back
        Obstacle(Left) = obstacle_left
        Obstacle(Right) = obstacle_right
        Obstacle(Up) = obstacle_up
        Obstacle(Down) = obstacle_down
        abandoned = traffic_count
        Traffic = traffic
        FlightMode = flight_mode
        ReturnHomeStatus = return_home_status
        MotorsOn = motors_on
        OnGround = on_ground
        GimbalMode = gimbal_mode
        CameraRecording = camera_recording
        RemoteModeSwitch = remote_mode_switch
        PositionSource = position_source
        RtkSolution = rtk_solution
        GnssUnused = gnss_unused
        MotorStartFailure = motor_start_failure
        MotorFailure = motor_failure
        CameraStorageState = camera_storage_state
        SignalLostAction = signal_lost_action
        Flag(CompassError) = flag_compass_error
        Flag(Vibrating) = flag_vibrating
        Flag(OutOfLimit) = flag_out_of_limit
        Flag(MotorBlocked) = flag_motor_blocked
        Flag(InsufficientThrust) = flag_insufficient_thrust
        Flag(LowBattery) = flag_low_battery
        Flag(CriticalBattery) = flag_critical_battery
        Flag(AvoidingObstacle) = flag_avoiding_obstacle
        Flag(ObstacleBraking) = flag_obstacle_braking
        Flag(NearDistanceLimit) = flag_near_distance_limit
        Flag(NearHeightLimit) = flag_near_height_limit
        Flag(AtDistanceLimit) = flag_at_distance_limit
        Flag(AscentLimited) = flag_ascent_limited
        Flag(LandingConfirmation) = flag_landing_confirmation
        Flag(AccelerometerOverRange) = flag_accelerometer_over_range
        Flag(BarometerFailure) = flag_barometer_failure
        Flag(PropellerFellOff) = flag_propeller_fell_off
        Flag(GimbalStuck) = flag_gimbal_stuck
        Derived(Speed3d) = speed_3d
        Derived(BatteryPower) = battery_power
        Derived(BatteryEnergyUsed) = battery_energy_used
        Derived(HeightAboveGround) = height_above_ground
        Derived(GroundHeight) = ground_height_above_takeoff
        Derived(DistanceToTakeoff) = distance_to_takeoff
        Derived(DistanceToPilot) = distance_to_pilot
        Rate(Yaw) = yaw_rate
        Battery(Total, ChargeLevel) = battery_charge_level
        Battery(Total, Voltage) = battery_voltage
        Battery(Total, Current) = battery_current
        Battery(Total, Temperature) = battery_temperature
        Battery(Total, RemainingCapacity) = battery_remaining_capacity
        Battery(Total, CellImbalance) = battery_cell_imbalance
        Battery(Total, RemainingFlightTime) = battery_remaining_flight_time
        Battery(Total, ReturnTime) = battery_time_to_return_home
        Battery(Total, ReturnCharge) = battery_charge_to_return_home
        Battery(Total, LandCharge) = battery_charge_to_land
        Battery(Total, LandTime) = battery_time_to_land
        Battery(Total, LowThreshold) = battery_low_threshold
        Battery(Total, CriticalThreshold) = battery_critical_threshold
        Events = events
        Media = media
        Phase = phase
        Rate(Roll) = roll_rate
        Rate(Pitch) = pitch_rate
        LatitudeSetpoint = latitude_setpoint
        LongitudeSetpoint = longitude_setpoint
        VelocitySetpoint(North) = velocity_north_setpoint
        VelocitySetpoint(East) = velocity_east_setpoint
        GnssHorizontalAccuracy = gnss_horizontal_accuracy
        GnssVerticalAccuracy = gnss_vertical_accuracy
        GnssJamming = gnss_jamming
        Airspeed = airspeed
        Derived(HorizontalSpeedSetpoint) = horizontal_speed_setpoint
        Derived(PositionError) = position_error
        AttitudeSetpoint(Roll) = attitude_roll_setpoint
        AttitudeSetpoint(Pitch) = attitude_pitch_setpoint
        AttitudeSetpoint(Yaw) = attitude_yaw_setpoint
        RateSetpoint(Roll) = roll_rate_setpoint
        RateSetpoint(Pitch) = pitch_rate_setpoint
        RateSetpoint(Yaw) = yaw_rate_setpoint
        RateUnfiltered(Roll) = roll_rate_unfiltered
        RateUnfiltered(Pitch) = pitch_rate_unfiltered
        RateUnfiltered(Yaw) = yaw_rate_unfiltered
        Pid(P, Roll) = pid_p_roll
        Pid(P, Pitch) = pid_p_pitch
        Pid(P, Yaw) = pid_p_yaw
        Pid(I, Roll) = pid_i_roll
        Pid(I, Pitch) = pid_i_pitch
        Pid(I, Yaw) = pid_i_yaw
        Pid(D, Roll) = pid_d_roll
        Pid(D, Pitch) = pid_d_pitch
        Pid(D, Yaw) = pid_d_yaw
        Pid(F, Roll) = pid_f_roll
        Pid(F, Pitch) = pid_f_pitch
        Pid(F, Yaw) = pid_f_yaw
        Pid(S, Roll) = pid_s_roll
        Pid(S, Pitch) = pid_s_pitch
        Pid(S, Yaw) = pid_s_yaw
        Acceleration(Front) = acceleration_front
        Acceleration(Right) = acceleration_right
        Acceleration(Up) = acceleration_up
        Vibration(Front) = vibration_front
        Vibration(Right) = vibration_right
        Vibration(Up) = vibration_up
        VibrationLevel = vibration_level
        Clipping = accelerometer_clipping
        EkfTestRatio(Velocity) = ekf_velocity_test_ratio
        EkfTestRatio(Position) = ekf_position_test_ratio
        EkfTestRatio(Height) = ekf_height_test_ratio
        EkfTestRatio(Compass) = ekf_compass_test_ratio
        MagneticField = magnetic_field
        PidSum(Roll) = pid_sum_roll
        PidSum(Pitch) = pid_sum_pitch
        PidSum(Yaw) = pid_sum_yaw
        HeightSetpoint = height_setpoint
        VerticalSpeedSetpoint = vertical_speed_setpoint
        ThrottleOutput = throttle_output
        HoverThrottle = hover_throttle
        ThrottleLimit = throttle_limit
    ";

    #[test]
    fn the_ids_never_change() {
        let ids: Vec<String> = FIXED
            .iter()
            .copied()
            .chain(
                BATTERY
                    .iter()
                    .map(|&c| Channel::Battery(BatteryId::Total, c)),
            )
            .map(|channel| format!("{channel:?} = {}", channel.id()))
            .collect();
        let lines = FROZEN.lines().map(str::trim).filter(|l| !l.is_empty());
        let (abandoned, frozen): (Vec<&str>, Vec<&str>) =
            lines.partition(|line| line.starts_with("abandoned = "));
        for frozen in &frozen {
            assert!(
                ids.iter().any(|id| id == frozen),
                "`{frozen}` changed or went: the files that have it would no longer be read"
            );
        }
        assert_eq!(
            ids.len(),
            frozen.len(),
            "a new channel: add its id to FROZEN"
        );
        // An abandoned id is never given again
        for line in abandoned {
            let id = line.trim_start_matches("abandoned = ");
            assert!(ABANDONED.contains(&id), "{id}");
            assert_eq!(Channel::from_id(id), None, "{id}");
            assert!(!ids.iter().any(|known| known.ends_with(&format!(" = {id}"))));
        }
    }

    #[test]
    fn the_reference_of_the_site_has_every_channel() {
        let reference = include_str!("../../../../website/src/docs/channels.json");
        let batteries = BATTERY
            .iter()
            .map(|&b| Channel::Battery(BatteryId::Total, b));
        for channel in FIXED.iter().copied().chain(batteries) {
            let id = channel.id();
            assert!(
                reference.contains(&format!("\"id\": \"{id}\"")),
                "`{id}` isn't in the reference: `npm run catalog` in website/"
            );
        }
    }

    #[test]
    fn an_id_gives_its_channel_back() {
        let cells = [BatteryId::Total, BatteryId::Pack(1), BatteryId::Pack(12)]
            .into_iter()
            .flat_map(|battery| {
                BATTERY
                    .iter()
                    .copied()
                    .chain([
                        BatteryChannel::CellVoltage(1),
                        BatteryChannel::CellVoltage(14),
                    ])
                    .map(move |channel| Channel::Battery(battery, channel))
            });
        let devices = [1, 8, 255].into_iter().flat_map(|n| {
            [
                Channel::Motor(n, MotorChannel::Output),
                Channel::Motor(n, MotorChannel::Rpm),
                Channel::Servo(n),
            ]
        });
        let mut seen = std::collections::BTreeSet::new();
        for channel in FIXED.iter().copied().chain(cells).chain(devices) {
            let id = channel.id();
            assert_eq!(Channel::from_id(&id), Some(channel), "{id}");
            assert!(seen.insert(id.clone()), "{id} is given twice");
            assert!(
                !id.starts_with("x_"),
                "{id}: the prefix of the others' channels"
            );
        }
        assert_eq!(
            Channel::Battery(BatteryId::Pack(1), BatteryChannel::CellVoltage(3)).id(),
            "battery_1_cell_3_voltage"
        );
    }

    #[test]
    fn what_is_no_id_gives_no_channel() {
        for id in [
            "",
            "Latitude",
            "battery_",
            "battery_01_voltage",
            "battery_300_voltage",
            "battery_1_cell_03_voltage",
            "battery_1",
            "battery__voltage",
            "motor_0_output",
            "motor_01_output",
            "motor_256_rpm",
            "motor_1_speed",
            "servo_1",
            "servo_1_rpm",
            "radar_height",
        ] {
            assert_eq!(Channel::from_id(id), None, "{id}");
        }
    }
}
