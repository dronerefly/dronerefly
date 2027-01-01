//! The amplitude or the density of a channel by frequency, with others over it.

use std::rc::Rc;

use dronerefly_flight_display::Hue;
use dronerefly_flight_display::analysis::{
    self, CURVE_HUES, CURVES, DENSITY_PEAK_FROM, FREQUENCY_PEAK_FROM, Kind, SCALE_FROM, Worked,
    filter_name, top,
};
use dronerefly_flight_display::format::number;
use dronerefly_flight_display::window::decimals_for;
use dronerefly_model::Filter;
use nsh_core::canvas::{CanvasTextBaseline, LineJoin};
use nsh_core::prelude::*;

use super::super::plot::{Plot, figures, legend, points};
use super::super::{painted, segment};
use super::{Analyser, Done, band, filter_named, measured, told, unit};
use crate::fingers::Fingers;
use crate::look::{CANVAS_FONT, CONTENT, ERROR, hue};
use crate::player::Player;
use crate::work::Shared;

struct Line {
    name: String,
    ink: AdaptiveColor,
    /// From a file
    dashed: bool,
    points: Vec<[f64; 2]>,
}

/// The curves worked out, then those from files
fn lines(done: &Done, analyser: &Analyser) -> Vec<Line> {
    let Worked::Curves(curves) = &done.worked else {
        return Vec::new();
    };
    let own = curves.iter().map(|(channel, curve)| {
        let points = curve.frequencies.iter().zip(&curve.values).skip(1);
        let points = points.map(|(f, v)| [*f, *v]);
        (channel.label(), false, points.collect::<Vec<_>>())
    });
    let imported = analyser.imported.get().into_iter();
    let files = imported
        .filter(|curve| curve.density == (done.key.kind == Kind::Density))
        .map(|curve| (format!("{} (file)", curve.name), true, curve.points));
    own.chain(files)
        .take(CURVES)
        .zip(CURVE_HUES)
        .map(|((name, dashed, mut points), ink)| {
            points.retain(|p| p[1].is_finite());
            Line {
                name,
                ink: hue(ink),
                dashed,
                points,
            }
        })
        .collect()
}

/// The most and the least of what falls on each point across, in its order
fn reduced(points: impl Iterator<Item = [f64; 2]>, plot: &Plot) -> Vec<[f64; 2]> {
    let mut kept: Vec<[f64; 2]> = Vec::new();
    let mut here: Option<(i32, [f64; 2], [f64; 2])> = None;
    let push = |kept: &mut Vec<[f64; 2]>, low: [f64; 2], high: [f64; 2]| {
        let (first, last) = if low[0] <= high[0] {
            (low, high)
        } else {
            (high, low)
        };
        kept.push(first);
        if last != first {
            kept.push(last);
        }
    };
    for point in points {
        let x = plot.x(point[0]) as i32;
        here = Some(match here {
            Some((at, low, high)) if at == x => (
                at,
                if point[1] < low[1] { point } else { low },
                if point[1] > high[1] { point } else { high },
            ),
            before => {
                if let Some((_, low, high)) = before {
                    push(&mut kept, low, high);
                }
                (x, point, point)
            }
        });
    }
    if let Some((_, low, high)) = here {
        push(&mut kept, low, high);
    }
    kept
}

/// The lowest and the highest of the curves, a little room left over them
fn extent<'a>(points: impl Iterator<Item = &'a [f64; 2]>, density: bool) -> (f64, f64) {
    let (low, high) = points
        .filter(|p| density || p[0] >= SCALE_FROM)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
            (low.min(p[1]), high.max(p[1]))
        });
    let floor = if density { low } else { 0.0 };
    match floor.is_finite() && high > floor {
        true => (floor, high + (high - floor) * 0.08),
        false => (0.0, 1.0),
    }
}

