//! The step response: how the gyro answers a step of its setpoint, on each axis.

use dronerefly_model::tuning::{Signal, StepResponse};
use dronerefly_model::{Angle, Channel, Flight};
use serde::{Deserialize, Serialize};

use crate::Hue;

pub const AXES: [Angle; 3] = [Angle::Roll, Angle::Pitch, Angle::Yaw];
/// The colors of the axes, as in the attitude's chart
pub const AXIS_HUES: [Hue; 3] = [Hue::Teal, Hue::Orange, Hue::Purple];
pub const AXIS_NAMES: [&str; 3] = ["Roll", "Pitch", "Yaw"];

/// The answer of each axis, and the gyro's rate
pub type Worked = (Vec<Option<StepResponse>>, Option<f64>);

/// What a step response is worked out over
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    /// The gains rarely change in a flight, and the more it moves, the surer the answer
    #[default]
    Flight,
    /// The time the charts show: a test of the sticks, a battery running low
    Shown,
}

pub const OVERS: [(Over, &str); 2] = [(Over::Flight, "Whole flight"), (Over::Shown, "Time shown")];

/// Whether the flight has a setpoint and a gyro on an axis
pub fn has_data(flight: &Flight) -> bool {
    AXES.iter()
        .any(|&a| flight.has(Channel::RateSetpoint(a)) && flight.has(Channel::Rate(a)))
}

/// The step response of each axis
pub fn work(flight: &Flight, from: f64, to: f64) -> Worked {
    let rate = Signal::of(flight, Channel::Rate(Angle::Roll), from, to).map(|signal| signal.rate);
    let slow = rate.is_some_and(|rate| rate < SLOW);
    let steps = AXES
        .iter()
        .map(|&axis| (!slow).then(|| StepResponse::of(flight, axis, from, to))?)
        .collect();
    (steps, rate)
}

/// Under it, the gyro's records are too far apart to see an answer of a few milliseconds
pub const SLOW: f64 = 100.0;

/// Under it, the windows are too few for their answer to be told from chance: from there on, that
/// of a few seconds is within a tenth or two of the whole flight's
pub const ENOUGH: usize = 16;

pub fn sure(step: &StepResponse) -> bool {
    step.windows >= ENOUGH
}

/// The delay of an answer, and its overshoot if it has one
pub fn told(step: &StepResponse) -> String {
    if !sure(step) {
        return "too few moves".into();
    }
    let Some(delay) = step.delay() else {
        return "never reaches half".into();
    };
    let delay = format!("{:.0} ms", delay * 1000.0);
    let over = ((step.peak().1 - 1.0) * 100.0).round();
    match over > 0.0 {
        true => format!("{delay}, {over:.0}% over"),
        false => delay,
    }
}

/// The answer `x` seconds after the step, between the two points around it
pub fn answer_at(step: &StepResponse, x: f64) -> Option<f64> {
    let after = step.t.partition_point(|t| *t < x);
    let (t, answer) = (&step.t, &step.answer);
    match after {
        0 => answer.first().copied(),
        _ if after >= t.len() => answer.last().copied(),
        _ => {
            let (t0, t1) = (t[after - 1], t[after]);
            let k = ((x - t0) / (t1 - t0).max(f64::EPSILON)).clamp(0.0, 1.0);
            Some(answer[after - 1] + (answer[after] - answer[after - 1]) * k)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{answer_at, told, StepResponse, ENOUGH};

    #[test]
    fn the_answer_under_the_pointer_is_read_between_its_two_points() {
        let step = StepResponse {
            t: vec![0.0, 0.01, 0.02],
            answer: vec![0.0, 1.0, 0.5],
            spread: vec![(0.0, 0.0), (0.9, 1.1), (0.4, 0.6)],
            windows: ENOUGH,
        };
        assert_eq!(told(&step), "10 ms");
        let over = StepResponse {
            answer: vec![0.0, 1.13, 0.5],
            ..step.clone()
        };
        assert_eq!(told(&over), "10 ms, 13% over");
        let few = StepResponse {
            windows: ENOUGH - 1,
            ..step.clone()
        };
        assert_eq!(told(&few), "too few moves");
        assert_eq!(answer_at(&step, 0.005), Some(0.5));
        assert_eq!(answer_at(&step, 0.015), Some(0.75));
        assert_eq!(answer_at(&step, -1.0), Some(0.0));
        assert_eq!(answer_at(&step, 1.0), Some(0.5));
    }
}
