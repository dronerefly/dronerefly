//! The aircraft, its home point and the obstacles around it at a time of a flight.

use dronerefly_map::geo::{mercator, Local};
use dronerefly_map::math::{self, Vec3};
use dronerefly_map::view::NEAREST;
use dronerefly_map::{Eyes, Followed, Line};
use dronerefly_model::{Angle, Channel, Direction, Flight};

/// Meters within which an obstacle shows around the aircraft, and is close
const OBSTACLE_NEAR: f64 = 10.0;
const OBSTACLE_CLOSE: f64 = 4.0;

/// The aircraft at a time: where it is and how it is turned, in radians
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// In the frame of its flight's track, its height above the sea
    pub position: Vec3,
    /// The height of the land under it, above the sea
    pub floor: f32,
    /// Clockwise from the north
    pub yaw: f32,
    /// Nose up
    pub pitch: f32,
    /// Right side down
    pub roll: f32,
    /// The gimbal's pitch, up positive, its heading clockwise from the north and its roll,
    /// right side down, 0 where the log doesn't tell it: its camera's own angles, not the
    /// aircraft's. A gimbal that only tilts, as on an FPV aircraft, rolls with the aircraft
    /// angles, not the aircraft's
    pub gimbal: Option<(f32, f32, f32)>,
    /// Where the log lost the aircraft, or doesn't have it yet, and its pose is guessed: drawn as a ghost, faint and
    /// pale, without its stem
    pub ghost: bool,
    /// The nearby obstacles in front, on the right, behind and on the left: the color of an
    /// arc around the aircraft on that side, as part of it; none without one
    pub obstacles: [Option<[u8; 4]>; 4],
    /// Whether its camera records: its pinhole in the color of a recording
    pub recording: bool,
    /// How far a wing's elevons are turned, left then right, from -1 down to 1 up
    pub elevons: Option<[f32; 2]>,
}

/// Meters ahead of the aircraft its own camera looks at, and its tilt down where the log has no
/// gimbal
const CAMERA_AHEAD: f32 = 100.0;
const CAMERA_PITCH: f32 = 0.1;
/// Meters the aircraft's camera keeps above the land under it, where the aircraft would be
/// under it
const CAMERA_CLEARANCE: f32 = 1.5;

impl Pose {
    /// What a camera follows of the aircraft: where it is, in the frame of its position, and
    /// where it heads
    pub fn followed(&self) -> Followed {
        Followed {
            at: self.position,
            heading: self.yaw,
        }
    }

    /// The aircraft's own camera, as eyes in the frame of its position: in the aircraft's
    /// place, looking and rolling as its gimbal does; else fixed on the aircraft, ahead of it a
    /// little down, tilting and rolling with it. `land` is the height of the
    /// land under it, where it is there: never under it, where the log or the elevation is
    /// off, but on it, where the aircraft was.
    pub fn camera(&self, land: Option<f32>) -> Eyes {
        let (pitch, yaw, roll) = match self.gimbal {
            Some((pitch, yaw, roll)) => {
                let (yaw, pitch, roll) = upright(yaw, pitch, roll);
                (-pitch, yaw, roll)
            }
            None => {
                let (yaw, pitch, roll) = upright(self.yaw, self.pitch, self.roll);
                (CAMERA_PITCH - pitch, yaw, roll)
            }
        };
        let [east, north, height] = self.position;
        let height = land.map_or(height, |land| height.max(land + CAMERA_CLEARANCE));
        Eyes {
            at: [east, north, height],
            yaw,
            pitch,
            ahead: CAMERA_AHEAD,
            roll,
        }
    }

    /// The eyes of someone at a place of the frame of its position, looking at the aircraft:
    /// as its pilot does
    pub fn seen_from(&self, eye: Vec3) -> Eyes {
        let to = math::between(math::wide(eye), math::wide(self.position));
        Eyes {
            at: eye,
            yaw: to[0].atan2(to[1]),
            pitch: (-to[2]).atan2(to[0].hypot(to[1])),
            ahead: math::length(to).max(NEAREST),
            roll: 0.0,
        }
    }
}

/// An obstacle near the aircraft, on one of its sides
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obstacle {
    /// Meters from the aircraft
    pub distance: f64,
    /// Within 4 m
    pub close: bool,
}

/// The same turn, its pitch within a quarter turn up or down: past it, as a camera over the
/// top of a flip, a log can tell it the other way round, heading back and upside down
fn upright(yaw: f32, pitch: f32, roll: f32) -> (f32, f32, f32) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let half_turn = |angle: f32| (angle + PI).rem_euclid(TAU) - PI;
    let pitch = half_turn(pitch);
    if pitch.abs() <= FRAC_PI_2 {
        return (yaw, pitch, half_turn(roll));
    }
    let over = PI.copysign(pitch) - pitch;
    ((yaw + PI).rem_euclid(TAU), over, half_turn(roll + PI))
}

/// Angles of the log in radians, 0 for those it doesn't have
pub(crate) fn radians(angles: [Option<f64>; 3]) -> [f32; 3] {
    angles.map(|angle| {
        angle
            .filter(|v| !v.is_nan())
            .map_or(0.0, |v| (v as f32).to_radians())
    })
}