pub fn curves(done: &Shared<Done>, analyser: &Rc<Analyser>, player: &Rc<Player>) -> View {
    let Worked::Curves(worked) = &done.0.worked else {
        return view();
    };
    let main = &worked[0].1;
    let (kind, channel) = (done.0.key.kind, done.0.key.channel);
    let density = kind == Kind::Density;
    let unit = unit(kind, channel);
    let end = top(main.rate);
    let peak = main.peak(match density {
        true => DENSITY_PEAK_FROM,
        false => FREQUENCY_PEAK_FROM,
    });
    let read = move |v: f64| match density {
        true => format!("{v:.1} dB"),
        false => number(v, 2),
    };
    let lines = Rc::new(lines(&done.0, analyser));
    let hidden = analyser.hidden;
    let names = lines.iter().map(|line| {
        let (name, key) = (line.name.clone(), line.name.clone());
        legend(
            line.name.clone(),
            line.ink,
            || SharedString::from(""),
            move || hidden.with(|hidden| hidden.contains(&name)),
            move || {
                hidden.update(|hidden| match hidden.contains(&key) {
                    true => hidden.retain(|name| *name != key),
                    false => hidden.push(key.clone()),
                });
            },
        )
    });
    let loudest = peak.map(|(f, v)| {
        let dot = view().size(px(7.0)).rounded(px(4.0)).bg(ERROR);
        let says = format!("Loudest at {f:.0} Hz, {}", read(v));
        view()
            .flex_row()
            .items_center()
            .pl(px(5.0))
            .child(dot)
            .child(told(says))
    });
    let head = figures()
        .children(names.collect::<Vec<_>>())
        .child(measured(unit, &done.0.key, player))
        .children(loudest);

    let pointed = signal(None::<f32>);
    let (overlay, flight, zoomed) = (analyser.overlay, player.flight.clone(), analyser.zoomed);
    let drawn = painted(move |w, h| {
        let filters = analysis::filters(&flight, overlay.get(), channel);
        let (from, to) = zoomed.within(end);
        let shown: Vec<&Line> = hidden.with(|hidden| {
            let shown = lines.iter().filter(|line| !hidden.contains(&line.name));
            shown.collect()
        });
        let seen = |p: &&[f64; 2]| (from..=to).contains(&p[0]);
        let all = shown
            .iter()
            .flat_map(|line| line.points.iter().filter(seen));
        let (floor, ceiling) = extent(all, density);
        let plot = Plot::new(w, h, (from, to), (floor, ceiling));
        let decimals = decimals_for(ceiling - floor);
        let p = plot.grid(|f| format!("{f:.0} Hz"), |v| number(v, decimals));
        let mut p = over_curves(plot.clip(p), &plot, &filters, to);
        for line in &shown {
            // One more at each end, for the line to go to the edges
            let first = line.points.partition_point(|p| p[0] < from);
            let last = line.points.partition_point(|p| p[0] <= to);
            let points = &line.points[first.saturating_sub(1)..(last + 1).min(line.points.len())];
            let points = reduced(points.iter().copied(), &plot);
            let ink = color(line.ink);
            if let ([only], Some(first), Some(last)) = (&*shown, points.first(), points.last())
                && !only.dashed
            {
                let foot = [[last[0], floor], [first[0], floor]];
                p = plot
                    .path(p, points.iter().copied().chain(foot))
                    .close_path()
                    .fill_color(ink.opacity(0.14))
                    .fill();
            }
            let dash = [px(4.0), px(4.0)];
            p = plot
                .path(p, points.into_iter())
                .stroke_color(ink)
                .line_width(1.4)
                .line_join(LineJoin::Round)
                .line_dash(if line.dashed { &dash } else { &[] })
                .stroke();
        }
        p = p.line_dash(&[]);
        let is_shown = shown.first().is_some_and(|line| line.name == lines[0].name);
        if let Some((f, v)) = peak.filter(|_| is_shown) {
            p = p
                .fill_color(color(ERROR))
                .begin_path()
                .arc(plot.x(f), plot.y(v), 3.5, 0.0, std::f32::consts::TAU)
                .fill();
        }
        p = p.restore();
        let Some(x) = pointed.get().filter(|x| plot.has(*x)) else {
            return p;
        };
        let f = plot.t(x);
        let rows = shown.iter().filter_map(|line| {
            let at = line.points.partition_point(|p| p[0] < f);
            let before = line.points.get(at.saturating_sub(1))?;
            let nearest = match line.points.get(at) {
                Some(after) if after[0] - f < f - before[0] => after,
                _ => before,
            };
            let v = nearest[1];
            Some((line.ink, read(v), [x, plot.y(v)]))
        });
        plot.pointed(p, x, &format!("{f:.0} Hz"), rows.collect())
    });
    let width = signal(0.0_f32);
    let plot = move || Plot::new(width.get_untracked(), 0.0, zoomed.within(end), (0.0, 1.0));
    let area =
        points(drawn, pointed).on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0));
    let area = zoomed.moves(area, &Fingers::default(), end, true, move |x| {
        let plot = untracked(plot);
        let (from, to) = untracked(|| zoomed.within(end));
        (plot.t(x), (to - from) / f64::from(plot.right - plot.left))
    });
    view().flex_1().child(head).child(area)
}

