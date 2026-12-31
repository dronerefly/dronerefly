//! A chart of the flight's channels over time.

use std::rc::Rc;

use dronerefly_flight_display::chart::LineColor;
use dronerefly_flight_display::chart::{Pen, Trace, line_value, traces, two_packs, value_text};
use dronerefly_flight_display::format::{clock, minutes, number};
use dronerefly_flight_display::{Chart, ChartOptions, Tone};
use dronerefly_model::{Channel, Quantity};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::canvas::{LineCap, LineJoin};
use nsh_core::prelude::*;

use super::plot::legend;
use super::{Across, moves_time, painted, rect, segment};
use crate::look::{self, ACCENT, CANVAS_MONO, CONTENT, ERROR, WARNING, line};
use crate::player::Player;
use crate::settings::units;

/// Of the values written at the left of the lines
const LEFT: f32 = 46.0;
const RIGHT: f32 = 10.0;
const TOP: f32 = 4.0;
/// Under the lines, with the times written and without
const TIMES: f32 = 18.0;
const NO_TIMES: f32 = 5.0;

/// The lines a user hid, of any chart
pub type Hidden = Signal<Vec<(Chart, Channel)>>;

/// What a chart is drawn from
#[derive(Clone)]
struct Drawn {
    chart: Chart,
    lines: Rc<Vec<Trace>>,
    player: Rc<Player>,
    hidden: Hidden,
}

impl Drawn {
    fn new(chart: Chart, player: &Rc<Player>, hidden: Hidden) -> Drawn {
        let options = ChartOptions::default();
        let packs = two_packs(&player.flight);
        let lines = traces(chart, &options, packs, player.channels(), units());
        let known = lines.into_iter().filter(|l| player.curves().has(l.channel));
        Drawn {
            chart,
            lines: Rc::new(known.collect()),
            player: player.clone(),
            hidden,
        }
    }

    fn shown(&self) -> Vec<&Trace> {
        let hidden = self.hidden.get();
        self.lines
            .iter()
            .filter(|line| line.drawn && !hidden.contains(&(self.chart, line.channel)))
            .collect()
    }

    /// The lowest and the highest values drawn
    fn scale(&self, width: f32) -> (f64, f64) {
        let player = &self.player;
        let held = self.chart.scale(
            &player.flight,
            &self.lines,
            units(),
            player.curves().yaw_shown,
        );
        held.or_else(|| {
            let shown = self.shown();
            let range = player.range.get();
            player
                .curves()
                .extent(shown.into_iter(), range, width as usize, units())
        })
        .unwrap_or((0.0, 1.0))
    }

    fn color(line: &Trace) -> AdaptiveColor {
        match line.color {
            LineColor::Hue(hue) => look::hue(hue),
            LineColor::Given([r, g, b, _]) => {
                let color = u32::from_be_bytes([0, r, g, b]);
                AdaptiveColor::rgb(color, color)
            }
        }
    }
}

fn across(player: &Player, width: f32) -> Across {
    let (from, to) = player.range.get();
    Across {
        left: LEFT,
        right: (width - RIGHT).max(LEFT + 1.0),
        from,
        to,
    }
}

/// The names of the lines and their values, which show and hide them
pub fn names(chart: Chart, player: &Rc<Player>, hidden: Hidden) -> Vec<View> {
    let drawn = Drawn::new(chart, player, hidden);
    (0..drawn.lines.len())
        .map(|index| {
            let (of, line) = (drawn.clone(), drawn.lines[index].clone());
            let key = (chart, line.channel);
            let value = computed(move || {
                let t = of.player.read_at();
                let channels = of.player.channels();
                value_text(of.chart, &of.lines[index], channels, units(), t)
            });
            let off = move || hidden.with(|hidden| hidden.contains(&key));
            legend(
                line.name.clone(),
                Drawn::color(&line),
                move || SharedString::from(value.get()),
                off,
                move || {
                    hidden.update(|hidden| match hidden.iter().position(|k| *k == key) {
                        Some(at) => {
                            hidden.remove(at);
                        }
                        None => hidden.push(key),
                    });
                },
            )
        })
        .collect()
}

