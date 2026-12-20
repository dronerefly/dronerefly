//! The shape of the aircraft, as its log tells it, and the controls that move on it: a flight
//! controller's log names none of them, its channels and how they move tell them.

use crate::{Angle, Channel, FlightLog, MotorChannel, Profile};

/// The shape of an aircraft
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Airframe {
    /// Four rotors in X: a camera drone, an FPV quad, and any aircraft whose log says nothing
    /// of its shape
    #[default]
    Quad,
    /// A flying wing in delta with a pusher propeller: the FPV wings, which INAV flies
    Wing,
}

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

impl FlightLog {
    /// The shape of the aircraft: a flight controller's log with a single motor is a wing's
    pub fn airframe(&self) -> Airframe {
        let output = |motor| Channel::Motor(motor, MotorChannel::Output);
        if Profile::of(&self.meta) == Profile::Fpv && self.has(output(1)) && !self.has(output(2)) {
            Airframe::Wing
        } else {
            Airframe::Quad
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
pub(crate) fn elevons(flight: &FlightLog) -> Option<Elevons> {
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
    use crate::{FlightData, Frames, LogMeta, Series, Source};

    /// A minute at 50 Hz of a flight controller's log, with these series
    fn flight(series: Vec<(Channel, Vec<f32>)>) -> FlightLog {
        let t: Vec<f64> = (0..3000).map(|i| f64::from(i) / 50.0).collect();
        let frames = Frames {
            t,
            series: series
                .into_iter()
                .map(|(channel, values)| (channel, Series::F32(values)))
                .collect(),
            ..Frames::default()
        };
        let meta = LogMeta {
            source: Source {
                format: "Blackbox log".into(),
                ..Source::default()
            },
            ..LogMeta::default()
        };
        FlightLog::new(FlightData::from_frames(meta, frames))
    }

    /// A wing's controller asking for a roll and a pitch that wander apart, its elevons mixed
    /// from them on servos 4 and 5, the right one mirrored, and servo 1 still
    fn wing(motors: u8) -> FlightLog {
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
    fn a_quad_has_no_elevons() {
        assert_eq!(wing(4).elevons(), None);
    }
}
