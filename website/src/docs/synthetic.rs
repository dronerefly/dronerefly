//! Writes a synthetic flight for the examples of the docs whose views the demo flight has no data
//! for: `npm run synthetic` in `website/`, to `public/flights/`. Made up, not recorded: a
//! takeoff, a flight north toward a wall the aircraft brakes in front of, a step right along it,
//! and a landing. At 10 records a second. The airframe is the first argument: `quad` by default,
//! `hexa`, `octo` or `wing`.

use std::collections::BTreeMap;
use std::io::Write;

use dronerefly_model::{
    Aircraft, Airframe, Angle, Channel, Direction, Flag, Flight, FlightData, FrameData, LogMeta,
    Source, StateValue, States, Stick, Values,
};

const RATE: f64 = 10.0;
const DURATION: f64 = 60.0;
/// Where it flies: a field, nowhere in particular
const HOME: [f64; 2] = [45.0, 6.0];
/// Meters the obstacle sensors see to: farther, nothing
const RANGE: f64 = 40.0;
/// Meters north the wall stands from the takeoff
const WALL: f64 = 80.0;

/// A value that goes from `a` to `b` between the times `from` and `to`, smoothly
fn ease(t: f64, from: f64, to: f64, a: f64, b: f64) -> f64 {
    let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
    a + (b - a) * x * x * (3.0 - 2.0 * x)
}

/// Meters north and east of home, and the height, at a time
fn position(t: f64) -> [f64; 3] {
    let height = ease(t, 2.0, 8.0, 0.0, 15.0) - ease(t, 50.0, 58.0, 0.0, 15.0);
    let north = ease(t, 8.0, 30.0, 0.0, WALL - 4.0);
    let east = ease(t, 32.0, 44.0, 0.0, 25.0);
    [north, east, height]
}

/// A distance seen by a sensor: none out of its range
fn seen(meters: f64) -> f64 {
    if meters <= RANGE {
        meters
    } else {
        f64::NAN
    }
}

fn main() {
    let airframe = match std::env::args().nth(1).as_deref() {
        None | Some("quad") => Airframe::Quad,
        Some("hexa") => Airframe::Hexa,
        Some("octo") => Airframe::Octo,
        Some("wing") => Airframe::Wing,
        Some(other) => panic!("no airframe {other}: quad, hexa, octo or wing"),
    };
    let t: Vec<f64> = (0..=(DURATION * RATE) as usize)
        .map(|i| i as f64 / RATE)
        .collect();
    let meters_per_degree = 111_195.0;
    let mut series: BTreeMap<Channel, Vec<f64>> = BTreeMap::new();
    let mut push = |channel: Channel, value: f64| series.entry(channel).or_default().push(value);
    for &t in &t {
        let [north, east, height] = position(t);
        let ahead = position(t + 1.0 / RATE);
        let (v_north, v_east) = ((ahead[0] - north) * RATE, (ahead[1] - east) * RATE);
        push(Channel::Latitude, HOME[0] + north / meters_per_degree);
        push(
            Channel::Longitude,
            HOME[1] + east / (meters_per_degree * HOME[0].to_radians().cos()),
        );
        push(Channel::HeightAboveTakeoff, height);
        push(Channel::VerticalSpeed, (ahead[2] - height) * RATE);
        push(Channel::HorizontalSpeed, v_north.hypot(v_east));
        // The nose north all along: leaning forward to go north, right to go east
        push(Channel::Attitude(Angle::Pitch), -v_north * 3.0);
        push(Channel::Attitude(Angle::Roll), v_east * 3.0);
        push(Channel::Attitude(Angle::Yaw), 0.0);
        push(
            Channel::Stick(Stick::Pitch),
            (v_north / 5.0).clamp(-1.0, 1.0),
        );
        push(Channel::Stick(Stick::Roll), (v_east / 5.0).clamp(-1.0, 1.0));
        push(
            Channel::Stick(Stick::Throttle),
            ((ahead[2] - height) * RATE / 3.0).clamp(-1.0, 1.0),
        );
        push(Channel::Stick(Stick::Yaw), 0.0);
        // The wall ahead until the aircraft has passed its end, 20 m east; a tree on its left
        // after the step; the ground under it
        let past_wall = east > 20.0;
        push(
            Channel::Obstacle(Direction::Front),
            if past_wall {
                f64::NAN
            } else {
                seen(WALL - north)
            },
        );
        push(
            Channel::Obstacle(Direction::Left),
            if east > 8.0 {
                seen(east - 2.0).min(9.0 + (east - 8.0) * 0.3)
            } else {
                f64::NAN
            },
        );
        push(Channel::Obstacle(Direction::Right), f64::NAN);
        push(Channel::Obstacle(Direction::Back), f64::NAN);
        push(Channel::Obstacle(Direction::Up), f64::NAN);
        push(
            Channel::Obstacle(Direction::Down),
            if height > 0.3 { seen(height) } else { f64::NAN },
        );
    }

    let state = |spans: &[(f64, bool)]| {
        let mut states = States::default();
        for &(at, on) in spans {
            states.t.push(at);
            let value = StateValue::bool(on);
            let index = match states.values.iter().position(|v| *v == value) {
                Some(index) => index,
                None => {
                    states.values.push(value);
                    states.values.len() - 1
                }
            };
            states.changes.push(index as u16);
        }
        states
    };
    let states = BTreeMap::from([
        (
            Channel::MotorsOn,
            state(&[(0.0, false), (1.0, true), (59.0, false)]),
        ),
        (
            Channel::OnGround,
            state(&[(0.0, true), (2.5, false), (57.5, true)]),
        ),
        (
            Channel::Flag(Flag::ObstacleBraking),
            state(&[(0.0, false), (24.0, true), (31.0, false)]),
        ),
        (
            Channel::Flag(Flag::AvoidingObstacle),
            state(&[(0.0, false), (32.0, true), (44.0, false)]),
        ),
    ]);

    let meta = LogMeta {
        source: Source {
            format: "synthetic".into(),
            format_name: Some("Synthetic".into()),
            importer: "dronerefly-docs".into(),
            ..Source::default()
        },
        aircraft: Aircraft {
            name: Some("Synthetic flight".into()),
            airframe: Some(airframe),
            ..Aircraft::default()
        },
        ..LogMeta::default()
    };
    let frames = FrameData {
        t,
        // Doubles for the coordinates, floats for the rest
        series: series
            .into_iter()
            .map(|(channel, values)| match channel {
                Channel::Latitude | Channel::Longitude => (channel, Values::F64(values)),
                _ => (
                    channel,
                    Values::F32(values.iter().map(|&v| v as f32).collect()),
                ),
            })
            .collect(),
        states,
        ..FrameData::default()
    };
    let flight = Flight::new(FlightData::from_frames(meta, frames));
    let file = dronerefly_format::write(&flight).expect("the flight is written");
    std::io::stdout()
        .write_all(&file)
        .expect("the file is written out");
}
