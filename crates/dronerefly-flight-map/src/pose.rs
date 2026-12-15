//! The aircraft, its home point and the obstacles around it at a time of a flight.

use dronerefly_map::geo::{mercator, Local};
use dronerefly_map::{Pose, Track};
use dronerefly_model::{Angle, Channel, Direction, FlightLog};

/// Meters within which an obstacle shows around the aircraft, and is close
const OBSTACLE_NEAR: f64 = 10.0;
const OBSTACLE_CLOSE: f64 = 4.0;

/// An obstacle near the aircraft, on one of its sides
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Meters from the aircraft
    pub distance: f64,
    /// Within 4 m
    pub close: bool,
}

/// The aircraft at a time, in the frame of the track: on the track, smoothed as it is; a ghost
/// where the log lost it, between the points around the break. `takeoff` is the height of the
/// takeoff above the sea, and `land` the land's at a place of the world.
pub fn pose_at(
    track: &Track,
    takeoff: f32,
    land: &dyn Fn([f64; 2]) -> f32,
    flight: &FlightLog,
    t: f64,
) -> Option<Pose> {
    // Where the log lost the aircraft: on the dashes across the break, its angles guessed too
    let located = track.locate(t);
    let ghost = located.is_some_and(|(_, lost)| lost.is_some());
    let value = |channel| {
        if ghost {
            flight.value_guessed_at(channel, t)
        } else {
            flight.value_at(channel, t)
        }
        .filter(|v| !v.is_nan())
    };
    let (position, floor) = match located {
        Some((position, _)) => {
            let world = track
                .origin
                .to_world(f64::from(position[0]), f64::from(position[1]));
            (position, land(world))
        }
        None => {
            let (lat, lon) = (value(Channel::Latitude)?, value(Channel::Longitude)?);
            let (x, y) = mercator(lat, lon);
            let floor = land([x, y]);
            let height = value(Channel::HeightAboveTakeoff).map_or(floor, |h| takeoff + h as f32);
            (track.origin.position(lat, lon, height), floor)
        }
    };
    let angle = |a| value(Channel::Attitude(a)).map_or(0.0, |v| (v as f32).to_radians());
    Some(Pose {
        position,
        floor,
        yaw: angle(Angle::Yaw),
        pitch: angle(Angle::Pitch),
        roll: angle(Angle::Roll),
        gimbal: value(Channel::Gimbal(Angle::Pitch))
            .zip(value(Channel::Gimbal(Angle::Yaw)))
            .map(|(pitch, yaw)| ((pitch as f32).to_radians(), (yaw as f32).to_radians())),
        ghost,
        obstacles: [None; 4],
        recording: false,
    })
}

/// The obstacles within 10 m on each side, in front, on the right, behind and on the left
pub fn obstacles_at(flight: &FlightLog, t: f64) -> [Option<Obstacle>; 4] {
    [
        Direction::Front,
        Direction::Right,
        Direction::Back,
        Direction::Left,
    ]
    .map(|direction| obstacle(flight.value_at(Channel::Obstacle(direction), t)?))
}

/// The obstacle at a distance read from the log; none past 10 m, or where the log has none
fn obstacle(distance: f64) -> Option<Obstacle> {
    (distance.is_finite() && distance <= OBSTACLE_NEAR).then_some(Obstacle {
        distance,
        close: distance <= OBSTACLE_CLOSE,
    })
}

/// The home point at a time, on the ground, in the frame of the view
pub fn home_at(
    local: &Local,
    land: &dyn Fn([f64; 2]) -> f32,
    flight: &FlightLog,
    t: f64,
) -> Option<[f32; 3]> {
    let value = |channel| flight.value_at(channel, t).filter(|v| !v.is_nan());
    let (lat, lon) = (
        value(Channel::HomeLatitude)?,
        value(Channel::HomeLongitude)?,
    );
    let (x, y) = mercator(lat, lon);
    Some(local.position(lat, lon, land([x, y])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_obstacle_shows_within_ten_meters_and_is_close_within_four() {
        assert_eq!(obstacle(12.0), None);
        assert_eq!(obstacle(f64::NAN), None);
        assert_eq!(obstacle(f64::INFINITY), None);
        let near = Obstacle {
            distance: 10.0,
            close: false,
        };
        assert_eq!(obstacle(10.0), Some(near));
        let close = Obstacle {
            distance: 4.0,
            close: true,
        };
        assert_eq!(obstacle(4.0), Some(close));
    }
}
