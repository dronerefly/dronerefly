//! DJI flight records (`.txt`), read by `dji-log-parser`.
//!
//! The frames of the parser become channels with generic names, in SI units and the model's
//! conventions: vertical speed positive up, yaw in 0–360, missing values as NaN. What the parser
//! works out and the model finds the same, the horizontal speed, the distances to home and flown
//! and the imbalance of the cells, is left to the model: a channel the log doesn't have is computed,
//! and not written in a flight file.

use std::collections::BTreeMap;

use dji_log_parser::frame::{records_to_frames, Frame};
use dji_log_parser::layout::auxiliary::Department;
use dji_log_parser::layout::details::{Details, Platform, ProductType};
use dji_log_parser::record::adsb_flight_data::AltitudeType;
use dji_log_parser::record::camera::SDCardState;
use dji_log_parser::record::gimbal::GimbalMode;
use dji_log_parser::record::mc_param::FailSafeProtectionType;
use dji_log_parser::record::osd::{
    FlightAction, FlightMode, GoHomeStatus, MotorFailReason, MotorStartFailedCause, NonGPSCause,
    PositionSource, WindDirection,
};
use dji_log_parser::record::rc_display_field::RCModeSwitch;
use dji_log_parser::record::rtk_difference::RtkSolution;
use dji_log_parser::DJILog;
use dronerefly_model::{
    Aircraft, Angle, App, Axis, BatteryChannel, BatteryId, BatteryInfo, Channel, Device, Direction,
    Event, EventKind, EventOrigin, Flag, Flight, FlightData, FrameData, Link, LogMeta, Media,
    RecordedBy, Reported, RtkChannel, Severity, Source, StateCategory, StateValue, States, Stick,
    Traffic, TrafficId, TrafficReport, TrafficSource, Values,
};
use jiff::{SignedDuration, Timestamp};

use crate::{Confidence, ImportContext, ImportError, Importer, Needs};

mod snapshots;
use snapshots::Snapshots;

pub use dji_log_parser::keychain::KeychainsRequest;
pub use dji_log_parser::Error as ParserError;

/// The keychains of an encrypted log, as the DJI API returns them
pub type Keychains = Vec<Vec<dji_log_parser::keychain::KeychainFeaturePoint>>;

/// Size of the prefix of a log, whose byte 10 is its version
const PREFIX_SIZE: usize = 100;
/// The last version known, with some room for the next ones
const MAX_VERSION: u8 = 20;

pub struct DjiImporter;

impl Importer for DjiImporter {
    fn id(&self) -> &'static str {
        "dji"
    }

    fn format(&self) -> &'static str {
        "DJI flight record"
    }

    fn sniff(&self, name: &str, head: &[u8]) -> Confidence {
        let version_ok = head.len() >= PREFIX_SIZE && (1..=MAX_VERSION).contains(&head[10]);
        if !version_ok {
            return Confidence::No;
        }
        if name.to_ascii_lowercase().ends_with(".txt") {
            Confidence::Sure
        } else {
            Confidence::Maybe
        }
    }

    fn needs(&self, bytes: &[u8]) -> Result<Needs, ImportError> {
        let log = parse(bytes)?;
        if log.version < 13 {
            return Ok(Needs::Nothing);
        }
        log.keychains_requests()
            .map(Needs::Keychains)
            .map_err(|error| ImportError::Parse(error.to_string()))
    }

    fn import(&self, bytes: &[u8], ctx: &ImportContext) -> Result<Flight, ImportError> {
        let log = parse(bytes)?;
        if log.version >= 13 && ctx.keychains.is_none() {
            return Err(ImportError::NeedsKeychains);
        }
        let records = log
            .records_iter(ctx.keychains.clone())
            .map_err(|error| ImportError::Parse(error.to_string()))?;
        let mut snapshots = Snapshots::default();
        let records = records.inspect(|record| snapshots.read(record));
        let frames = records_to_frames(records, log.details.clone());
        let media = snapshots.media(&frames, &log.details);
        flight_log(&log, &frames, media)
    }
}

fn parse(bytes: &[u8]) -> Result<DJILog, ImportError> {
    DJILog::from_bytes(bytes.to_vec()).map_err(|error| ImportError::Parse(error.to_string()))
}

/// The flight of a parsed log, its frames and its images
fn flight_log(log: &DJILog, frames: &[Frame], media: Vec<Media>) -> Result<Flight, ImportError> {
    let meta = meta(log, frames);
    let (start, t) = timeline(frames, &log.details);
    let frames = FrameData {
        start,
        series: series(frames),
        states: states(frames, &t),
        events: events(frames),
        traffic: traffic(frames),
        t,
    };
    let mut data = FlightData::from_frames(meta, frames);
    data.push_media(media);
    Flight::try_new(data).map_err(|error| ImportError::Parse(error.to_string()))
}

/// The date of the first frame, and the times of the frames
fn timeline(frames: &[Frame], details: &Details) -> (Option<Timestamp>, Vec<f64>) {
    // The date of the first frame with one, moved back by its time, so that the date never goes
    // back and keeps the period of the frames; without any, the start time of the details
    let start_time = (details.start_time.as_second() != 0).then_some(details.start_time);
    let start = frames
        .iter()
        .find(|frame| frame.custom.date_time != Timestamp::UNIX_EPOCH)
        .and_then(|frame| {
            let since = SignedDuration::from_millis((frame.custom.time * 1000.0).round() as i64);
            frame.custom.date_time.checked_sub(since).ok()
        })
        .or(start_time);
    (
        start,
        frames.iter().map(|frame| frame.custom.time).collect(),
    )
}

/// Before the GNSS fix, the position is 0 or out of range
fn has_position(frame: &Frame) -> bool {
    let (latitude, longitude) = (frame.osd.latitude, frame.osd.longitude);
    // Before a fix, some aircraft write values a hair from 0 (1e-7°), not exactly 0
    let null_island = latitude.abs() < NO_POSITION && longitude.abs() < NO_POSITION;
    !null_island && latitude.abs() <= 90.0 && longitude.abs() <= 180.0
}

/// The home point is known once recorded, at a position out of null island
fn has_home(frame: &Frame) -> bool {
    let (latitude, longitude) = (frame.home.latitude, frame.home.longitude);
    let null_island = latitude.abs() < NO_POSITION && longitude.abs() < NO_POSITION;
    !null_island && latitude.abs() <= 90.0 && longitude.abs() <= 180.0
}

/// Degrees from 0 under which a latitude and longitude both mean no position: about 10 cm
const NO_POSITION: f64 = 1e-6;

/// The position of the app's device, when it had one
fn pilot_position(frame: &Frame) -> Option<(f64, f64)> {
    let (latitude, longitude) = (frame.app.latitude?, frame.app.longitude?);
    let null_island = latitude.abs() < NO_POSITION && longitude.abs() < NO_POSITION;
    (!null_island && latitude.abs() <= 90.0 && longitude.abs() <= 180.0)
        .then_some((latitude, longitude))
}

/// Battery values are known once a battery record was read: its voltage isn't 0 anymore
fn has_battery(frame: &Frame) -> bool {
    frame.battery.voltage > 0.0
}

fn yaw(degrees: f32) -> f32 {
    degrees.rem_euclid(360.0)
}

fn nan_if(missing: bool, value: f32) -> f32 {
    if missing {
        f32::NAN
    } else {
        value
    }
}

/// A value the log gives as 0 when it has none
fn given(value: Option<f32>) -> f32 {
    value.filter(|v| *v > 0.0).unwrap_or(f32::NAN)
}

fn opt(value: Option<f32>) -> f32 {
    value.unwrap_or(f32::NAN)
}

/// The temperature and the charge are 0 until the battery sends its first ones, the temperature
/// up to minutes after the rest. A battery at 0 °C is still told: its temperature goes on from
/// there, and doesn't jump.
fn leave_out_zeros_before_the_first(values: &mut [f32]) {
    const JUMP: f32 = 2.0;
    let Some(first) = values.iter().position(|v| !v.is_nan() && *v != 0.0) else {
        return;
    };
    if values[first].abs() > JUMP {
        values[..first].fill(f32::NAN);
    }
}