pub fn chart(chart: Chart, player: &Rc<Player>, hidden: Hidden, times: Memo<bool>) -> View {
    let base = Drawn::new(chart, player, hidden);
    let over = base.clone();
    let width = signal(0.0_f32);
    let of = player.clone();
    let foot = move || if times.get() { TIMES } else { NO_TIMES };
    let area = view()
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(painted(move |w, h| lines(&base, w, h, foot(), times.get())))
        .child(
            painted(move |w, h| cursor(&over, w, h, foot())).pointer_events(PointerEvents::None),
        );
    moves_time(area, player, move || across(&of, width.get_untracked()))
}

/// Round values between two, about `most` of them
pub fn round(low: f64, high: f64, most: f64) -> Vec<f64> {
    let rough = (high - low) / most.max(1.0);
    if !(rough.is_finite() && rough > 0.0) {
        return Vec::new();
    }
    let power = 10f64.powf(rough.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0].map(|by| by * power);
    let step = steps.into_iter().find(|s| *s >= rough).unwrap_or(steps[3]);
    let (first, last) = ((low / step).ceil() as i64, (high / step).floor() as i64);
    (first..=last).map(|i| i as f64 * step).collect()
}

/// The decimals that tell round values apart
pub fn decimals_of(values: &[f64]) -> usize {
    match values {
        [first, second, ..] => (-(second - first).log10() - 1e-9).ceil().clamp(0.0, 4.0) as usize,
        // Alone, it may be of any step
        [only] => (0..4)
            .find(|by| (only * 10f64.powi(*by)).fract() == 0.0)
            .unwrap_or(4) as usize,
        [] => 0,
    }
}

/// The lines, over their grid and their zones
fn lines(of: &Drawn, w: f32, h: f32, foot: f32, times: bool) -> Painter {
    let player = &of.player;
    let across = across(player, w);
    let bottom = (h - foot).max(TOP + 1.0);
    let (low, high) = of.scale(across.right - across.left);
    let y = |v: f64| bottom - (bottom - TOP) * ((v - low) / (high - low).max(1e-9)) as f32;
    let duration = of
        .lines
        .iter()
        .any(|line| line.channel.info().quantity == Quantity::Duration);
    let mut p = Painter::new().font(CANVAS_MONO).line_width(1.0);

    let zones = of.chart.zones(&player.flight, units(), || high, high);
    for zone in zones {
        let (from, to) = (zone.from.clamp(low, high), zone.to.clamp(low, high));
        let tone = match zone.tone {
            Tone::Caution => WARNING,
            Tone::Danger => ERROR,
        };
        p = p.fill_color(color(tone).opacity(0.1)).fill_rect(
            across.left,
            y(to),
            across.right - across.left,
            y(from) - y(to),
        );
    }

    p = p
        .text_align(CanvasTextAlign::Right)
        .text_baseline(CanvasTextBaseline::Middle)
        .stroke_color(color(line()));
    let ticks = match duration {
        true => round(low / 60.0, high / 60.0, f64::from((bottom - TOP) / 34.0))
            .into_iter()
            .map(|v| v * 60.0)
            .collect(),
        false => round(low, high, f64::from((bottom - TOP) / 34.0)),
    };
    for t in across.ticks() {
        let at = across.x(t);
        p = segment(p, [at, TOP], [at, bottom]);
    }
    let decimals = decimals_of(&ticks);
    for v in ticks {
        let at = y(v);
        p = segment(p, [across.left, at], [across.right, at]);
        // Not cut by the edges
        if at > TOP + 3.0 && at < h - 5.0 {
            let text = match duration {
                true => minutes(v),
                false => number(v, decimals),
            };
            p = p
                .fill_color(color(look::ink_3()))
                .fill_text(&text, 40.0, at);
        }
    }
    if times {
        p = write_times(p, across, h - 7.0);
    }

    p = p
        .save()
        .begin_path()
        .rect(rect(
            across.left,
            TOP - 1.0,
            across.right - across.left,
            bottom - TOP + 2.0,
        ))
        .clip()
        .line_join(LineJoin::Round);
    for limit in of.chart.limits(&player.flight) {
        p = p
            .stroke_color(color(ERROR).opacity(0.6))
            .line_dash(&[px(4.0), px(4.0)]);
        p = segment(p, [across.left, y(limit)], [across.right, y(limit)]).line_dash(&[]);
    }
    let most = (across.right - across.left) as usize;
    for line in of.shown() {
        let ink = color(Drawn::color(line));
        let (width, opacity) = match line.pen {
            Pen::Solid | Pen::Area => (1.5, 1.0),
            Pen::Thin => (1.0, 0.9),
            Pen::Faint => (1.0, 0.4),
        };
        p = p.stroke_color(ink.opacity(opacity)).line_width(width);
        let runs = player
            .curves()
            .runs(line.channel, across.from, across.to, most);
        for run in runs {
            let at =
                |point: &[f64; 2]| (across.x(point[0]), y(line_value(line, units(), point[1])));
            let (first, rest) = run.split_first().expect("a run has a point");
            let start = at(first);
            p = p.begin_path().move_to(start.0, start.1);
            for (x, y) in rest.iter().map(at) {
                p = p.line_to(x, y);
            }
            p = p.stroke();
            if line.pen == Pen::Area {
                let end = across.x(run[run.len() - 1][0]);
                p = p
                    .line_to(end, bottom)
                    .line_to(start.0, bottom)
                    .close_path()
                    .fill_color(ink.opacity(0.16))
                    .fill();
            }
        }
    }
    p.restore()
}

