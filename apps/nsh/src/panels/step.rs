//! The step response: how the gyro answers what the sticks ask, on each axis.

use std::rc::Rc;

use dronerefly_flight_display::step::{
    self, AXES, AXIS_HUES, AXIS_NAMES, SLOW, answer_at, sure, told,
};
use dronerefly_model::Angle;
use dronerefly_model::tuning::StepResponse;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineJoin};
use nsh_core::prelude::*;

use super::plot::{Plot, legend, message};
use super::{painted, segment};
use crate::look::{self, CANVAS_MONO, hue};
use crate::player::Player;
use crate::work::Desk;

/// The answer of each axis, and the records a second of the gyro
type Worked = (Vec<Option<StepResponse>>, Option<f64>);

/// The top of the scale: an answer as asked is at 1
const TOP: f64 = 1.5;

pub struct Step {
    desk: Rc<Desk<(), Worked>>,
    hidden: Signal<Vec<Angle>>,
}

impl Step {
    pub fn new() -> Step {
        Step {
            desk: Desk::new(),
            hidden: signal(Vec::new()),
        }
    }

    /// The axes: a press hides one
    pub fn names(&self) -> Vec<View> {
        let hidden = self.hidden;
        AXES.into_iter()
            .enumerate()
            .map(|(index, axis)| {
                legend(
                    AXIS_NAMES[index],
                    hue(AXIS_HUES[index]),
                    || SharedString::from(""),
                    move || hidden.with(|hidden| hidden.contains(&axis)),
                    move || {
                        hidden.update(|hidden| match hidden.iter().position(|a| *a == axis) {
                            Some(at) => {
                                hidden.remove(at);
                            }
                            None => hidden.push(axis),
                        });
                    },
                )
            })
            .collect()
    }

    pub fn panel(&self, player: &Rc<Player>) -> View {
        let flight = player.flight.clone();
        self.desk.ask((), move |()| {
            let flight = flight.clone();
            move || step::work(&flight, 0.0, flight.summary.duration)
        });
        let (result, hidden) = (self.desk.result, self.hidden);
        let pointed = signal(None::<f32>);
        let drawn = painted(move |w, h| {
            let Some(worked) = result.get() else {
                return message(w, h, "Working it out…");
            };
            let (steps, rate) = &*worked.0;
            if !steps.iter().flatten().any(sure) {
                let why = match rate {
                    Some(rate) if *rate < SLOW => {
                        format!("The gyro is logged {rate:.0} times a second: too few to see this")
                    }
                    _ => "The sticks move too little in this flight to see this".to_owned(),
                };
                return message(w, h, &why);
            }
            let end = steps.iter().flatten().filter_map(|s| s.t.last());
            let end = end.fold(0.0_f64, |most, t| most.max(*t)).max(0.1);
            let plot = Plot::new(w, h, (0.0, end), (0.0, TOP));
            let mut p = plot.grid(|t| format!("{:.0} ms", t * 1000.0), |v| format!("{v:.1}"));
            p = p
                .stroke_color(color(look::ink_3()))
                .line_width(1.0)
                .line_dash(&[px(4.0), px(4.0)]);
            p = segment(p, [plot.left, plot.y(1.0)], [plot.right, plot.y(1.0)]).line_dash(&[]);
            p = plot.clip(p).line_join(LineJoin::Round);
            let shown: Vec<(usize, &StepResponse)> = steps
                .iter()
                .enumerate()
                .filter(|(index, _)| hidden.with(|hidden| !hidden.contains(&AXES[*index])))
                .filter_map(|(index, step)| Some((index, step.as_ref().filter(|s| sure(s))?)))
                .collect();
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
            p = p
                .restore()
                .font(CANVAS_MONO)
                .text_align(CanvasTextAlign::Right)
                .text_baseline(CanvasTextBaseline::Middle);
            for (row, (index, step)) in shown.iter().rev().enumerate() {
                let read = format!("{} {}", AXIS_NAMES[*index], told(step));
                p = p.fill_color(color(hue(AXIS_HUES[*index]))).fill_text(
                    &read,
                    plot.right - 4.0,
                    plot.bottom - 10.0 - row as f32 * 15.0,
                );
            }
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
        super::plot::points(drawn, pointed)
    }
}