/// The aircraft at a time, in the frame of the track: on the track, smoothed as it is; a ghost
/// where the log lost it, between the points around the break. `takeoff` is the height of the
/// takeoff above the sea, and `land` the land's at a place of the world.
pub fn pose_at(
    track: &Line,
    takeoff: f32,
    land: &dyn Fn([f64; 2]) -> f32,
    flight: &Flight,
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
    // The shortest turn between the frames, smooth through a flip
    let [roll, pitch, yaw] = radians(match ghost {
        true => flight.attitude_guessed_at(t),
        false => flight.attitude_at(t),
    });
    Some(Pose {
        position,
        floor,
        yaw,
        pitch,
        roll,
        gimbal: value(Channel::Gimbal(Angle::Pitch))
            .zip(value(Channel::Gimbal(Angle::Yaw)))
            .map(|(pitch, yaw)| {
                let roll = value(Channel::Gimbal(Angle::Roll)).unwrap_or(0.0);
                [pitch, yaw, roll]
                    .map(|angle| (angle as f32).to_radians())
                    .into()
            }),
        ghost,
        obstacles: [None; 4],
        recording: false,
        elevons: flight
            .elevons_at(t)
            .map(|turns| turns.map(|turn| turn as f32)),
    })
}

/// The obstacles within 10 m on each side, in front, on the right, behind and on the left
pub fn obstacles_at(flight: &Flight, t: f64) -> [Option<Obstacle>; 4] {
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
    flight: &Flight,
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

    fn pose() -> Pose {
        Pose {
            position: [10.0, 20.0, 150.0],
            floor: 100.0,
            yaw: 1.0,
            pitch: 0.0,
            roll: 0.0,
            gimbal: None,
            ghost: false,
            obstacles: [None; 4],
            recording: false,
            elevons: None,
        }
    }

    #[test]
    fn a_camera_follows_the_aircraft_where_it_is_and_heads() {
        let followed = pose().followed();
        assert_eq!((followed.at, followed.heading), ([10.0, 20.0, 150.0], 1.0));
    }

    #[test]
    fn the_aircraft_s_camera_looks_where_its_gimbal_does_from_over_the_land() {
        // Without a gimbal: ahead of the aircraft, slightly down
        let eyes = pose().camera(Some(100.0));
        assert_eq!(eyes.at, [10.0, 20.0, 150.0]);
        assert_eq!((eyes.yaw, eyes.pitch, eyes.ahead), (1.0, 0.1, 100.0));
        // Its gimbal 30° down, turned from the aircraft: down is up for a gimbal's pitch
        let mut turned = pose();
        turned.gimbal = Some((-0.5, 2.0, 0.0));
        let eyes = turned.camera(None);
        assert_eq!((eyes.yaw, eyes.pitch), (2.0, 0.5));
        // Under the land, where the log or the elevation is off: over it
        assert_eq!(pose().camera(Some(160.0)).at[2], 161.5);
        assert_eq!(pose().camera(None).at[2], 150.0);
    }

    #[test]
    fn without_a_gimbal_the_camera_tilts_and_rolls_with_the_aircraft() {
        let nose_down = Pose {
            pitch: -0.2,
            roll: 0.3,
            ..pose()
        };

        let eyes = nose_down.camera(None);

        assert!((eyes.pitch - (CAMERA_PITCH + 0.2)).abs() < 1e-6);
        assert!((eyes.yaw - 1.0).abs() < 1e-6 && (eyes.roll - 0.3).abs() < 1e-6);
        // A gimbal holds its camera as it tells, whatever the aircraft does
        let held = Pose {
            gimbal: Some((-0.5, 2.0, 0.0)),
            ..nose_down
        };
        assert_eq!(held.camera(None).roll, 0.0);
    }

    #[test]
    fn a_gimbal_that_only_tilts_rolls_and_flips_with_the_aircraft() {
        let degrees = |angles: [f32; 3]| angles.map(f32::to_radians);
        let camera = |[pitch, yaw, roll]: [f32; 3]| {
            let eyes = Pose {
                gimbal: Some((pitch, yaw, roll)),
                ..pose()
            }
            .camera(None);
            [eyes.pitch, eyes.yaw, eyes.roll].map(f32::to_degrees)
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);

        // Rolled 60° to the left in a turn, 10° down
        assert!(near(
            camera(degrees([-10.0, 30.0, -60.0])),
            [10.0, 30.0, -60.0]
        ));
        // Over the top of a flip, as the log tells it: 134° down, heading back. The same as
        // 46° down, heading on, upside down
        let flip = camera(degrees([-134.0, 165.0, -30.0]));
        assert!(near(flip, [46.0, 345.0, 150.0]), "{flip:?}");
    }

    #[test]
    fn someone_looks_at_the_aircraft_from_where_they_stand() {
        // From the south, 100 m away on the ground and 100 m under it
        let eyes = pose().seen_from([10.0, -80.0, 50.0]);
        assert_eq!(eyes.at, [10.0, -80.0, 50.0]);
        assert!(eyes.yaw.abs() < 1e-6);
        // Up: under 0 for a camera's tilt
        assert!((eyes.pitch + std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        assert!((eyes.ahead - 100.0 * std::f32::consts::SQRT_2).abs() < 1e-3);
        // From the west: looking east
        let eyes = pose().seen_from([-90.0, 20.0, 150.0]);
        assert!((eyes.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6 && eyes.pitch.abs() < 1e-6);
        // Never nearer than a camera goes
        assert_eq!(pose().seen_from([10.0, 20.0, 149.0]).ahead, NEAREST);
    }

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