/// The times along an axis, centered on where they are
pub fn write_times(mut p: Painter, across: Across, y: f32) -> Painter {
    p = p
        .font(CANVAS_MONO)
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_color(color(look::ink_3()));
    for t in across.ticks() {
        let x = across.x(t);
        if x > across.left + 14.0 && x < across.right - 14.0 {
            p = p.fill_text(&clock(t), x, y);
        }
    }
    p
}

/// The playhead and the time under the pointer, over the lines
fn cursor(of: &Drawn, w: f32, h: f32, foot: f32) -> Painter {
    let player = &of.player;
    let across = across(player, w);
    let bottom = (h - foot).max(TOP + 1.0);
    let mut p = Painter::new().line_width(1.5).line_cap(LineCap::Round);
    let inside = |t: f64| (across.from..=across.to).contains(&t);
    if let Some(t) = player.pointed.get().filter(|t| inside(*t)) {
        let x = across.x(t);
        p = p.stroke_color(color(look::ink_3())).line_width(1.0);
        p = segment(p, [x, TOP], [x, bottom]).line_width(1.5);
    }
    let playhead = player.playhead.get();
    if inside(playhead) {
        let x = across.x(playhead);
        p = p.stroke_color(color(ACCENT));
        p = segment(p, [x, TOP], [x, bottom]);
    }
    let t = player.read_at();
    if !inside(t) {
        return p;
    }
    let (low, high) = of.scale(across.right - across.left);
    for line in of.shown() {
        let value = player.channels().value_at(line.channel, t);
        let Some(v) = value.filter(|v| v.is_finite()) else {
            continue;
        };
        let v = line_value(line, units(), v);
        if v < low || v > high {
            continue;
        }
        let y = bottom - (bottom - TOP) * ((v - low) / (high - low).max(1e-9)) as f32;
        p = p
            .begin_path()
            .arc(across.x(t), y, 4.0, 0.0, std::f32::consts::TAU)
            .fill_color(color(Drawn::color(line)))
            .fill()
            .stroke_color(color(CONTENT))
            .stroke();
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_written_are_round() {
        assert_eq!(round(0.0, 100.0, 5.0), [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(round(-3.0, 12.0, 3.0), [0.0, 5.0, 10.0]);
        assert!(round(2.0, 2.0, 3.0).is_empty());
        // Of a flight that stays low, by half a meter
        assert_eq!(decimals_of(&round(-0.5, 5.4, 14.0)), 1);
        assert_eq!(decimals_of(&round(0.0, 0.1, 4.0)), 2);
        assert_eq!(decimals_of(&round(0.0, 10.0, 10.0)), 0);
        assert_eq!(decimals_of(&[0.5]), 1);
    }
}