fn series(frames: &[Frame]) -> BTreeMap<Channel, Values> {
    let mut map = BTreeMap::new();
    let mut f32s = |channel: Channel, value: &dyn Fn(&Frame) -> f32| {
        let values: Vec<f32> = frames.iter().map(value).collect();
        // A channel the aircraft never sends: all missing, or all zero
        if values.iter().any(|v| !v.is_nan() && *v != 0.0) {
            map.insert(channel, Values::F32(values));
        }
    };

    // Position
    f32s(Channel::HeightAboveTakeoff, &|f| f.osd.height);
    // Before the first Home record, the altitude of the home point isn't known: the frames take
    // the first one
    let first_home_altitude = frames
        .iter()
        .map(|frame| frame.home.altitude)
        .find(|altitude| *altitude != 0.0);
    f32s(Channel::AltitudeMsl, &|f| match first_home_altitude {
        Some(home) if f.home.altitude == 0.0 => f.osd.height + home,
        _ => f.osd.altitude,
    });
    f32s(Channel::HeightAboveGroundMeasured, &|f| {
        nan_if(f.osd.vps_height <= 0.0, f.osd.vps_height)
    });

    // Motion: the parser's speeds are north, east, down
    f32s(Channel::Velocity(Axis::North), &|f| f.osd.x_speed);
    f32s(Channel::Velocity(Axis::East), &|f| f.osd.y_speed);
    f32s(Channel::VerticalSpeed, &|f| -f.osd.z_speed);
    f32s(Channel::DirectionOfTravel, &|f| {
        f.osd.direction_of_travel.map_or(f32::NAN, yaw)
    });

    // Attitude
    f32s(Channel::Attitude(Angle::Pitch), &|f| f.osd.pitch);
    f32s(Channel::Attitude(Angle::Roll), &|f| f.osd.roll);
    f32s(Channel::Attitude(Angle::Yaw), &|f| yaw(f.osd.yaw));
    f32s(Channel::Gimbal(Angle::Pitch), &|f| f.gimbal.pitch);
    f32s(Channel::Gimbal(Angle::Roll), &|f| f.gimbal.roll);
    f32s(Channel::Gimbal(Angle::Yaw), &|f| yaw(f.gimbal.yaw));

    // Home
    // Settings the log gives as 0 before its first home record
    f32s(Channel::ReturnHomeHeight, &|f| {
        let height = f32::from(f.home.go_home_height);
        nan_if(height <= 0.0, height)
    });
    f32s(Channel::HeightLimit, &|f| {
        nan_if(f.home.height_limit <= 0.0, f.home.height_limit)
    });

    // Battery, whole
    let total = |channel| Channel::Battery(BatteryId::Total, channel);
    let battery = |value: fn(&Frame) -> f32| move |f: &Frame| nan_if(!has_battery(f), value(f));
    f32s(
        total(BatteryChannel::ChargeLevel),
        &battery(|f| f32::from(f.battery.charge_level)),
    );
    f32s(
        total(BatteryChannel::Voltage),
        &battery(|f| f.battery.voltage),
    );
    f32s(
        total(BatteryChannel::Current),
        &battery(|f| f.battery.current),
    );
    f32s(
        total(BatteryChannel::Temperature),
        &battery(|f| f.battery.temperature),
    );
    f32s(
        total(BatteryChannel::RemainingCapacity),
        &battery(|f| f.battery.current_capacity as f32),
    );
    // What the aircraft works out from the charge, and the warnings the pilot set: 0 when the
    // log doesn't give them
    f32s(
        total(BatteryChannel::RemainingFlightTime),
        &battery(|f| given(f.battery.useful_time.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::ReturnTime),
        &battery(|f| given(f.battery.go_home_time.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::ReturnCharge),
        &battery(|f| given(f.battery.go_home_battery.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::LandCharge),
        &battery(|f| given(f.battery.land_battery.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::LandTime),
        &battery(|f| given(f.battery.land_time.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::LowThreshold),
        &battery(|f| given(f.battery.low_warning.map(f32::from))),
    );
    f32s(
        total(BatteryChannel::CriticalThreshold),
        &battery(|f| given(f.battery.serious_low_warning.map(f32::from))),
    );
    let cells = frames
        .iter()
        .map(|f| f.battery.cell_voltages.len())
        .max()
        .unwrap_or(0);
    for cell in 0..cells {
        f32s(total(BatteryChannel::CellVoltage(cell as u8 + 1)), &|f| {
            // Cells the parser estimates from the total voltage aren't measures: on some
            // aircraft its count of cells is wrong (5.6 V per cell on a Lightbridge 2)
            let voltage = f.battery.cell_voltages.get(cell).copied().unwrap_or(0.0);
            nan_if(
                voltage <= 0.0 || f.battery.is_cell_voltage_estimated,
                voltage,
            )
        });
    }

    // Battery packs, on aircraft with two
    for (pack, get) in [
        (1u8, (|f: &Frame| &f.battery1) as fn(&Frame) -> &_),
        (2u8, |f: &Frame| &f.battery2),
    ] {
        let id = |channel| Channel::Battery(BatteryId::Pack(pack), channel);
        f32s(id(BatteryChannel::ChargeLevel), &|f| {
            get(f).charge_level.map_or(f32::NAN, f32::from)
        });
        f32s(id(BatteryChannel::Voltage), &|f| opt(get(f).voltage));
        f32s(id(BatteryChannel::Current), &|f| opt(get(f).current));
        f32s(
            id(BatteryChannel::Temperature),
            &|f| opt(get(f).temperature),
        );
        let cells = frames
            .iter()
            .filter_map(|f| get(f).cell_voltages.as_ref().map(Vec::len))
            .max()
            .unwrap_or(0);
        for cell in 0..cells {
            f32s(id(BatteryChannel::CellVoltage(cell as u8 + 1)), &|f| {
                let voltage = get(f)
                    .cell_voltages
                    .as_ref()
                    .and_then(|cells| cells.get(cell).copied())
                    .unwrap_or(0.0);
                nan_if(voltage <= 0.0, voltage)
            });
        }
        // The imbalance of each pack is worked out from its cells by the model: the log gives the
        // whole battery's only, which on these aircraft is the first pack's
    }

    // Remote
    f32s(Channel::Stick(Stick::Roll), &|f| f.rc.aileron_normalized);
    f32s(Channel::Stick(Stick::Pitch), &|f| f.rc.elevator_normalized);
    f32s(Channel::Stick(Stick::Throttle), &|f| {
        f.rc.throttle_normalized
    });
    f32s(Channel::Stick(Stick::Yaw), &|f| f.rc.rudder_normalized);
    f32s(Channel::Signal(Link::Uplink), &|f| {
        f.rc.uplink_signal.map_or(f32::NAN, f32::from)
    });
    f32s(Channel::Signal(Link::Downlink), &|f| {
        f.rc.downlink_signal.map_or(f32::NAN, f32::from)
    });

    // Navigation
    f32s(Channel::GnssSatellites, &|f| f32::from(f.osd.gps_num));
    f32s(Channel::GnssSignalLevel, &|f| f32::from(f.osd.gps_level));
    f32s(Channel::Rtk(RtkChannel::LatitudeDeviation), &|f| {
        opt(f.rtk.std_latitude)
    });
    f32s(Channel::Rtk(RtkChannel::LongitudeDeviation), &|f| {
        opt(f.rtk.std_longitude)
    });
    f32s(Channel::Rtk(RtkChannel::AltitudeDeviation), &|f| {
        opt(f.rtk.std_altitude)
    });
    f32s(Channel::Rtk(RtkChannel::Satellites), &|f| {
        f.rtk.satellites.map_or(f32::NAN, f32::from)
    });

    // Environment and obstacles
    f32s(Channel::WindSpeed, &|f| opt(f.osd.wind_speed));
    // The log tells one of eight sectors: its middle
    f32s(Channel::WindDirection, &|f| {
        let sector = f.osd.wind_direction.and_then(|direction| match direction {
            WindDirection::North => Some(0.0),
            WindDirection::NorthEast => Some(45.0),
            WindDirection::East => Some(90.0),
            WindDirection::SouthEast => Some(135.0),
            WindDirection::South => Some(180.0),
            WindDirection::SouthWest => Some(225.0),
            WindDirection::West => Some(270.0),
            WindDirection::NorthWest => Some(315.0),
            WindDirection::Unknown(_) => None,
        });
        opt(sector)
    });
    f32s(Channel::Obstacle(Direction::Front), &|f| {
        opt(f.vision.front_distance)
    });
    f32s(Channel::Obstacle(Direction::Back), &|f| {
        opt(f.vision.back_distance)
    });
    f32s(Channel::Obstacle(Direction::Left), &|f| {
        opt(f.vision.left_distance)
    });
    f32s(Channel::Obstacle(Direction::Right), &|f| {
        opt(f.vision.right_distance)
    });
    f32s(Channel::Obstacle(Direction::Up), &|f| {
        opt(f.vision.top_distance)
    });
    f32s(Channel::Obstacle(Direction::Down), &|f| {
        opt(f.vision.bottom_distance)
    });

    // Latitude and longitude need a f64
    if frames.iter().any(has_position) {
        let position = |value: fn(&Frame) -> f64| {
            Values::F64(
                frames
                    .iter()
                    .map(|f| if has_position(f) { value(f) } else { f64::NAN })
                    .collect(),
            )
        };
        map.insert(Channel::Latitude, position(|f| f.osd.latitude));
        map.insert(Channel::Longitude, position(|f| f.osd.longitude));
    }
    if frames.iter().any(has_home) {
        let home = |value: fn(&Frame) -> f64| {
            Values::F64(
                frames
                    .iter()
                    .map(|f| if has_home(f) { value(f) } else { f64::NAN })
                    .collect(),
            )
        };
        map.insert(Channel::HomeLatitude, home(|f| f.home.latitude));
        map.insert(Channel::HomeLongitude, home(|f| f.home.longitude));
    }
    let pilot = pilot_positions(frames);
    if pilot.iter().any(Option::is_some) {
        let series = |value: fn((f64, f64)) -> f64| {
            Values::F64(pilot.iter().map(|p| p.map_or(f64::NAN, value)).collect())
        };
        map.insert(Channel::PilotLatitude, series(|(lat, _)| lat));
        map.insert(Channel::PilotLongitude, series(|(_, lon)| lon));
    }
    let charge = [BatteryId::Total, BatteryId::Pack(1), BatteryId::Pack(2)]
        .map(|battery| Channel::Battery(battery, BatteryChannel::ChargeLevel));
    let temperature = Channel::Battery(BatteryId::Total, BatteryChannel::Temperature);
    for channel in charge.into_iter().chain([temperature]) {
        if let Some(Values::F32(values)) = map.get_mut(&channel) {
            leave_out_zeros_before_the_first(values);
        }
    }
    map
}

/// Meters per second past which the device can't have moved from one fix to the next
const PILOT_SPEED: f64 = 50.0;

/// Meters past which the device isn't where the aircraft flies: with a simulator, the flight is
/// anywhere in the world
const PILOT_REACH: f64 = 100_000.0;

/// The positions of the app's device at each frame, the fixes it can't have reached left out:
/// the device writes now and then a coarse one, a kilometer away, or an old one at the start
fn pilot_positions(frames: &[Frame]) -> Vec<Option<(f64, f64)>> {
    let aircraft = frames.iter().find(|frame| has_position(frame));
    let aircraft = aircraft.map(|frame| (frame.osd.latitude, frame.osd.longitude));
    let pilot_position = |frame: &Frame| {
        pilot_position(frame)
            .filter(|at| aircraft.is_none_or(|there| meters_apart(there, *at) <= PILOT_REACH))
    };
    // The fixes, at the frames where the position changes
    let mut fixes: Vec<(usize, (f64, f64))> = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        if let Some(position) = pilot_position(frame) {
            if fixes.last().is_none_or(|(_, last)| *last != position) {
                fixes.push((index, position));
            }
        }
    }
    let speed = |a: &(usize, (f64, f64)), b: &(usize, (f64, f64))| {
        let meters = meters_apart(a.1, b.1);
        let seconds = (frames[b.0].custom.time - frames[a.0].custom.time).abs();
        meters / seconds.max(1.0)
    };
    // A fix is kept within reach of the last fix kept. Out of its reach, it is kept when the
    // next fix agrees with it and not with the last kept: the device moved, it isn't a spike
    let mut last_kept: Option<usize> = None;
    let reaches = |a: usize, b: usize| speed(&fixes[a], &fixes[b]) <= PILOT_SPEED;
    let kept: Vec<bool> = (0..fixes.len())
        .map(|i| {
            let next = Some(i + 1).filter(|n| *n < fixes.len());
            let keep = match (last_kept, next) {
                (Some(last), _) if reaches(last, i) => true,
                (Some(last), Some(next)) => reaches(i, next) && !reaches(last, next),
                (None, Some(next)) => reaches(i, next),
                (_, None) => last_kept.is_none(),
            };
            if keep {
                last_kept = Some(i);
            }
            keep
        })
        .collect();

    let mut positions = vec![None; frames.len()];
    let mut fix = 0;
    for (index, frame) in frames.iter().enumerate() {
        while fix + 1 < fixes.len() && fixes[fix + 1].0 <= index {
            fix += 1;
        }
        positions[index] = pilot_position(frame)
            .and_then(|_| fixes.get(fix).filter(|_| kept[fix]))
            .map(|(_, position)| *position);
    }
    positions
}

/// Meters between two latitudes and longitudes close to each other, too many between far ones
fn meters_apart((lat1, lon1): (f64, f64), (lat2, lon2): (f64, f64)) -> f64 {
    const EARTH_RADIUS: f64 = 6_371_000.0;
    // The short way, across the antimeridian too
    let east = (lon2 - lon1 + 180.0).rem_euclid(360.0) - 180.0;
    let x = east.to_radians() * ((lat1 + lat2) / 2.0).to_radians().cos();
    let y = (lat2 - lat1).to_radians();
    x.hypot(y) * EARTH_RADIUS
}

/// A condition read from a frame
type FrameFlag = fn(&Frame) -> bool;

fn states(frames: &[Frame], t: &[f64]) -> BTreeMap<Channel, States> {
    let mut map = BTreeMap::new();
    let mut add = |channel: Channel, value: &dyn Fn(&Frame) -> Option<StateValue>| {
        if frames.iter().all(|f| value(f).is_none()) {
            return;
        }
        let unknown = StateValue::new("Unknown", StateCategory::Other);
        let states = States::from_frames(
            t,
            frames.iter().map(|f| value(f).unwrap_or(unknown.clone())),
        );
        map.insert(channel, states);
    };
    let other = |label: &str| StateValue::new(label, StateCategory::Other);

    add(Channel::FlightMode, &|f| f.osd.flyc_state.map(flight_mode));
    add(Channel::ReturnHomeStatus, &|f| {
        f.osd.go_home_status.map(return_home)
    });
    add(Channel::MotorsOn, &|f| {
        Some(StateValue::bool(f.osd.is_motor_on))
    });
    add(Channel::OnGround, &|f| {
        Some(match f.osd.is_on_ground {
            true => StateValue::new("On ground", StateCategory::On),
            false => StateValue::new("In air", StateCategory::Off),
        })
    });
    add(Channel::GimbalMode, &|f| {
        f.gimbal.mode.map(|mode| match mode {
            GimbalMode::YawFollow => other("Follow"),
            GimbalMode::Free => other("Free"),
            GimbalMode::FPV => other("FPV"),
            GimbalMode::Unknown(code) => unknown(code),
        })
    });
    add(Channel::CameraRecording, &|f| {
        Some(match f.camera.is_video {
            true => StateValue::new("Recording", StateCategory::On),
            false => StateValue::new("Off", StateCategory::Off),
        })
    });
    add(Channel::RemoteModeSwitch, &|f| {
        f.rc.mode_switch.map(|mode| match mode {
            RCModeSwitch::Sport => StateValue::new("Sport (S)", StateCategory::Sport),
            RCModeSwitch::Normal => StateValue::new("Normal (N)", StateCategory::Positioning),
            RCModeSwitch::Tripod => {
                StateValue::new("Tripod or Cine (T/C)", StateCategory::Positioning)
            }
            RCModeSwitch::Unknown(code) => unknown(code),
        })
    });
    add(Channel::PositionSource, &|f| {
        f.osd.position_source.map(|source| match source {
            PositionSource::Vision => other("Vision"),
            PositionSource::Gnss => other("GPS"),
            PositionSource::RtkFixed => other("RTK fixed"),
            PositionSource::Unknown(code) => unknown(code),
        })
    });
    add(Channel::RtkSolution, &|f| {
        f.rtk.solution.map(|solution| match solution {
            RtkSolution::None => StateValue::new("None", StateCategory::Off),
            RtkSolution::Single => other("Single"),
            RtkSolution::Float => other("Float"),
            RtkSolution::Fixed => other("Fixed"),
            RtkSolution::Unknown(code) => unknown(code),
        })
    });

    // Failures and the card's troubles: only those that happened, the lane empty otherwise
    let mut failure = |channel: Channel, value: &dyn Fn(&Frame) -> Option<StateValue>| {
        let happened = frames
            .iter()
            .any(|f| value(f).is_some_and(|v| v.category != StateCategory::Off));
        if happened {
            add(channel, value);
        }
    };
    let off = || StateValue::new("None", StateCategory::Off);
    let problem = |label: String| StateValue::new(label, StateCategory::On);
    failure(Channel::GnssUnused, &|f| {
        f.osd.non_gps_cause.map(|cause| match cause {
            NonGPSCause::Already => off(),
            NonGPSCause::Forbid => problem("Forbidden".into()),
            NonGPSCause::GpsNumNonEnough => problem("Few satellites".into()),
            NonGPSCause::GpsHdopLarge => problem("Poor geometry".into()),
            NonGPSCause::GpsPositionNonMatch => problem("Position mismatch".into()),
            NonGPSCause::SpeedErrorLarge => problem("Speed error".into()),
            NonGPSCause::YawErrorLarge => problem("Yaw error".into()),
            NonGPSCause::CompassErrorLarge => problem("Compass error".into()),
            NonGPSCause::Unknown(code) => unknown(code),
        })
    });
    failure(Channel::MotorStartFailure, &|f| {
        f.osd.motor_start_failed_cause.map(|cause| match cause {
            MotorStartFailedCause::None => off(),
            cause => problem(words(&format!("{cause:?}"))),
        })
    });
    failure(Channel::MotorFailure, &|f| {
        f.osd.motor_fail_reason.map(|reason| match reason {
            MotorFailReason::TakeoffException => problem("Takeoff exception".into()),
            MotorFailReason::EscStalledNearGround => problem("ESC stalled near ground".into()),
            MotorFailReason::EscUnbalancedOnGround => problem("ESC unbalanced on ground".into()),
            MotorFailReason::EscPartEmptyOnGround => problem("ESC partly empty on ground".into()),
            MotorFailReason::EngineStartFailed => problem("Start failed".into()),
            MotorFailReason::AutoTakeoffLaunchFailed => problem("Auto takeoff failed".into()),
            MotorFailReason::RolledOverOnGround => problem("Rolled over".into()),
            MotorFailReason::Other => problem("Other".into()),
            MotorFailReason::Unknown(code) => problem(format!("Unknown ({code})")),
        })
    });
    failure(Channel::CameraStorageState, &|f| {
        f.camera.sd_card_state.map(|state| match state {
            SDCardState::Normal | SDCardState::Initialize => off(),
            SDCardState::NoCard => problem("No card".into()),
            SDCardState::InvalidCard => problem("Invalid card".into()),
            SDCardState::WriteProtected => problem("Write protected".into()),
            SDCardState::Unformatted => problem("Unformatted".into()),
            SDCardState::Formatting => problem("Formatting".into()),
            SDCardState::IllegalFileSys => problem("Bad file system".into()),
            SDCardState::Busy => problem("Busy".into()),
            SDCardState::Full => problem("Full".into()),
            SDCardState::LowSpeed => problem("Slow card".into()),
            SDCardState::IndexMax => problem("File index full".into()),
            SDCardState::SuggestFormat => problem("Format advised".into()),
            SDCardState::Repairing => problem("Repairing".into()),
            SDCardState::Unknown(code) => unknown(code),
        })
    });
    add(Channel::SignalLostAction, &|f| {
        f.rc.fail_safe_action.map(|action| match action {
            FailSafeProtectionType::GoHome => {
                StateValue::new("Return home", StateCategory::ReturnHome)
            }
            FailSafeProtectionType::Landing => StateValue::new("Land", StateCategory::Landing),
            FailSafeProtectionType::Hover => other("Hover"),
            FailSafeProtectionType::Unknown(code) => unknown(code),
        })
    });

    // Flags: only those that were on at least once
    let flags: [(Flag, FrameFlag); 18] = [
        (Flag::CompassError, |f| f.osd.is_compass_error),
        (Flag::Vibrating, |f| f.osd.is_vibrating),
        (Flag::OutOfLimit, |f| f.osd.is_out_of_limit),
        (Flag::MotorBlocked, |f| f.osd.is_motor_blocked),
        (Flag::InsufficientThrust, |f| f.osd.is_not_enough_force),
        (Flag::LowBattery, |f| f.battery.is_low_warning),
        (Flag::CriticalBattery, |f| f.battery.is_serious_low_warning),
        (Flag::AvoidingObstacle, |f| f.vision.is_avoiding_obstacle),
        (Flag::ObstacleBraking, |f| f.vision.is_braking),
        (Flag::NearDistanceLimit, |f| f.home.is_near_distance_limit),
        (Flag::NearHeightLimit, |f| f.home.is_near_height_limit),
        (Flag::AtDistanceLimit, |f| f.vision.is_at_distance_limit),
        (Flag::AscentLimited, |f| {
            f.vision.is_ascent_limited_by_obstacle
        }),
        (Flag::LandingConfirmation, |f| {
            f.vision.is_landing_confirmation_needed
        }),
        (Flag::AccelerometerOverRange, |f| {
            f.osd.is_accelerometer_over_range
        }),
        (Flag::BarometerFailure, |f| f.osd.is_barometer_dead_in_air),
        (Flag::PropellerFellOff, |f| f.osd.is_propeller_catapult),
        (Flag::GimbalStuck, |f| f.gimbal.is_stuck),
    ];
    for (flag, on) in flags {
        if frames.iter().any(on) {
            add(Channel::Flag(flag), &|f| Some(StateValue::bool(on(f))));
        }
    }
    map
}

/// The cameras or the gimbals: the first with the serial number the log has, a second one when
/// its version is known and differs, as two alike write the same twice
fn devices(serial: Option<String>, [first, second]: [Option<String>; 2]) -> Vec<Device> {
    let second = second.filter(|version| Some(version) != first.as_ref());
    let devices = [
        Device {
            model: None,
            serial,
            firmware: first,
        },
        Device {
            model: None,
            serial: None,
            firmware: second,
        },
    ];
    devices.into_iter().filter_map(Device::known).collect()
}

/// The words of a name in camel case, the first capitalized: `IMUNeedCalibration` is
/// `IMU need calibration`
fn words(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let previous = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1);
        // A capital starts a word after a lowercase letter, or before one in an acronym
        let starts = c.is_uppercase()
            && previous.is_some_and(|p| {
                p.is_lowercase() || (p.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
            });
        if starts || words.is_empty() {
            words.push(String::new());
        }
        words.last_mut().unwrap().push(*c);
    }
    words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            let acronym = word.len() > 1 && word.chars().all(|c| c.is_uppercase());
            if index == 0 || acronym {
                word.clone()
            } else {
                word.to_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the aircraft did by itself, worth an event: none for the actions the pilot asked for
/// (takeoff, return home, landing), the end of a return, and the landing as the pilot holds the
/// throttle down near the ground
fn automatic_action(action: FlightAction) -> Option<(&'static str, Severity)> {
    use FlightAction::*;
    use Severity::{Caution, Critical, Info, Warning};
    Some(match action {
        WarningPowerGoHome => ("Return home: low battery", Caution),
        WarningPowerLanding => ("Landing: low battery", Caution),
        SmartPowerGoHome => ("Return home: just enough battery", Caution),
        SmartPowerLanding => ("Landing: just enough battery", Caution),
        LowVoltageGoHome => ("Return home: low voltage", Critical),
        LowVoltageLanding => ("Landing: low voltage", Critical),
        SeriousLowVoltageLanding => ("Landing: critical voltage", Critical),
        OutOfControlGoHome => ("Return home: signal lost", Warning),
        AvoidGroundLanding => ("Landing: avoiding the ground", Warning),
        AirportAvoidLanding => ("Landing: airport nearby", Warning),
        TooCloseGoHomeLanding => ("Landing: too close to home to return", Info),
        TooFarGoHomeLanding => ("Landing: too far to return home", Critical),
        GoHomeAvoid => ("Return home: avoiding an obstacle", Warning),
        BatteryForceLanding => ("Forced landing: battery", Critical),
        MCProtectGoHome => ("Return home: flight controller protection", Warning),
        MotorblockLanding => ("Landing: motor blocked", Critical),
        AppRequestForceLanding => ("Forced landing: asked by the app", Warning),
        FakeBatteryLanding => ("Landing: battery not genuine", Critical),
        RTHComingObstacleLanding => ("Landing: obstacle on the way home", Warning),
        IMUErrorRTH => ("Return home: IMU error", Critical),
        _ => return Option::None,
    })
}

/// A value the parser doesn't name, with its code
fn unknown(code: u8) -> StateValue {
    StateValue::new(format!("Unknown ({code})"), StateCategory::Other).with_code(i64::from(code))
}

/// A flight mode, with the name the DJI apps show and its generic category. The modes the apps
/// show under one name are one value: P-GPS covers three of them.
pub(crate) fn flight_mode(mode: FlightMode) -> StateValue {
    use FlightMode::*;
    use StateCategory::{Attitude, Automatic, Landing, Positioning, ReturnHome, Sport, Takeoff};
    let (label, category) = match mode {
        Manual => ("Manual", StateCategory::Manual),
        PreManual => ("Pre-manual", StateCategory::Manual),
        Atti | AttiCourseLock | AttiHover | AttiLimited => ("Atti", Attitude),
        Hover | GPSBlake | GPSAtti => ("P-GPS", Positioning),
        Normal => ("Normal", Positioning),
        GPSSport | FlightMode::Sport => ("Sport", Sport),
        Tripod => ("Tripod", Positioning),
        Cinematic => ("Cine", Positioning),
        GPSNovice => ("Beginner", Positioning),
        GPSGentle => ("Gentle", Positioning),
        GPSAttiWristband => ("Wristband", Positioning),
        Joystick => ("Joystick", Positioning),
        FPV => ("FPV", Positioning),
        GPSCourseLock => ("Course lock", Automatic),
        GPSHomeLock => ("Home lock", Automatic),
        GPSHotPoint | POI => ("POI", Automatic),
        GPSWaypoint => ("Waypoints", Automatic),
        GPSFollowMe => ("Follow me", Automatic),
        ActiveTrack => ("ActiveTrack", Automatic),
        TrackHeadlock | QuickShot => ("QuickShot", Automatic),
        SmartTrack => ("Smart track", Automatic),
        TapFly => ("TapFly", Automatic),
        Draw => ("Draw", Automatic),
        Pano => ("Pano", Automatic),
        Timelapse => ("Timelapse", Automatic),
        TerrainTracking => ("Terrain follow", Automatic),
        Farming => ("Farming", Automatic),
        ClickGo => ("Click and go", Automatic),
        PalmControl => ("Palm control", Automatic),
        MasterShots => ("MasterShots", Automatic),
        EngineStart | AssistedTakeoff | AutoTakeoff => ("Takeoff", Takeoff),
        AutoLanding | AttiLanding | ConfirmLanding | MotorStopLanding => ("Landing", Landing),
        GoHome => ("Go home", ReturnHome),
        Unknown(code) => return unknown(code),
    };
    StateValue::new(label, category)
}

/// The step of a return to home; on standby outside of one
fn return_home(status: GoHomeStatus) -> StateValue {
    let label = match status {
        GoHomeStatus::Standby => return StateValue::new("Standby", StateCategory::Off),
        GoHomeStatus::Preascending => "Preascending",
        GoHomeStatus::Align => "Aligning",
        GoHomeStatus::Ascending => "Ascending",
        GoHomeStatus::Cruise => "Cruising",
        GoHomeStatus::Braking => "Braking",
        GoHomeStatus::Bypassing => "Bypassing",
        GoHomeStatus::Unknown(code) => return unknown(code),
    };
    StateValue::new(label, StateCategory::On)
}

fn events(frames: &[Frame]) -> Vec<Event> {
    let mut events = Vec::new();
    // The photos of a series, one a frame, are one event
    let mut photos: Vec<Event> = Vec::new();
    let event = |t: f64, kind, severity, message: Option<&str>| Event {
        t,
        kind,
        severity,
        message: message.map(str::to_owned),
        value: None,
        count: 1,
        origin: EventOrigin::Recorded,
    };
    let mut push = |t: f64, kind, severity, message: Option<&str>| {
        events.push(event(t, kind, severity, message))
    };
    let mut previous: Option<&Frame> = None;
    for frame in frames {
        let t = frame.custom.time;
        // The parser resets tips, warnings and the photo flag at each frame
        // The parser joins the messages of a frame with `; `: each is an event
        for tip in messages(&frame.app.tip) {
            push(t, EventKind::Message, Severity::Info, Some(&tip));
        }
        for warning in messages(&frame.app.warn) {
            push(t, EventKind::Message, Severity::Warning, Some(&warning));
        }
        if frame.camera.is_photo {
            match photos.last_mut() {
                Some(first) if frame.camera.continues_series => first.count += 1,
                _ => photos.push(event(t, EventKind::Photo, Severity::Info, None)),
            }
        }
        // The action holds until the next one: an event when it changes
        let action = |f: &Frame| f.osd.flight_action.and_then(automatic_action);
        if let Some((message, severity)) = action(frame) {
            if previous.and_then(action).map(|(before, _)| before) != Some(message) {
                push(t, EventKind::AutomaticAction, severity, Some(message));
            }
        }
        previous = Some(frame);
    }
    events.extend(photos);
    let bar = status_bar(
        frames
            .iter()
            .map(|f| (f.custom.time, f.app.status.as_deref(), f.app.status_level)),
        &events,
    );
    events.extend(bar);
    events
}

/// The messages of the app's status bar: those it shows as serious, and the countdowns, such as
/// the return to home's. The rest is the normal state, such as "In flight".
fn status_bar<'a>(
    frames: impl Iterator<Item = (f64, Option<&'a str>, Option<u8>)>,
    shown: &[Event],
) -> Vec<Event> {
    /// The level from which a message is a warning: as for the other messages
    const SERIOUS: u8 = 2;
    /// A message that comes back sooner is the same one, taking turns with another, in seconds
    const SAME: f64 = 30.0;
    /// The app often shows the same among its warnings, with more to say, this close, in seconds
    const TOGETHER: f64 = 10.0;

    struct Shown {
        from: f64,
        to: f64,
        text: String,
        level: u8,
        countdown: bool,
    }
    let mut messages: Vec<Shown> = Vec::new();
    let mut last = None;
    for (t, text, level) in frames {
        if let (Some(message), true) = (messages.last_mut(), last == Some((text, level))) {
            message.to = t;
            continue;
        }
        last = Some((text, level));
        // An empty one too, to tell when the one before ended
        let text = text.unwrap_or_default();
        let (text, countdown) = match without_countdown(text) {
            Some(text) => (text, true),
            None => (text, false),
        };
        messages.push(Shown {
            from: t,
            to: t,
            text: text.split_whitespace().collect::<Vec<_>>().join(" "),
            level: level.unwrap_or_default(),
            countdown,
        });
    }

    // Before the position is found, the app shows its normal state as serious
    let normal = |text: &str| {
        let mut same = messages.iter().filter(|m| m.text == text && !m.countdown);
        same.any(|m| m.level < SERIOUS)
    };
    let mut events: Vec<Event> = Vec::new();
    let mut until: BTreeMap<&str, f64> = BTreeMap::new();
    for message in &messages {
        let text = message.text.as_str();
        let serious = message.level >= SERIOUS && !normal(text);
        if text.is_empty() || !(serious || message.countdown) {
            continue;
        }
        let before = until.insert(text, message.to);
        let same = before.is_some_and(|before| message.from - before < SAME);
        let among_others = shown.iter().any(|event| {
            let says = |m: &String| {
                let words: Vec<_> = m.split_whitespace().collect();
                words.join(" ").to_lowercase()
            };
            event.kind == EventKind::Message
                && (event.t - message.from).abs() < TOGETHER
                && event
                    .message
                    .as_ref()
                    .is_some_and(|m| says(m).starts_with(&text.to_lowercase()))
        });
        if same || among_others {
            continue;
        }
        events.push(Event {
            t: message.from,
            kind: EventKind::Message,
            severity: if serious {
                Severity::Warning
            } else {
                Severity::Info
            },
            message: Some(text.to_owned()),
            value: None,
            count: 1,
            origin: EventOrigin::Recorded,
        });
    }
    events
}

/// The text before its countdown, "Auto returning to home..." of "Auto returning to home...(14s)"
fn without_countdown(text: &str) -> Option<&str> {
    let (text, seconds) = text.trim_end().strip_suffix("s)")?.rsplit_once('(')?;
    let number = !seconds.is_empty() && seconds.bytes().all(|b| b.is_ascii_digit());
    number.then(|| text.trim_end())
}

/// The ADS-B reports, at the frames that read one. In logs of versions 8 and 11, the last
/// character of the first ICAO address of a record is often overwritten by the end of the record,
/// with any byte: the first aircraft takes the address of the nearest one seen in the last
/// seconds with the same first five characters.
fn traffic(frames: &[Frame]) -> Vec<TrafficReport> {
    /// How long an aircraft seen can lend its address
    const RECENT: f64 = 10.0;
    let mut reports: Vec<TrafficReport> = Vec::new();
    for frame in frames.iter().filter(|f| !f.adsb.is_empty()) {
        let t = frame.custom.time;
        let recent: Vec<&Traffic> = reports
            .iter()
            .rev()
            .take_while(|r| t - r.t <= RECENT)
            .flat_map(|r| r.records.iter())
            .collect();
        let aircraft = frame
            .adsb
            .iter()
            .enumerate()
            // Without a position, it can't be drawn nor followed
            .filter(|(_, a)| a.latitude != 0.0 || a.longitude != 0.0)
            .map(|(index, a)| {
                let raw = a.icao.to_ascii_lowercase();
                let prefix: String = raw.chars().take(5).collect();
                let nearest = || {
                    recent
                        .iter()
                        .filter(|seen| seen.id.starts_with(&prefix))
                        .min_by(|x, y| {
                            let d = |s: &Traffic| {
                                (s.latitude - a.latitude).hypot(s.longitude - a.longitude)
                            };
                            d(x).total_cmp(&d(y))
                        })
                        .map(|seen| seen.id.clone())
                };
                let id = if index == 0 {
                    nearest().unwrap_or(raw)
                } else {
                    raw
                };
                Traffic {
                    id,
                    id_type: TrafficId::Icao,
                    source: Some(TrafficSource::AdsB),
                    latitude: a.latitude,
                    longitude: a.longitude,
                    height_above_drone: Some(f64::from(a.relative_altitude)),
                    // The only reference of the model: the ellipsoid is tens of meters away from it
                    altitude_msl: a
                        .altitude
                        .filter(|_| a.altitude_type == Some(AltitudeType::SeaLevel))
                        .map(f64::from),
                    heading: Some(f64::from(yaw(a.heading))),
                    horizontal_speed: a.speed.map(f64::from),
                    distance: Some(f64::from(a.distance)),
                    severity: Some(collision_risk(a.warning_level)),
                }
            })
            .collect();
        reports.push(TrafficReport {
            t,
            records: aircraft,
        });
    }
    // An address still broken: the one of the log with the same first five characters, when a
    // single one has them; else its broken character shown as `?`
    let is_address = |icao: &str| icao.len() == 6 && icao.chars().all(|c| c.is_ascii_hexdigit());
    let addresses: std::collections::BTreeSet<String> = reports
        .iter()
        .flat_map(|r| r.records.iter())
        .map(|a| a.id.clone())
        .filter(|icao| is_address(icao))
        .collect();
    for aircraft in reports.iter_mut().flat_map(|r| r.records.iter_mut()) {
        if is_address(&aircraft.id) {
            continue;
        }
        let prefix: String = aircraft.id.chars().take(5).collect();
        let mut same = addresses.iter().filter(|icao| icao.starts_with(&prefix));
        aircraft.id = match (same.next(), same.next()) {
            (Some(icao), None) => icao.clone(),
            _ => {
                aircraft.id_type = TrafficId::Other;
                format!("{prefix}?")
            }
        };
    }
    reports
}

/// The risk of an aircraft around from its level of warning, 0 to 4: from 2 the app tells to
/// descend, and from 3 the aircraft is about to pass very close
fn collision_risk(level: u8) -> Severity {
    match level {
        0 | 1 => Severity::Info,
        2 => Severity::Warning,
        _ => Severity::Critical,
    }
}

/// The messages the parser joined in one text, but the changes of flight mode it adds itself
/// under the names of its enum: the model finds them under the names the apps show
fn messages(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split("; ")
        .map(str::trim)
        .filter(|m| !m.starts_with("Flight mode changed to "))
        .map(with_title)
        .filter(|m| !m.is_empty())
}

/// A message as one text: the app records the title and the text of its dialogs as
/// `title__text`. A title that only tells it is a tip or a warning is left out.
fn with_title(message: &str) -> String {
    const GENERIC: [&str; 3] = ["Tips", "Warning", "提示"];
    let Some((title, text)) = message.split_once("__") else {
        return message.to_owned();
    };
    let (title, text) = (title.trim(), text.trim());
    if text.is_empty() {
        title.to_owned()
    } else if title.is_empty() || GENERIC.iter().any(|g| title.eq_ignore_ascii_case(g)) {
        text.to_owned()
    } else if title.ends_with(['.', '!', '?', ':', '。', '！', '？', '：']) {
        format!("{title} {text}")
    } else {
        format!("{title}: {text}")
    }
}

/// The model of the aircraft under its commercial name, none when the log has none. Flights are
/// grouped by it: a name given here never changes, whatever the parser calls the model.
fn model(product: &ProductType) -> Option<String> {
    let name = match product {
        ProductType::None => return None,
        ProductType::Inspire1 => "Inspire 1",
        ProductType::Phantom3Standard => "Phantom 3 Standard",
        ProductType::Phantom3Advanced => "Phantom 3 Advanced",
        ProductType::Phantom3Pro => "Phantom 3 Pro",
        ProductType::OSMO => "Osmo",
        ProductType::Matrice100 => "Matrice 100",
        ProductType::Phantom4 => "Phantom 4",
        ProductType::LB2 => "Lightbridge 2",
        ProductType::Inspire1Pro => "Inspire 1 Pro",
        ProductType::A3 => "A3",
        ProductType::Matrice600 => "Matrice 600",
        ProductType::Phantom34K => "Phantom 3 4K",
        ProductType::MavicPro => "Mavic Pro",
        ProductType::ZenmuseXT => "Zenmuse XT",
        ProductType::Inspire1RAW => "Inspire 1 RAW",
        ProductType::A2 => "A2",
        ProductType::Inspire2 => "Inspire 2",
        ProductType::OSMOPro => "Osmo Pro",
        ProductType::OSMORaw => "Osmo RAW",
        ProductType::OSMOPlus => "Osmo Plus",
        ProductType::Mavic => "Mavic",
        ProductType::OSMOMobile => "Osmo Mobile",
        ProductType::OrangeCV600 => "Orange CV600",
        ProductType::Phantom4Pro => "Phantom 4 Pro",
        ProductType::N3FC => "N3",
        ProductType::Spark => "Spark",
        ProductType::Matrice600Pro => "Matrice 600 Pro",
        ProductType::Phantom4Advanced => "Phantom 4 Advanced",
        ProductType::Phantom3SE => "Phantom 3 SE",
        ProductType::AG405 => "AG405",
        ProductType::Matrice200 => "Matrice 200",
        ProductType::Matrice210 => "Matrice 210",
        ProductType::Matrice210RTK => "Matrice 210 RTK",
        ProductType::MavicAir => "Mavic Air",
        ProductType::Mavic2 => "Mavic 2",
        ProductType::Phantom4ProV2 => "Phantom 4 Pro V2",
        ProductType::Phantom4RTK => "Phantom 4 RTK",
        ProductType::Phantom4Multispectral => "Phantom 4 Multispectral",
        ProductType::Mavic2Enterprise => "Mavic 2 Enterprise",
        ProductType::MavicMini => "Mavic Mini",
        ProductType::Matrice200V2 => "Matrice 200 V2",
        ProductType::Matrice210V2 => "Matrice 210 V2",
        ProductType::Matrice210RTKV2 => "Matrice 210 RTK V2",
        ProductType::MavicAir2 => "Mavic Air 2",
        ProductType::Matrice300RTK => "Matrice 300 RTK",
        ProductType::FPV => "FPV",
        ProductType::MavicAir2S => "Air 2S",
        ProductType::Mini2 => "Mini 2",
        ProductType::Mavic3 => "Mavic 3",
        ProductType::MiniSE => "Mini SE",
        ProductType::Mini3Pro => "Mini 3 Pro",
        ProductType::Mavic3Pro => "Mavic 3 Pro",
        ProductType::Mini3 => "Mini 3",
        ProductType::Mini2SE => "Mini 2 SE",
        ProductType::Matrice30 => "Matrice 30",
        ProductType::Mavic3Enterprise => "Mavic 3 Enterprise",
        ProductType::Avata => "Avata",
        ProductType::Mini4Pro => "Mini 4 Pro",
        ProductType::Mavic4Pro => "Mavic 4 Pro",
        ProductType::Mini5Pro => "Mini 5 Pro",
        ProductType::Matrice4 => "Matrice 4",
        ProductType::Avata2 => "Avata 2",
        ProductType::Neo2 => "Neo 2",
        ProductType::LitoX1 => "Lito X1",
        ProductType::Matrice350RTK => "Matrice 350 RTK",
        ProductType::Matrice4D => "Matrice 4D",
        ProductType::Matrice400 => "Matrice 400",
        ProductType::Neo => "Neo",
        ProductType::Flip => "Flip",
        ProductType::Air3S => "Air 3S",
        ProductType::Unknown(code) => return Some(format!("Unknown ({code})")),
    };
    Some(name.to_owned())
}

/// The app that recorded the flight, which the recent logs tell by its kind, and the system it ran
/// on, which DJI Fly doesn't tell
fn app(log: &DJILog, version: Option<String>) -> App {
    let platform = &log.details.app_platform;
    let system = match platform {
        Platform::DJIFly => None,
        Platform::IOS => Some("iOS".to_owned()),
        Platform::Android => Some("Android".to_owned()),
        Platform::Windows => Some("Windows".to_owned()),
        Platform::Mac => Some("macOS".to_owned()),
        Platform::Linux => Some("Linux".to_owned()),
        Platform::Unknown(code) => Some(format!("Unknown ({code})")),
    };
    // The first request has the kind of app the log tells: DJI Fly for one it doesn't know
    let kind = match log.version {
        13.. => log.keychains_requests().ok(),
        _ => None,
    };
    let kind = kind.and_then(|requests| Some(Department::from(requests.first()?.department)));
    let name = match platform {
        Platform::DJIFly => Some("DJI Fly"),
        _ => kind.and_then(app_name),
    };
    App {
        name: name.map(str::to_owned),
        platform: system,
        version,
    }
}

fn app_name(kind: Department) -> Option<&'static str> {
    Some(match kind {
        Department::DJIFly => "DJI Fly",
        Department::DJIGO => "DJI GO",
        Department::DJIPilot => "DJI Pilot",
        Department::GSPro => "DJI GS Pro",
        Department::Terra => "DJI Terra",
        // Made with DJI's tools by others, such as Dronelink: the log doesn't tell which
        Department::SDK => "Third-party app",
        _ => return None,
    })
}

/// A serial number, none when it is empty or repeats one character: the zeros some logs have in its
/// place are the same for aircraft of different models, which would pass for one
fn serial_number(value: &str) -> Option<String> {
    let value = value.trim();
    let first = value.chars().next()?;
    value.chars().any(|c| c != first).then(|| value.to_owned())
}

fn meta(log: &DJILog, frames: &[Frame]) -> LogMeta {
    let details = &log.details;
    let text = |value: &str| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    // The last serial the frames carry, then the one of the details
    let serial = |get: fn(&Frame) -> &Option<String>| {
        frames
            .iter()
            .rev()
            .find_map(|f| get(f).as_deref().and_then(serial_number))
    };
    let last = |get: fn(&Frame) -> Option<u32>| frames.iter().rev().find_map(get);
    // The last firmware version the frames carry; 0.0.0.0 is none
    let firmware = |get: fn(&Frame) -> &Option<String>| {
        frames.iter().rev().find_map(|f| {
            get(f)
                .as_deref()
                .and_then(text)
                .filter(|version| version.chars().any(|c| c.is_ascii_digit() && c != '0'))
        })
    };

    let two_packs = frames.iter().any(|f| f.battery2.voltage.is_some());
    let batteries = if two_packs {
        [
            (1u8, (|f: &Frame| &f.battery1) as fn(&Frame) -> &_),
            (2, |f: &Frame| &f.battery2),
        ]
        .into_iter()
        .map(|(pack, get)| BatteryInfo {
            id: BatteryId::Pack(pack),
            serial: if pack == 1 {
                serial(|f| &f.serial.battery1)
            } else {
                serial(|f| &f.serial.battery2)
            },
            cell_count: frames
                .iter()
                .rev()
                .find_map(|f| get(f).cell_voltages.as_ref().map(|c| c.len() as u8)),
            cycle_count: frames
                .iter()
                .rev()
                .find_map(|f| get(f).cycle_count.map(u32::from)),
            full_capacity: frames.iter().rev().find_map(|f| get(f).full_capacity),
            health: frames.iter().rev().find_map(|f| get(f).life),
            firmware: if pack == 1 {
                firmware(|f| &f.firmware.battery1)
            } else {
                firmware(|f| &f.firmware.battery2)
            },
        })
        .collect()
    } else {
        vec![BatteryInfo {
            id: BatteryId::Total,
            serial: serial(|f| &f.serial.battery1),
            cell_count: frames
                .iter()
                .rev()
                .map(|f| f.battery.cell_num)
                .find(|n| *n > 0),
            cycle_count: last(|f| f.battery.cycle_count.map(u32::from)),
            full_capacity: last(|f| Some(f.battery.full_capacity).filter(|c| *c > 0)),
            health: frames.iter().rev().find_map(|f| f.battery.life),
            firmware: firmware(|f| &f.firmware.battery1),
        }]
    };

    let location = [
        &details.sub_street,
        &details.street,
        &details.city,
        &details.area,
    ]
    .into_iter()
    .filter_map(|part| text(part))
    // Without address, the app writes its loading message
    .filter(|part| part != "Map Loading")
    // Nor a part with only separators in it
    .filter(|part| part.chars().any(char::is_alphanumeric))
    .fold(Vec::<String>::new(), |mut parts, part| {
        if !parts.contains(&part) {
            parts.push(part);
        }
        parts
    })
    .join(", ");
    let positive = |value: f64| (value > 0.0).then_some(value);

    LogMeta {
        source: Source {
            format: DjiImporter.id().to_owned(),
            format_name: Some(DjiImporter.format().to_owned()),
            format_version: Some(log.version.to_string()),
            importer: crate::IMPORTER.to_owned(),
            sha256: None,
            recorded_by: Some(RecordedBy::App),
            rounded: false,
        },
        aircraft: Aircraft {
            name: text(&details.aircraft_name),
            manufacturer: Some("DJI".to_owned()),
            model: model(&details.product_type),
            serial: serial(|f| &f.serial.aircraft).or_else(|| serial_number(&details.aircraft_sn)),
            firmware: firmware(|f| &f.firmware.aircraft),
            airframe: None,
        },
        remote: Device {
            model: None,
            serial: serial(|f| &f.serial.remote_controller)
                .or_else(|| serial_number(&details.rc_sn)),
            firmware: firmware(|f| &f.firmware.remote_controller),
        }
        .known(),
        cameras: devices(
            serial_number(&details.camera_sn),
            [
                firmware(|f| &f.firmware.camera1),
                firmware(|f| &f.firmware.camera2),
            ],
        ),
        gimbals: devices(
            None,
            [
                firmware(|f| &f.firmware.gimbal1),
                firmware(|f| &f.firmware.gimbal2),
            ],
        ),
        batteries,
        app: Some(app(log, text(&details.app_version))),
        address: text(&location),
        utc_offset: None,
        reported: Some(Reported {
            duration: positive(details.total_time),
            distance_traveled: positive(f64::from(details.total_distance)),
            max_height: positive(f64::from(details.max_height)),
            max_horizontal_speed: positive(f64::from(details.max_horizontal_speed)),
            max_vertical_speed: positive(f64::from(details.max_vertical_speed)),
            photos: u32::try_from(details.capture_num).ok(),
            video_time: positive(details.video_time as f64),
        }),
        tuning: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_are_named_by_their_kind() {
        let name = |kind: u8| app_name(Department::from(kind));
        assert_eq!(name(1), Some("Third-party app"));
        assert_eq!(name(7), Some("DJI Pilot"));
        assert_eq!(name(200), None);
    }

    #[test]
    fn the_titles_of_the_messages_are_joined_to_their_text() {
        let read = |text: &str| messages(text).collect::<Vec<_>>();
        assert_eq!(read("Tips__Taking Off"), ["Taking Off"]);
        assert_eq!(read("提示__开始自动返航"), ["开始自动返航"]);
        assert_eq!(
            read("Warning__Return home now.; Precision Landing__Locating Landing Point"),
            [
                "Return home now.",
                "Precision Landing: Locating Landing Point"
            ]
        );
        assert_eq!(
            read("Fly with caution.__Another aircraft is too close."),
            ["Fly with caution. Another aircraft is too close."]
        );
        assert_eq!(read("Compass abnormal__"), ["Compass abnormal"]);
        assert_eq!(read("No title"), ["No title"]);
        assert!(read("; Flight mode changed to Sport").is_empty());
    }

    #[test]
    fn sniff_reads_the_version_of_the_prefix() {
        let mut head = vec![0u8; PREFIX_SIZE];
        head[10] = 14;
        assert_eq!(
            DjiImporter.sniff("DJIFlightRecord.txt", &head),
            Confidence::Sure
        );
        assert_eq!(DjiImporter.sniff("flight.bin", &head), Confidence::Maybe);
        head[10] = 0;
        assert_eq!(
            DjiImporter.sniff("DJIFlightRecord.txt", &head),
            Confidence::No
        );
        assert_eq!(DjiImporter.sniff("a.txt", b"short"), Confidence::No);
    }

    fn frame(latitude: f64, longitude: f64, time: f64, date_time: Option<&str>) -> Frame {
        let mut frame = Frame::default();
        frame.osd.latitude = latitude;
        frame.osd.longitude = longitude;
        frame.osd.height = 2.25;
        frame.home.altitude = 150.0;
        frame.osd.altitude = 152.25;
        frame.custom.time = time;
        if let Some(date_time) = date_time {
            frame.custom.date_time = date_time.parse().unwrap();
        }
        frame
    }

    fn date_times(frames: &[Frame], details: &Details) -> Vec<Option<String>> {
        let (start, t) = timeline(frames, details);
        let date_time =
            |t: f64| start.map(|start| start + SignedDuration::from_micros((t * 1e6) as i64));
        t.iter()
            .map(|t| date_time(*t).map(|d| d.to_string()))
            .collect()
    }

    #[test]
    fn the_status_bar_gives_its_serious_messages_and_one_per_countdown() {
        let bar = [
            (0.0, "Ready", 2),
            (5.0, "Ready", 1),
            (10.0, "No\u{a0}position", 2),
            (13.0, "Ready", 1),
            // Two errors that take turns
            (20.0, "Battery error", 3),
            (23.0, "Cell error", 3),
            (26.0, "Battery error", 3),
            (29.0, "Cell error", 3),
            (32.0, "Ready", 1),
            (40.0, "Low battery", 3),
            (50.0, "Returning...", 1),
            (53.0, "Returning...(9s)", 1),
            (56.0, "Returning...(6s)", 1),
            (59.0, "Ready", 1),
        ];
        let shown = [Event {
            t: 41.0,
            kind: EventKind::Message,
            severity: Severity::Warning,
            message: Some("LOW battery. Land now".into()),
            value: None,
            count: 1,
            origin: EventOrigin::Recorded,
        }];
        let frames = bar
            .iter()
            .map(|&(t, text, level)| (t, Some(text), Some(level)));
        let events = status_bar(frames, &shown);
        let events: Vec<_> = events
            .iter()
            .map(|e| (e.t, e.message.as_deref().unwrap(), e.severity))
            .collect();
        assert_eq!(
            events,
            [
                (10.0, "No position", Severity::Warning),
                (20.0, "Battery error", Severity::Warning),
                (23.0, "Cell error", Severity::Warning),
                (53.0, "Returning...", Severity::Info),
            ]
        );
    }

    #[test]
    fn a_temperature_is_missing_until_the_battery_sends_one() {
        let mended = |mut temperatures: Vec<f32>| {
            leave_out_zeros_before_the_first(&mut temperatures);
            temperatures
                .iter()
                .map(|t| (!t.is_nan()).then_some(*t))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            mended(vec![f32::NAN, 0.0, 0.0, 34.0, 0.0]),
            [None, None, None, Some(34.0), Some(0.0)]
        );
        // In the cold, it comes from 0
        assert_eq!(
            mended(vec![0.0, -0.1, -0.2]),
            [Some(0.0), Some(-0.1), Some(-0.2)]
        );
    }

    #[test]
    fn a_charge_is_missing_until_the_battery_sends_one_and_0_at_the_end() {
        let frames = [0, 0, 70, 69, 0].map(|charge| {
            let mut frame = frame(45.0, 6.0, 0.0, None);
            frame.battery.voltage = 24.0;
            frame.battery.charge_level = charge;
            frame.battery2.charge_level = Some(charge);
            frame
        });
        let map = series(&frames);
        for battery in [BatteryId::Total, BatteryId::Pack(2)] {
            let channel = Channel::Battery(battery, BatteryChannel::ChargeLevel);
            let Some(Values::F32(values)) = map.get(&channel) else {
                panic!("no charge of {battery:?}");
            };
            assert!(values[0].is_nan() && values[1].is_nan());
            assert_eq!(values[2..], [70.0, 69.0, 0.0]);
        }
    }

    #[test]
    fn frames_have_the_date_of_the_first_frame_moved_by_their_time() {
        let frames = [
            frame(0.0, 0.0, 0.0, None),
            frame(48.8566, 2.3522, 0.1, Some("2024-09-08T12:54:46.150Z")),
            // The date of the records can go back, not the time of the frames
            frame(48.8567, 2.3524, 0.2, Some("2024-09-08T12:54:46.140Z")),
        ];

        let dates = date_times(&frames, &Details::default());

        assert_eq!(
            dates,
            [
                Some("2024-09-08T12:54:46.05Z".into()),
                Some("2024-09-08T12:54:46.15Z".into()),
                Some("2024-09-08T12:54:46.25Z".into()),
            ]
        );
    }

    #[test]
    fn frames_without_date_take_the_start_time() {
        let details = Details {
            start_time: "2024-09-08T12:54:46Z".parse().unwrap(),
            ..Details::default()
        };
        let frames = [frame(48.8566, 2.3522, 1.5, None)];

        assert_eq!(
            date_times(&frames, &details),
            [Some("2024-09-08T12:54:47.5Z".into())]
        );
        assert_eq!(date_times(&frames, &Details::default()), [None]);
    }

    #[test]
    fn frames_before_the_home_point_take_its_first_altitude() {
        let mut before_home = frame(48.8566, 2.3522, 0.0, None);
        before_home.home.altitude = 0.0;
        before_home.osd.altitude = before_home.osd.height;
        let frames = [before_home, frame(48.8566, 2.3522, 0.1, None)];

        let channels = series(&frames);

        let altitude = &channels[&Channel::AltitudeMsl];
        assert!(altitude.iter().all(|a| a == 152.25));
        // Without position, the latitude is missing
        let latitude =
            &series(&[frame(0.0, 0.0, 0.0, None), frame(1.0, 2.0, 0.1, None)])[&Channel::Latitude];
        assert!(latitude.get(0).is_nan() && latitude.get(1) == 1.0);
        // Nor with values a hair from 0
        let latitude = &series(&[frame(-1e-7, 1e-8, 0.0, None), frame(1.0, 2.0, 0.1, None)])
            [&Channel::Latitude];
        assert!(latitude.get(0).is_nan());
    }

    #[test]
    fn the_pilot_s_fixes_out_of_reach_are_left_out() {
        let at = |t: f64, position: Option<(f64, f64)>| {
            let mut frame = frame(0.0, 0.0, t, None);
            frame.app.latitude = position.map(|p| p.0);
            frame.app.longitude = position.map(|p| p.1);
            frame
        };
        let here = Some((18.0716, -65.7990));
        let near = Some((18.0717, -65.7991));
        // An old fix, 10 km away, then a coarse one, 1.3 km away
        let far = Some((18.1716, -65.7990));
        let coarse = Some((18.0826, -65.8016));
        let frames = [
            at(0.0, far),
            at(10.0, here),
            at(20.0, near),
            at(30.0, coarse),
            at(40.0, here),
            at(50.0, None),
        ];
        assert_eq!(
            pilot_positions(&frames),
            [None, here, near, None, here, None]
        );
        // Of a flight simulated on another continent, but not of one across the antimeridian
        let pilot_of = |latitude: f64, longitude: f64, pilot: (f64, f64)| {
            let mut first = at(0.0, Some(pilot));
            first.osd.latitude = latitude;
            first.osd.longitude = longitude;
            pilot_positions(&[at(0.0, Some(pilot)), first])[1]
        };
        assert_eq!(pilot_of(39.4325, -98.5904, (22.5402, 113.9476)), None);
        let taveuni = (-16.8, 179.999);
        assert_eq!(pilot_of(-16.8, -179.999, taveuni), Some(taveuni));
    }

    #[test]
    fn names_in_camel_case_become_words() {
        assert_eq!(words("IMUNeedCalibration"), "IMU need calibration");
        assert_eq!(words("CompassError"), "Compass error");
        assert_eq!(words("EscError"), "Esc error");
        assert_eq!(words("BatteryCellError"), "Battery cell error");
        assert_eq!(words("Unknown(140)"), "Unknown(140)");
    }

    #[test]
    fn an_automatic_action_is_an_event_when_it_starts() {
        let with_action = |t: f64, action: FlightAction| {
            let mut frame = frame(0.0, 0.0, t, None);
            frame.osd.flight_action = Some(action);
            frame
        };
        let frames = [
            with_action(0.0, FlightAction::RCAssistantTakeoff),
            with_action(1.0, FlightAction::LowVoltageGoHome),
            with_action(2.0, FlightAction::LowVoltageGoHome),
            with_action(3.0, FlightAction::AppAutoLanding),
        ];
        let events: Vec<(f64, Option<String>)> = events(&frames)
            .into_iter()
            .filter(|e| e.kind == EventKind::AutomaticAction)
            .map(|e| (e.t, e.message))
            .collect();
        assert_eq!(events, [(1.0, Some("Return home: low voltage".into()))]);
    }

    #[test]
    fn the_photos_of_a_series_are_one_event() {
        let photo = |t: f64, continues_series: bool| {
            let mut frame = frame(0.0, 0.0, t, None);
            frame.camera.is_photo = true;
            frame.camera.continues_series = continues_series;
            frame
        };
        let frames = [
            photo(1.0, false),
            photo(2.0, false),
            photo(2.1, true),
            frame(0.0, 0.0, 2.2, None),
            photo(2.3, true),
            photo(3.0, false),
        ];
        let events: Vec<(f64, EventKind, u32)> = events(&frames)
            .into_iter()
            .map(|e| (e.t, e.kind, e.count))
            .collect();
        let photo = EventKind::Photo;
        assert_eq!(events, [(1.0, photo, 1), (2.0, photo, 3), (3.0, photo, 1)]);
    }

    #[test]
    fn yaw_is_brought_into_0_360() {
        assert_eq!(yaw(-90.0), 270.0);
        assert_eq!(yaw(535.0), 175.0);
        assert_eq!(yaw(10.0), 10.0);
    }

    #[test]
    fn a_serial_of_one_repeated_character_is_none() {
        assert_eq!(serial_number(" 1581F5BKD "), Some("1581F5BKD".to_owned()));
        for placeholder in ["", "  ", "0", "00000000000000", "FFFF"] {
            assert_eq!(serial_number(placeholder), None, "{placeholder:?}");
        }
    }

    #[test]
    fn each_model_has_its_own_readable_name() {
        let mut names = std::collections::BTreeSet::new();
        for code in 0..=u8::MAX {
            let product = ProductType::from(code);
            let name = model(&product);
            assert_eq!(name.is_none(), product == ProductType::None);
            if let Some(name) = name {
                assert!(names.insert(name.clone()), "{name} names two models");
            }
        }
        assert_eq!(model(&ProductType::Mini4Pro).as_deref(), Some("Mini 4 Pro"));
        assert_eq!(
            model(&ProductType::Unknown(250)).as_deref(),
            Some("Unknown (250)")
        );
    }
}
