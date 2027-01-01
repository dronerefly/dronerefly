//! The step response: how the gyro answers what the sticks ask, on each axis.

use std::rc::Rc;

use dronerefly_flight_display::step::{
    self, AXES, AXIS_HUES, AXIS_NAMES, Over, SLOW, answer_at, sure, told,
};
use dronerefly_model::Angle;
use dronerefly_model::tuning::StepResponse;
use nsh_core::canvas::LineJoin;
use nsh_core::prelude::*;

use super::plot::{Plot, figures, legend, message};
use super::{overs, painted, segment, time_over};
use crate::look::{self, hue};
use crate::menu::{Lead, menu};
use crate::player::Player;
use crate::work::Desk;

/// The answer of each axis, and the records a second of the gyro
type Worked = (Vec<Option<StepResponse>>, Option<f64>);

/// The least top of the scale: an answer as asked is at 1
const TOP: f64 = 1.5;

/// The scale that holds the answers and where the middle half of them are
fn scale(steps: &[(usize, &StepResponse)]) -> (f64, f64) {
    let all = steps.iter().flat_map(|(_, step)| {
        let around = step.spread.iter().flat_map(|s| [s.0, s.1]);
        step.answer.iter().copied().chain(around)
    });
    let all = all.filter(|v| v.is_finite());
    let (low, high) = all.fold((0.0_f64, TOP), |(l, h), v| (l.min(v), h.max(v)));
    let room = (high - low) * 0.04;
    (
        if low < 0.0 { low - room } else { low },
        if high > TOP { high + room } else { high },
    )
}

pub struct Step {
    desk: Rc<Desk<(f64, f64), Worked>>,
    over: Signal<Over>,
    hidden: Signal<Vec<Angle>>,
}

impl Step {
    pub fn new() -> Step {
        Step {
            desk: Desk::new(),
            over: signal(Over::default()),
            hidden: signal(Vec::new()),
        }
    }

    pub fn menus(&self) -> Vec<View> {
        let Lead { name, now, rows } = overs(self.over);
        vec![menu(move || now(), name, false, move || rows())]
    }

    /// The axes with what is read of their answers: a press hides one
    fn names(&self) -> View {
        let (hidden, result) = (self.hidden, self.desk.result);
        let names = AXES.into_iter().enumerate().map(|(index, axis)| {
            let read = move || {
                result.with(|worked| {
                    let step = worked.as_ref()?.0.0[index].as_ref()?;
                    Some(told(step))
                })
            };
            // Not logged, or the gyro too slow to tell
            let is_missing = move || {
                result.with(|worked| worked.as_ref().is_some_and(|w| w.0.0[index].is_none()))
            };
            let name = legend(
                AXIS_NAMES[index],
                hue(AXIS_HUES[index]),
                move || SharedString::from(read().unwrap_or_default()),
                move || hidden.with(|hidden| hidden.contains(&axis)),
                move || {
                    hidden.update(|hidden| match hidden.iter().position(|a| *a == axis) {
                        Some(at) => {
                            hidden.remove(at);
                        }
                        None => hidden.push(axis),
                    });
                },
            );
            name.style_when(is_missing, |s| s.hidden())
        });
        figures().children(names.collect::<Vec<_>>())
    }

    pub fn panel(&self, player: &Rc<Player>) -> View {
        let (desk, over, of) = (self.desk.clone(), self.over, player.clone());
        let time = computed(move || time_over(over.get(), &of));
        let flight = player.flight.clone();
        effect(move || {
            let flight = flight.clone();
            desk.ask(time.get(), move |time| {
                let (flight, (from, to)) = (flight.clone(), *time);
                move || step::work(&flight, from, to)
            });
        });
        let (result, hidden) = (self.desk.result, self.hidden);
        let pointed = signal(None::<f32>);
        let drawn = painted(move |w, h| {
            let Some(worked) = result.get() else {
                return message(w, h, "Calculating…");
            };
            let (steps, rate) = &*worked.0;
            if !steps.iter().flatten().any(sure) {
                let why = match rate {
                    Some(rate) if *rate < SLOW => {
                        format!(
                            "The gyro is logged at {rate:.0} Hz, which is too low for this \
                                 analysis"
                        )
                    }
                    _ if over.get() == Over::Shown => {
                        "Not enough stick movement in this time range".to_owned()
                    }
                    _ => "Not enough stick movement in this flight".to_owned(),
                };
                return message(w, h, &why);
            }
            let shown: Vec<(usize, &StepResponse)> = steps
                .iter()
                .enumerate()
                .filter(|(index, _)| hidden.with(|hidden| !hidden.contains(&AXES[*index])))
                .filter_map(|(index, step)| Some((index, step.as_ref().filter(|s| sure(s))?)))
                .collect();
            let end = steps.iter().flatten().filter_map(|s| s.t.last());
            let end = end.fold(0.0_f64, |most, t| most.max(*t)).max(0.1);
            let plot = Plot::new(w, h, (0.0, end), scale(&shown));
            let mut p = plot.grid(|t| format!("{:.0} ms", t * 1000.0), |v| format!("{v:.1}"));
            p = p
                .stroke_color(color(look::ink_3()))
                .line_width(1.0)
                .line_dash(&[px(4.0), px(4.0)]);
            p = segment(p, [plot.left, plot.y(1.0)], [plot.right, plot.y(1.0)]).line_dash(&[]);
            p = plot.clip(p).line_join(LineJoin::Round);
            // Where the middle half of the answers are, under every line
            for (index, step) in &shown {
                let low = step.t.iter().zip(&step.spread).map(|(t, s)| [*t, s.0]);
                let high = step.t.iter().zip(&step.spread).map(|(t, s)| [*t, s.1]);
                p = plot
                    .path(p, low.chain(high.rev()))
                    .close_path()
                    .fill_color(color(hue(AXIS_HUES[*index])).opacity(0.14))
                    .fill();
            }
            for (index, step) in &shown {
                let line = step.t.iter().zip(&step.answer).map(|(t, v)| [*t, *v]);
                p = plot
                    .path(p, line)
                    .stroke_color(color(hue(AXIS_HUES[*index])))
                    .line_width(1.8)
                    .stroke();
            }
            p = p.restore();
            let Some(x) = pointed.get().filter(|x| plot.has(*x)) else {
                return p;
            };
            let t = plot.t(x);
            let rows = shown.iter().filter_map(|(index, step)| {
                let value = answer_at(step, t)?;
                let at = [x, plot.y(value)];
                Some((hue(AXIS_HUES[*index]), format!("{value:.2}"), at))
            });
            plot.pointed(p, x, &format!("{:.0} ms", t * 1000.0), rows.collect())
        });
        let drawn = super::plot::points(drawn, pointed);
        view().flex_1().child(self.names()).child(drawn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_holds_the_answers_and_what_is_around_them() {
        let step = |low, high| StepResponse {
            t: vec![0.0, 0.1],
            answer: vec![0.0, 1.0],
            spread: vec![(0.0, 0.0), (low, high)],
            windows: 20,
        };
        assert_eq!(scale(&[(0, &step(0.8, 1.2))]), (0.0, 1.5));
        let (low, high) = scale(&[(0, &step(0.8, 1.2)), (1, &step(-0.4, 3.6))]);
        assert!(low < -0.4 && high > 3.6 && high < 4.0, "{low} {high}");
        assert_eq!(scale(&[]), (0.0, 1.5));
    }
}
