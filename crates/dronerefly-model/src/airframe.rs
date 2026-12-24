//! The shape of the aircraft, as its log tells it, and the controls that move on it: a flight
//! controller's log names none of them, its channels and how they move tell them.

use serde::{Deserialize, Serialize};

use crate::{Angle, Channel, Flight, LogKind, MotorChannel};

/// The shape of an aircraft
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Airframe {
    /// Four rotors in X: a camera drone, an FPV quad, and any aircraft whose log says nothing
    /// of its shape
    #[default]
    Quad,
    /// Six rotors in X: one on each side, two ahead and two behind
    Hexa,
    /// Eight rotors in X, each on its own arm
    Octo,
    /// Eight rotors on the four arms of an X, two on each, one over the other: an X8
    OctoQuad,
    /// A flying wing in delta with a pusher propeller: the FPV wings, which INAV flies
    Wing,
    /// Three rotors, the rear one tilting
    Tri,
    /// Fixed wings, of a shape its log doesn't tell
    Plane,
    /// Takes off upright, on rotors or its tail, and flies on its wings
    Vtol,
    Helicopter,
    /// Drives on the ground
    Rover,
}

/// Where a rotor of a multirotor is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rotor {
    /// Degrees clockwise from the nose to its arm
    pub bearing: f64,
    /// Whether it is the lower of two on the same arm
    pub lower: bool,
}

/// Where the motors of each multirotor are, by their numbers from 1, as their flight
/// controller numbers them: Betaflight's and INAV's quad, from the rear right; ArduPilot's,
/// as its motor matrix lays out its frames in X, the uppers of an X8 first, which are PX4's too
const BETAFLIGHT_QUAD: [f64; 4] = [135.0, 45.0, -135.0, -45.0];
const ARDUPILOT_QUAD: [f64; 4] = [45.0, -135.0, -45.0, 135.0];
const ARDUPILOT_HEXA: [f64; 6] = [90.0, -90.0, -30.0, 150.0, 30.0, -150.0];
const ARDUPILOT_OCTO: [f64; 8] = [22.5, -157.5, 67.5, 157.5, -22.5, -112.5, -67.5, 112.5];
const ARDUPILOT_OCTO_QUAD: [f64; 8] = [45.0, -45.0, -135.0, 135.0, -45.0, 45.0, 135.0, -135.0];

/// A servo that moves a control surface, and which way
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elevon {
    /// Its number from 1, as [`Channel::Servo`]'s
    pub servo: u8,
    /// 1 when the surface goes up as the servo's value grows, -1 when it goes down: one of the
    /// two is mounted mirrored
    pub up: f64,
}

/// The elevons of a wing, each at the back of its half, which both pitch and roll it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elevons {
    pub left: Elevon,
    pub right: Elevon,
}

/// How closely a servo must follow the controller's roll and pitch, as a correlation, to be
/// taken for an elevon: the others move something else, or nothing that tells
const FOLLOWS: f64 = 0.3;
/// How many times of the flight the servos are compared with the controller at
const SAMPLES: usize = 4000;

impl Airframe {
    /// As people read it
    pub fn name(self) -> &'static str {
        match self {
            Airframe::Quad => "Quadcopter",
            Airframe::Hexa => "Hexacopter",
            Airframe::Octo => "Octocopter",
            Airframe::OctoQuad => "Octocopter X8",
            Airframe::Wing => "Flying wing",
            Airframe::Tri => "Tricopter",
            Airframe::Plane => "Plane",
            Airframe::Vtol => "VTOL",
            Airframe::Helicopter => "Helicopter",
            Airframe::Rover => "Rover",
        }
    }

    /// The degrees clockwise from the nose to the arm of each motor, by its number from 1, as
    /// the autopilots number them: none for those not in X
    pub fn autopilot_bearings(self) -> &'static [f64] {
        match self {
            Airframe::Quad => &ARDUPILOT_QUAD,
            Airframe::Hexa => &ARDUPILOT_HEXA,
            Airframe::Octo => &ARDUPILOT_OCTO,
            Airframe::OctoQuad => &ARDUPILOT_OCTO_QUAD,
            Airframe::Wing
            | Airframe::Tri
            | Airframe::Plane
            | Airframe::Vtol
            | Airframe::Helicopter
            | Airframe::Rover => &[],
        }
    }
}