/// The filters over the curves: a line where each is, two for one that moves, a band for what is
/// taken out
fn over_curves(mut p: Painter, plot: &Plot, filters: &[Filter], end: f64) -> Painter {
    let ink = color(hue(Hue::Green));
    p = p
        .font(CANVAS_FONT)
        .text_baseline(CanvasTextBaseline::Middle)
        .line_width(1.2)
        .stroke_color(ink);
    let dash = [px(4.0), px(4.0)];
    let up = |p, f: f64| {
        let x = plot.x(f);
        segment(p, [x, plot.top], [x, plot.bottom])
    };
    for filter in filters.iter().filter(|f| f.hz <= end) {
        if let Some((from, to)) = band(filter) {
            let (left, right) = (plot.x(from), plot.x(to.min(end)));
            p = p.fill_color(ink.opacity(0.1)).fill_rect(
                left,
                plot.top,
                right - left,
                plot.bottom - plot.top,
            );
            p = up(up(p.line_dash(&dash), from), to).line_dash(&[]);
        } else if let Some(max) = filter.max_hz {
            p = up(p.line_dash(&dash), max).line_dash(&[]);
        }
        p = up(p, filter.hz);
    }
    // Over all the lines, which are often close to each other
    for (row, filter) in filters.iter().filter(|f| f.hz <= end).enumerate() {
        let x = plot.x(filter.hz);
        let y = plot.top + 8.0 + row as f32 * 14.0;
        let ground = color(CONTENT).opacity(0.8);
        p = filter_named(
            p,
            &filter_name(filter),
            [x, y],
            (plot.left, plot.right),
            (ground, ink),
        );
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_spectrum_keeps_its_peaks_once_reduced() {
        let plot = Plot::new(256.0, 100.0, (0.0, 10_000.0), (0.0, 1.0));
        let points = (0..10_000).map(|i| [f64::from(i), if i == 5000 { 1.0 } else { 0.1 }]);
        let kept = reduced(points, &plot);
        assert!(kept.len() <= 2 * 202, "{}", kept.len());
        assert!(kept.contains(&[5000.0, 1.0]));
        assert!(kept.windows(2).all(|pair| pair[0][0] <= pair[1][0]));
    }

    #[test]
    fn the_scale_of_the_amplitude_leaves_the_sticks_out_of_it() {
        let points = [[1.0, 50.0], [80.0, 2.0], [200.0, 1.0]];
        assert_eq!(extent(points.iter(), false), (0.0, 2.16));
        let density = [[1.0, -10.0], [80.0, -60.0]];
        assert_eq!(extent(density.iter(), true), (-60.0, -6.0));
        assert_eq!(extent([].iter(), true), (0.0, 1.0));
    }
}