impl Flight {
    /// The shape of the aircraft, as its log tells it; else a flight controller's log with a
    /// single motor is a wing's, and any other a quad's
    pub fn airframe(&self) -> Airframe {
        if let Some(airframe) = self.meta.aircraft.airframe {
            return airframe;
        }
        let output = |motor| Channel::Motor(motor, MotorChannel::Output);
        if LogKind::of(&self.meta) == LogKind::Fpv && self.has(output(1)) && !self.has(output(2)) {
            Airframe::Wing
        } else {
            Airframe::Quad
        }
    }

    /// Where each motor of a multirotor is, by its number from 1, when its flight controller's
    /// numbering is known: Betaflight's and INAV's for a quad, ArduPilot's for the frames its
    /// log names. None for any other, and for a wing, whose one motor pushes from behind.
    pub fn rotors(&self) -> Option<Vec<Rotor>> {
        let flat = |bearings: &[f64]| {
            let rotor = |&bearing| Rotor {
                bearing,
                lower: false,
            };
            Some(bearings.iter().map(rotor).collect())
        };
        let named = self.meta.aircraft.airframe.is_some();
        match (LogKind::of(&self.meta), self.airframe()) {
            (LogKind::Fpv, Airframe::Quad) => flat(&BETAFLIGHT_QUAD),
            (LogKind::Autopilot, Airframe::Quad) if named => flat(&ARDUPILOT_QUAD),
            (LogKind::Autopilot, Airframe::Hexa) => flat(&ARDUPILOT_HEXA),
            (LogKind::Autopilot, Airframe::Octo) => flat(&ARDUPILOT_OCTO),
            (LogKind::Autopilot, Airframe::OctoQuad) => Some(
                ARDUPILOT_OCTO_QUAD
                    .iter()
                    .enumerate()
                    .map(|(i, &bearing)| Rotor {
                        bearing,
                        lower: i >= 4,
                    })
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Where each motor would be on another frame than the log's, by its number from 1: the
    /// numbering of the flight controller when the log is one's, Betaflight's for a quad, else
    /// ArduPilot's. None for a wing, whose one motor pushes from behind, nor for the shapes that
    /// aren't in X.
    pub fn rotors_as(&self, airframe: Airframe) -> Vec<Rotor> {
        let flat = |bearings: &[f64]| {
            let rotor = |&bearing| Rotor {
                bearing,
                lower: false,
            };
            bearings.iter().map(rotor).collect()
        };
        match (LogKind::of(&self.meta), airframe) {
            (
                _,
                Airframe::Wing
                | Airframe::Tri
                | Airframe::Plane
                | Airframe::Vtol
                | Airframe::Helicopter
                | Airframe::Rover,
            ) => Vec::new(),
            (LogKind::Fpv, Airframe::Quad) => flat(&BETAFLIGHT_QUAD),
            (_, Airframe::Quad) => flat(&ARDUPILOT_QUAD),
            (_, Airframe::Hexa) => flat(&ARDUPILOT_HEXA),
            (_, Airframe::Octo) => flat(&ARDUPILOT_OCTO),
            (_, Airframe::OctoQuad) => ARDUPILOT_OCTO_QUAD
                .iter()
                .enumerate()
                .map(|(i, &bearing)| Rotor {
                    bearing,
                    lower: i >= 4,
                })
                .collect(),
        }
    }

    /// The servos of a wing's elevons, when they follow its controller closely enough to tell
    /// which is which
    pub fn elevons(&self) -> Option<Elevons> {
        self.elevons
    }

    /// How far each elevon is turned at a time, left then right, from -1 down to 1 up
    pub fn elevons_at(&self, t: f64) -> Option<[f64; 2]> {
        let Elevons { left, right } = self.elevons?;
        let at = |elevon: Elevon| {
            let value = self.value_at(Channel::Servo(elevon.servo), t)?;
            Some((value * elevon.up).clamp(-1.0, 1.0))
        };
        Some([at(left)?, at(right)?])
    }
}

/// Which servos move a wing's elevons, and which way: those that follow both the roll and the
/// pitch the controller asks for. A roll to the right lowers the left elevon and raises the
/// right; a pitch up raises both. So the left one follows the roll and the pitch in opposite
/// ways, the right one in the same way, and how it follows the pitch tells which way it goes up.
pub(crate) fn elevons(flight: &Flight) -> Option<Elevons> {
    if flight.airframe() != Airframe::Wing {
        return None;
    }
    // What the controller asks of each axis: the sum of its terms, else the rate it aims at
    let asked = |angle| {
        [Channel::PidSum(angle), Channel::RateSetpoint(angle)]
            .into_iter()
            .find(|&channel| flight.has(channel))
    };
    let (roll, pitch) = (asked(Angle::Roll)?, asked(Angle::Pitch)?);
    let end = flight.end();
    let times = (0..SAMPLES).map(|i| end * i as f64 / SAMPLES as f64);
    let mut left: Option<(f64, Elevon)> = None;
    let mut right: Option<(f64, Elevon)> = None;
    for servo in (1..=16).filter(|&n| flight.has(Channel::Servo(n))) {
        let rows: Vec<[f64; 3]> = times
            .clone()
            .filter_map(|t| {
                let at = |channel| flight.value_at(channel, t).filter(|v| v.is_finite());
                Some([at(Channel::Servo(servo))?, at(roll)?, at(pitch)?])
            })
            .collect();
        let by_roll = correlation(rows.iter().map(|r| (r[0], r[1])));
        let by_pitch = correlation(rows.iter().map(|r| (r[0], r[2])));
        let (Some(by_roll), Some(by_pitch)) = (by_roll, by_pitch) else {
            continue;
        };
        let strength = by_roll.abs().min(by_pitch.abs());
        if strength < FOLLOWS {
            continue;
        }
        let elevon = Elevon {
            servo,
            up: by_pitch.signum(),
        };
        let side = if by_roll.signum() == by_pitch.signum() {
            &mut right
        } else {
            &mut left
        };
        if side.is_none_or(|(best, _)| strength > best) {
            *side = Some((strength, elevon));
        }
    }
    Some(Elevons {
        left: left?.1,
        right: right?.1,
    })
}

/// Pearson's correlation of pairs; none when either side doesn't move
fn correlation(pairs: impl Iterator<Item = (f64, f64)>) -> Option<f64> {
    let pairs: Vec<(f64, f64)> = pairs.collect();
    let n = pairs.len() as f64;
    let mean = |side: fn(&(f64, f64)) -> f64| pairs.iter().map(side).sum::<f64>() / n;
    let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for &(x, y) in &pairs {
        xy += (x - mx) * (y - my);
        xx += (x - mx).powi(2);
        yy += (y - my).powi(2);
    }
    (xx > 0.0 && yy > 0.0).then(|| xy / (xx * yy).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightData, FrameData, LogMeta, Source, Values};

    /// A minute at 50 Hz of a flight controller's log, with these series
    fn flight(series: Vec<(Channel, Vec<f32>)>) -> Flight {
        let t: Vec<f64> = (0..3000).map(|i| f64::from(i) / 50.0).collect();
        let frames = FrameData {
            t,
            series: series
                .into_iter()
                .map(|(channel, values)| (channel, Values::F32(values)))
                .collect(),
            ..FrameData::default()
        };
        let meta = LogMeta {
            source: Source {
                format: "blackbox".into(),
                ..Source::default()
            },
            ..LogMeta::default()
        };
        Flight::new(FlightData::from_frames(meta, frames))
    }

    #[test]
    fn another_frame_takes_the_controller_s_numbering() {
        // A Blackbox log: Betaflight's quad, ArduPilot's for the frames Betaflight has none of
        let fpv = flight(Vec::new());
        let bearings =
            |airframe| -> Vec<f64> { fpv.rotors_as(airframe).iter().map(|r| r.bearing).collect() };
        assert_eq!(bearings(Airframe::Quad), BETAFLIGHT_QUAD);
        assert_eq!(bearings(Airframe::Hexa), ARDUPILOT_HEXA);
        assert!(fpv.rotors_as(Airframe::Wing).is_empty());
        let x8 = fpv.rotors_as(Airframe::OctoQuad);
        assert_eq!(x8.iter().filter(|r| r.lower).count(), 4);
        // Any other log: ArduPilot's
        let other = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData::default(),
        ));
        let quad: Vec<f64> = other
            .rotors_as(Airframe::Quad)
            .iter()
            .map(|r| r.bearing)
            .collect();
        assert_eq!(quad, ARDUPILOT_QUAD);
    }

    /// A wing's controller asking for a roll and a pitch that wander apart, its elevons mixed
    /// from them on servos 4 and 5, the right one mirrored, and servo 1 still
    fn wing(motors: u8) -> Flight {
        let wave = |f: f32| -> Vec<f32> { (0..3000).map(|i| (i as f32 * f).sin()).collect() };
        let (roll, pitch) = (wave(0.031), wave(0.017));
        let mix = |sign: f32| -> Vec<f32> {
            roll.iter()
                .zip(&pitch)
                .map(|(r, p)| (0.4 * (p + sign * r)).clamp(-1.0, 1.0))
                .collect()
        };
        let left = mix(-1.0);
        let right: Vec<f32> = mix(1.0).iter().map(|v| -v).collect();
        let mut series = vec![
            (Channel::PidSum(Angle::Roll), roll.clone()),
            (Channel::PidSum(Angle::Pitch), pitch.clone()),
            (Channel::Servo(1), vec![0.2; 3000]),
            (Channel::Servo(4), left),
            (Channel::Servo(5), right),
        ];
        for motor in 1..=motors {
            series.push((
                Channel::Motor(motor, MotorChannel::Output),
                vec![50.0; 3000],
            ));
        }
        flight(series)
    }

    #[test]
    fn a_flight_controller_with_one_motor_flies_a_wing() {
        assert_eq!(wing(1).airframe(), Airframe::Wing);
        assert_eq!(wing(4).airframe(), Airframe::Quad);
    }

    #[test]
    fn the_elevons_are_found_by_how_they_follow_the_roll_and_the_pitch() {
        let flight = wing(1);
        let elevons = flight.elevons().expect("elevons");
        assert_eq!(elevons.left, Elevon { servo: 4, up: 1.0 });
        assert_eq!(elevons.right, Elevon { servo: 5, up: -1.0 });
        // Both up as the controller pitches up, at 1.5 s
        let [left, right] = flight.elevons_at(1.5).unwrap();
        assert!(left > 0.0 && right > 0.0);
    }

    #[test]
    fn the_motors_are_where_their_controller_numbers_them() {
        // Betaflight's quad from the rear right
        let quad = wing(4).rotors().unwrap();
        assert_eq!(
            quad.iter().map(|r| r.bearing).collect::<Vec<_>>(),
            BETAFLIGHT_QUAD
        );
        // ArduPilot's X8 from the log's frame: its uppers first, each with its lower on the
        // same arm
        let mut flight = wing(4);
        flight.meta.source.format = "ardupilot".into();
        assert_eq!(flight.rotors(), None);
        flight.meta.aircraft.airframe = Some(Airframe::OctoQuad);
        let x8 = flight.rotors().unwrap();
        assert_eq!(x8.len(), 8);
        assert!(x8[..4].iter().all(|r| !r.lower) && x8[4..].iter().all(|r| r.lower));
        let mut upper: Vec<f64> = x8[..4].iter().map(|r| r.bearing).collect();
        let mut lower: Vec<f64> = x8[4..].iter().map(|r| r.bearing).collect();
        upper.sort_by(f64::total_cmp);
        lower.sort_by(f64::total_cmp);
        assert_eq!(upper, lower);
    }

    #[test]
    fn a_quad_has_no_elevons() {
        assert_eq!(wing(4).elevons(), None);
    }
}
