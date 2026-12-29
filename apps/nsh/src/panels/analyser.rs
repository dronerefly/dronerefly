//! The analyses of a channel over the whole flight: its spectrum as curves, or as maps by the
//! throttle, the motors' speed or the time, before its filters and after, and the error of the
//! gyro against what was asked.

use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::Hue;
use dronerefly_flight_display::analysis::{
    self, DENSITY_PEAK_FROM, ERROR_GROUPS, ERROR_SHOWN, FREQUENCY_PEAK_FROM, KINDS, Kind, Method,
    Named, Overlay, SCALE_FROM, Worked, before_after, blur, choice_label, filter_name, level_text,
    roll_gyro, top,
};
use dronerefly_flight_display::format::number;
use dronerefly_model::analyser::{Curve, ErrorBySetpoint, Measure, Versus, VersusMap};
use dronerefly_model::{BodyAxis, Channel, Filter, FilterKind, Flight};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineJoin};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;

use super::plot::{FOOT, LEFT, Plot, RIGHT, message};
use super::{painted, segment};
use crate::look::{self, CANVAS_FONT, CANVAS_MONO, ERROR, INK, hue, line};
use crate::menu::{Row, menu};
use crate::player::Player;
use crate::work::{Desk, Shared};

/// The maps of the density go from black to white between these, in decibels
const DECIBELS: (f64, f64) = (-40.0, 10.0);
/// The filters over the maps, apart from their reds, and the motors
const CUTOFF: u32 = 0x8cf09c;
const MOTORS: u32 = 0x7fd8ff;
/// Points between two maps
const GAP: f32 = 8.0;
const TOP: f32 = 4.0;

/// The analysers of the views, each with its own choices
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// By the throttle, before the filters and after
    Heat,
    Spectrum,
    Error,
    /// The vertical acceleration over time
    Vibration,
}

impl Slot {
    pub const ALL: [Slot; 4] = [Slot::Heat, Slot::Spectrum, Slot::Error, Slot::Vibration];

    pub fn kind(self) -> Kind {
        match self {
            Slot::Heat => Kind::FrequencyByThrottle,
            Slot::Spectrum => Kind::Density,
            Slot::Error => Kind::ErrorBySetpoint,
            Slot::Vibration => Kind::DensityByTime,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Slot::Heat => "heat",
            Slot::Spectrum => "spectrum",
            Slot::Error => "error",
            Slot::Vibration => "vibration-spectrum",
        }
    }

    /// The channel it opens with
    fn channel(self, flight: &Flight, choices: &[Channel]) -> Option<Channel> {
        match self {
            Slot::Vibration => {
                Some(Channel::Acceleration(BodyAxis::Up)).filter(|c| choices.contains(c))
            }
            _ => roll_gyro(flight, choices),
        }
    }

    pub fn is_in(self, flight: &Flight) -> bool {
        let available = analysis::channels(flight);
        let choices = analysis::choices(flight, self.kind(), &available);
        self.channel(flight, &choices).is_some()
    }
}

/// The colors of a map, a pixel for each frequency across and each row up
struct Heat {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

struct Done {
    kind: Kind,
    channel: Channel,
    worked: Worked,
    /// One for each map
    heats: Vec<Heat>,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    kind: Kind,
    channel: Channel,
    pair: bool,
}

pub struct Analyser {
    pub kind: Signal<Kind>,
    /// The channel picked; the slot's until then
    picked: Signal<Option<Channel>>,
    /// Before the filters and after, side by side
    pair: Signal<bool>,
    available: Rc<Vec<Channel>>,
    first: Option<Channel>,
    desk: Rc<Desk<Key, Done>>,
}

impl Analyser {
    pub fn new(slot: Slot, flight: &Flight) -> Rc<Analyser> {
        let available = analysis::channels(flight);
        let choices = analysis::choices(flight, slot.kind(), &available);
        Rc::new(Analyser {
            kind: signal(slot.kind()),
            picked: signal(None),
            pair: signal(slot == Slot::Heat),
            first: slot.channel(flight, &choices),
            available: Rc::new(available),
            desk: Desk::new(),
        })
    }

    /// What to work out: a kind that can't be of the channel picked is of the first it can be of
    fn key(&self, flight: &Flight) -> Option<Key> {
        let kind = self.kind.get();
        let choices = analysis::choices(flight, kind, &self.available);
        let known = self.picked.get().or(self.first);
        let channel = known
            .filter(|channel| choices.contains(channel))
            .or_else(|| roll_gyro(flight, &choices))
            .or_else(|| choices.first().copied())?;
        let pair = self.pair.get() && kind.map().is_some();
        Some(Key {
            kind,
            channel,
            pair,
        })
    }

    /// The menus beside its title
    pub fn menus(self: &Rc<Self>, player: &Rc<Player>) -> Vec<View> {
        let (named, of) = (self.clone(), player.clone());
        let name = move || match named.key(&of.flight) {
            Some(key) => choice_label(key.kind, key.channel),
            None => "Channel".to_owned(),
        };
        let (offered, of) = (self.clone(), player.clone());
        let channels = menu(name, "Channel", false, move || {
            let key = offered.key(&of.flight);
            let kind = offered.kind.get();
            let picked = offered.picked;
            analysis::choices(&of.flight, kind, &offered.available)
                .into_iter()
                .map(|channel| {
                    let on = key.is_some_and(|key| key.channel == channel);
                    Row::choice(choice_label(kind, channel), on, move || {
                        picked.set(Some(channel));
                    })
                })
                .collect()
        });
        let (kind, pair, analyser, of) = (self.kind, self.pair, self.clone(), player.clone());
        let kinds = menu(
            || "Analysis".to_owned(),
            "Analysis",
            false,
            move || {
                let mut rows: Vec<Row> = KINDS
                    .into_iter()
                    .map(|(other, name)| {
                        Row::choice(name, kind.get() == other, move || kind.set(other))
                    })
                    .collect();
                let has_both = analyser.key(&of.flight).is_some_and(|key| {
                    key.kind.map().is_some()
                        && before_after(&of.flight, key.channel, &analyser.available).is_some()
                });
                if has_both {
                    rows.push(Row::Heading("Maps".into()));
                    rows.push(Row::choice(
                        "Before and after the filters",
                        pair.get(),
                        move || {
                            pair.update(|pair| *pair = !*pair);
                        },
                    ));
                }
                rows
            },
        );
        vec![channels, kinds]
    }

    pub fn panel(self: &Rc<Self>, player: &Rc<Player>) -> View {
        let (asked, of) = (self.clone(), player.clone());
        let wanted = computed(move || asked.key(&of.flight));
        let (desk, flight, available) = (
            self.desk.clone(),
            player.flight.clone(),
            self.available.clone(),
        );
        effect(move || {
            let Some(key) = wanted.get() else { return };
            let (flight, available) = (flight.clone(), available.clone());
            desk.ask(key, move |key| {
                let (flight, key) = (flight.clone(), *key);
                let pair = key
                    .pair
                    .then(|| before_after(&flight, key.channel, &available))
                    .flatten();
                move || {
                    let method = Method::new(key.kind);
                    let time = (0.0, flight.end());
                    let worked = analysis::work(&flight, method, key.channel, &[], pair, time);
                    let heats = match &worked {
                        Worked::Map(maps, _) => heats(maps),
                        _ => Vec::new(),
                    };
                    Done {
                        kind: key.kind,
                        channel: key.channel,
                        worked,
                        heats,
                    }
                }
            });
        });
        let (result, player) = (self.desk.result, player.clone());
        view().flex_1().overflow_hidden().child(dynamic(move || {
            let done = result.get();
            // Nothing of what was asked before under the new names
            let done = done.filter(|done| {
                wanted
                    .get()
                    .is_some_and(|key| key.kind == done.0.kind && key.channel == done.0.channel)
            });
            let Some(done) = done else {
                return painted(|w, h| message(w, h, "Working it out…"));
            };
            match &done.0.worked {
                Worked::Nothing(why) => {
                    let why = *why;
                    painted(move |w, h| message(w, h, why))
                }
                Worked::Curves(_) => curves(done.clone(), &player),
                Worked::Error(..) => errors(done.clone()),
                Worked::Map(..) => maps(done.clone(), &player),
            }
        }))
    }
}

/// From quiet to loud: black, then red, yellow and white
fn heat(value: f64) -> [u8; 3] {
    const STOPS: [[f64; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [138.0, 10.0, 10.0],
        [232.0, 42.0, 16.0],
        [255.0, 196.0, 48.0],
        [255.0, 255.0, 255.0],
    ];
    let at = value.clamp(0.0, 1.0) * (STOPS.len() - 1) as f64;
    let index = (at as usize).min(STOPS.len() - 2);
    let t = at - index as f64;
    [0, 1, 2].map(|k| (STOPS[index][k] * (1.0 - t) + STOPS[index + 1][k] * t) as u8)
}

/// The maps in colors, on one scale: the brightest of either is white
fn heats(maps: &[Named]) -> Vec<Heat> {
    let density = maps[0].1.measure == Measure::Density;
    let background = if density { DECIBELS.0 } else { 0.0 };
    let cells: Vec<Vec<Vec<f64>>> = maps
        .iter()
        .map(|(_, map)| blur(&map.rows, background))
        .collect();
    let (low, high) = match density {
        true => DECIBELS,
        false => {
            let all = cells.iter().flatten().flatten();
            (0.0, all.fold(1e-12_f64, |most, v| most.max(*v)))
        }
    };
    cells
        .iter()
        .map(|rows| {
            let width = rows.first().map_or(0, Vec::len);
            let colors = rows
                .iter()
                .rev()
                .flatten()
                .flat_map(|v| {
                    let [r, g, b] = heat((v - low) / (high - low));
                    [r, g, b, 0xff]
                })
                .collect::<Vec<u8>>();
            Heat {
                width: width as u32,
                height: rows.len() as u32,
                pixels: colors.into(),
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

fn unit(kind: Kind, channel: Channel) -> String {
    let unit = channel.info().unit;
    match kind {
        Kind::Density | Kind::DensityByThrottle | Kind::DensityByRpm | Kind::DensityByTime => {
            "dB".to_owned()
        }
        _ => unit.to_owned(),
    }
}

fn curves(done: Shared<Done>, player: &Rc<Player>) -> View {
    let pointed = signal(None::<f32>);
    let filters = analysis::filters(&player.flight, Overlay::Auto, done.0.channel);
    let drawn = painted(move |w, h| {
        let Worked::Curves(curves) = &done.0.worked else {
            return Painter::new();
        };
        let curve: &Curve = &curves[0].1;
        let density = done.0.kind == Kind::Density;
        let unit = unit(done.0.kind, done.0.channel);
        let end = top(curve.rate);
        let points = || {
            let points = curve.frequencies.iter().zip(&curve.values).skip(1);
            points.map(|(f, v)| [*f, *v]).filter(|p| p[1].is_finite())
        };
        let (low, high) = points()
            .filter(|p| density || p[0] >= SCALE_FROM)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                (low.min(p[1]), high.max(p[1]))
            });
        let floor = if density { low } else { 0.0 };
        let (floor, ceiling) = match floor.is_finite() && high > floor {
            true => (floor, high + (high - floor) * 0.08),
            false => (0.0, 1.0),
        };
        let plot = Plot::new(w, h, (0.0, end), (floor, ceiling));
        let decimals = if ceiling - floor < 5.0 { 2 } else { 0 };
        let mut p = plot.grid(|f| format!("{f:.0} Hz"), |v| number(v, decimals));
        p = over_curves(plot.clip(p), &plot, &filters, end);
        let shown = reduced(points(), &plot);
        let ink = color(hue(Hue::Blue));
        if let (Some(first), Some(last)) = (shown.first(), shown.last()) {
            let foot = [[last[0], floor], [first[0], floor]];
            p = plot
                .path(p, shown.iter().copied().chain(foot))
                .close_path()
                .fill_color(ink.opacity(0.14))
                .fill();
            p = plot
                .path(p, shown.iter().copied())
                .stroke_color(ink)
                .line_width(1.4)
                .line_join(LineJoin::Round)
                .stroke();
        }
        let from = if density {
            DENSITY_PEAK_FROM
        } else {
            FREQUENCY_PEAK_FROM
        };
        let read = |v: f64| match density {
            true => format!("{v:.1} {unit}"),
            false => format!("{} {unit}", number(v, 2)),
        };
        if let Some((f, v)) = curve.peak(from) {
            let (x, y) = (plot.x(f), plot.y(v));
            let right = x > (plot.left + plot.right) / 2.0;
            p = p
                .fill_color(color(ERROR))
                .begin_path()
                .arc(x, y, 3.5, 0.0, std::f32::consts::TAU)
                .fill()
                .font(CANVAS_FONT)
                .text_baseline(CanvasTextBaseline::Middle)
                .text_align(match right {
                    true => CanvasTextAlign::Right,
                    false => CanvasTextAlign::Left,
                })
                .fill_text(
                    &format!("Loudest at {f:.0} Hz, {}", read(v)),
                    if right { x - 9.0 } else { x + 9.0 },
                    y.max(plot.top + 8.0),
                );
        }
        p = p.restore();
        let Some(x) = pointed.get().filter(|x| plot.has(*x)) else {
            return p;
        };
        let f = plot.t(x);
        let rows = curve
            .at(f)
            .map(|v| (hue(Hue::Blue), read(v), [x, plot.y(v)]));
        plot.pointed(p, x, &format!("{f:.0} Hz"), rows.into_iter().collect())
    });
    super::plot::points(drawn, pointed)
}

/// The two ends of what a filter takes out, if it is a band
fn band(filter: &Filter) -> Option<(f64, f64)> {
    match (filter.kind, filter.cutoff_hz, filter.max_hz) {
        (FilterKind::Notch, Some(cutoff), _) => Some((cutoff, 2.0 * filter.hz - cutoff)),
        (FilterKind::DynamicNotch, _, Some(max)) => Some((filter.hz, max)),
        _ => None,
    }
}

fn over_curves(mut p: Painter, plot: &Plot, filters: &[Filter], end: f64) -> Painter {
    let ink = color(hue(Hue::Green));
    p = p
        .font(CANVAS_FONT)
        .text_baseline(CanvasTextBaseline::Middle)
        .line_width(1.2);
    for (row, filter) in filters.iter().filter(|f| f.hz <= end).enumerate() {
        if let Some((from, to)) = band(filter) {
            let (from, to) = (plot.x(from), plot.x(to.min(end)));
            p = p.fill_color(ink.opacity(0.1)).fill_rect(
                from,
                plot.top,
                to - from,
                plot.bottom - plot.top,
            );
        }
        let x = plot.x(filter.hz);
        p = p.stroke_color(ink).fill_color(ink);
        p = segment(p, [x, plot.top], [x, plot.bottom]);
        let right = x > (plot.left + plot.right) / 2.0;
        p = p
            .text_align(match right {
                true => CanvasTextAlign::Right,
                false => CanvasTextAlign::Left,
            })
            .fill_text(
                &filter_name(filter),
                if right { x - 5.0 } else { x + 5.0 },
                plot.top + 8.0 + row as f32 * 14.0,
            );
    }
    p
}

fn errors(done: Shared<Done>) -> View {
    let pointed = signal(None::<f32>);
    let drawn = painted(move |w, h| {
        let Worked::Error(error, _) = &done.0.worked else {
            return Painter::new();
        };
        let error: &ErrorBySetpoint = error;
        let end = (error.error.len() as f64).max(ERROR_SHOWN);
        let groups = error.groups(end, ERROR_GROUPS);
        let most = groups.iter().filter(|v| v.is_finite());
        let most = most.fold(1.0_f64, |most, v| most.max(*v));
        let plot = Plot::new(w, h, (0.0, end), (0.0, most * 1.15));
        let mut p = plot.grid(|asked| format!("{asked:.0} °/s"), |v| number(v, 0));
        let width = end / ERROR_GROUPS as f64;
        let ink = color(hue(Hue::Blue));
        let over = pointed.get().filter(|x| plot.has(*x));
        let over = over.map(|x| (plot.t(x) / width) as usize);
        for (index, value) in groups.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            let from = plot.x(index as f64 * width) + 2.0;
            let to = plot.x((index + 1) as f64 * width) - 2.0;
            let y = plot.y(*value);
            p = p
                .fill_color(ink.opacity(if over == Some(index) { 1.0 } else { 0.75 }))
                .fill_rect(from, y, (to - from).max(1.0), plot.bottom - y);
            if to - from > 24.0 {
                p = p
                    .font(CANVAS_MONO)
                    .fill_color(color(INK))
                    .text_align(CanvasTextAlign::Center)
                    .fill_text(&number(*value, 1), (from + to) / 2.0, y - 8.0);
            }
        }
        p.font(CANVAS_FONT)
            .fill_color(color(look::ink_2()))
            .text_align(CanvasTextAlign::Right)
            .fill_text(
                "Mean error by the rate asked for",
                plot.right,
                plot.top + 8.0,
            )
    });
    super::plot::points(drawn, pointed)
}

/// Where the maps are, side by side
#[derive(Clone, Copy)]
struct Room {
    w: f32,
    h: f32,
    count: usize,
    /// Hertz at the right edge
    end: f64,
    /// The bottom and the top of the rows
    low: f64,
    high: f64,
}

impl Room {
    fn width(&self) -> f32 {
        let count = self.count as f32;
        ((self.w - LEFT - RIGHT - GAP * (count - 1.0)) / count).max(1.0)
    }

    fn left(&self, index: usize) -> f32 {
        LEFT + index as f32 * (self.width() + GAP)
    }

    fn bottom(&self) -> f32 {
        (self.h - FOOT).max(TOP + 1.0)
    }

    /// From the left of its map
    fn x(&self, f: f64) -> f32 {
        self.width() * (f / self.end) as f32
    }

    fn y(&self, level: f64) -> f32 {
        let share = (level - self.low) / (self.high - self.low).max(1e-12);
        self.bottom() - (self.bottom() - TOP) * share as f32
    }

    fn level(&self, y: f32) -> f64 {
        let share = (self.bottom() - y) / (self.bottom() - TOP);
        self.low + (self.high - self.low) * f64::from(share)
    }

    /// The map at a point, and the frequency there
    fn under(&self, [x, y]: [f32; 2]) -> Option<(usize, f64)> {
        if !(TOP..=self.bottom()).contains(&y) {
            return None;
        }
        (0..self.count).find_map(|index| {
            let x = x - self.left(index);
            let inside = (0.0..=self.width()).contains(&x);
            inside.then(|| (index, self.end * f64::from(x / self.width())))
        })
    }
}

fn maps(done: Shared<Done>, player: &Rc<Player>) -> View {
    let Worked::Map(named, _) = &done.0.worked else {
        return view();
    };
    let named = named.clone();
    let all = || named.iter().map(|(_, map)| &**map);
    let end = all().map(|map| top(map.rate)).fold(1.0, f64::max);
    let low = all().map(|map| map.low).fold(f64::INFINITY, f64::min);
    let high = all().map(|map| map.high).fold(f64::NEG_INFINITY, f64::max);
    let size = signal((0.0_f32, 0.0_f32));
    let count = named.len();
    let room = move || {
        let (w, h) = size.get();
        Room {
            w,
            h,
            count,
            end,
            low,
            high,
        }
    };
    // The colors under what is drawn over them: a pixel has its middle at its frequency
    let images = named
        .iter()
        .zip(&done.0.heats)
        .enumerate()
        .map(|(index, ((_, map), heat))| {
            let step = map.frequencies.get(1).copied().unwrap_or(1.0);
            let wide = f64::from(heat.width) * step;
            let (from, to) = (map.low, map.high);
            view()
                .absolute()
                .overflow_hidden()
                .bg(rgb(0x000000))
                .left(move || px(room().left(index)))
                .top(px(TOP))
                .w(move || px(room().width()))
                .h(move || px(room().bottom() - TOP))
                .child(
                    image(ImageSrc::rgba(heat.width, heat.height, heat.pixels.clone()))
                        .absolute()
                        .left(move || px(room().x(-step / 2.0)))
                        .top(move || px(room().y(to) - TOP))
                        .w(move || px(room().x(wide)))
                        .h(move || px(room().y(from) - room().y(to)))
                        .object_fit(ResizeMode::Stretch),
                )
        });
    let images: Vec<View> = images.collect();
    let pointed = signal(None::<[f32; 2]>);
    let filters = analysis::filters(&player.flight, Overlay::Auto, done.0.channel);
    let over_time = named[0].1.versus == Versus::Time;
    let (unit, playhead) = (unit(done.0.kind, done.0.channel), player.playhead);
    let over = canvas(move || {
        let room = room();
        if room.w < 1.0 || room.h < 1.0 {
            return Painter::new();
        }
        let mut p = Painter::new();
        for (index, (name, map)) in named.iter().enumerate() {
            p = over_map(p, &room, index, *name, map, &filters);
        }
        p = p
            .font(CANVAS_MONO)
            .fill_color(color(look::ink_3()))
            .text_align(CanvasTextAlign::Right)
            .text_baseline(CanvasTextBaseline::Middle);
        for part in 0..=4 {
            let level = room.low + (room.high - room.low) * f64::from(part) / 4.0;
            let y = room.y(level).clamp(TOP + 6.0, room.bottom() - 6.0);
            p = p.fill_text(&level_text(named[0].1.versus, level), LEFT - 6.0, y);
        }
        if over_time {
            let y = room.y(playhead.get());
            p = p.stroke_color(rgb(0xffffff).to_hsla()).line_width(1.0);
            for index in 0..room.count {
                let left = room.left(index);
                p = segment(p, [left, y], [left + room.width(), y]);
            }
        }
        let Some((at, (index, f))) = pointed.get().and_then(|at| Some((at, room.under(at)?)))
        else {
            return p;
        };
        let map = &named[index].1;
        let level = room.level(at[1]);
        let column = map.frequencies.partition_point(|x| *x < f);
        let row = map.rows.get(map.row_of(level));
        let value = row
            .and_then(|row| row.get(column))
            .filter(|v| v.is_finite());
        let value = value.map_or(String::new(), |v| format!(", {} {unit}", number(*v, 1)));
        let left = room.left(index);
        p = p
            .stroke_color(rgb(0xffffff).to_hsla().opacity(0.45))
            .line_width(1.0);
        p = segment(p, [at[0], TOP], [at[0], room.bottom()]);
        p = segment(p, [left, at[1]], [left + room.width(), at[1]]);
        let right = at[0] > left + room.width() / 2.0;
        let y = if at[1] < TOP + 20.0 {
            at[1] + 12.0
        } else {
            at[1] - 10.0
        };
        p.font(CANVAS_FONT)
            .fill_color(rgb(0xffffff).to_hsla())
            .text_align(match right {
                true => CanvasTextAlign::Right,
                false => CanvasTextAlign::Left,
            })
            .fill_text(
                &format!("{f:.0} Hz, {}{value}", level_text(map.versus, level)),
                if right { at[0] - 8.0 } else { at[0] + 8.0 },
                y,
            )
    })
    .size_full();
    let whole = view()
        .flex_1()
        .overflow_hidden()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .on_mouse_move(move |event: &MouseEvent| {
            pointed.set(Some([event.position.x.0, event.position.y.0]));
        })
        .on_mouse_leave(move |_: &MouseEvent| pointed.set(None))
        .children(images)
        .child(view().absolute().inset_0().child(over));
    if !over_time {
        return whole;
    }
    // Over time, a drag moves the playhead
    let (grabbed, dragged) = (player.clone(), player.clone());
    whole
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |event: &ResponderEvent| {
            grabbed.seek(untracked(room).level(event.location.y.0));
        })
        .on_responder_move(move |event: &ResponderEvent| {
            dragged.seek(untracked(room).level(event.location.y.0));
        })
}

/// The motors and the filters over a map, its name and its frequencies
fn over_map(
    mut p: Painter,
    room: &Room,
    index: usize,
    name: Option<&str>,
    map: &VersusMap,
    filters: &[Filter],
) -> Painter {
    let (left, bottom) = (room.left(index), room.bottom());
    let x = |f: f64| left + room.x(f);
    let step = (map.high - map.low) / map.rows.len().max(1) as f64;
    let level = |row: usize| map.low + (row as f64 + 0.5) * step;
    p = p
        .save()
        .begin_path()
        .rect(super::rect(left, TOP, room.width(), bottom - TOP))
        .clip();
    // Where the noise of the motors is, and of its harmonics
    p = p
        .stroke_color(rgb(MOTORS).to_hsla())
        .line_width(1.2)
        .line_dash(&[px(1.5), px(3.0)]);
    for harmonic in [1.0, 2.0, 3.0] {
        p = match map.versus {
            Versus::Rpm => segment(
                p,
                [x(map.low * harmonic), room.y(map.low)],
                [x(map.high * harmonic), room.y(map.high)],
            ),
            _ => through(p, &map.motors, |row, hz| {
                (x(hz * harmonic), room.y(level(row)))
            }),
        };
    }
    p = p.stroke_color(rgb(CUTOFF).to_hsla()).line_dash(&[]);
    p = p
        .font(CANVAS_FONT)
        .fill_color(rgb(CUTOFF).to_hsla())
        .text_align(CanvasTextAlign::Left)
        .text_baseline(CanvasTextBaseline::Middle);
    for (row, filter) in filters.iter().enumerate() {
        p = match (filter.kind, map.versus, filter.max_hz) {
            // One that follows the throttle bends with it
            (FilterKind::Lowpass, Versus::Throttle, Some(_)) => {
                let mut p = p.begin_path();
                for part in 0..=20 {
                    let throttle = f64::from(part) / 20.0;
                    let (x, y) = (x(filter.cutoff_at(throttle)), room.y(throttle * 100.0));
                    p = if part == 0 {
                        p.move_to(x, y)
                    } else {
                        p.line_to(x, y)
                    };
                }
                p.stroke()
            }
            (FilterKind::Lowpass, Versus::Time, Some(_)) => {
                through(p, &map.throttle, |row, throttle| {
                    (x(filter.cutoff_at(throttle)), room.y(level(row)))
                })
            }
            _ => {
                let (from, to) = band(filter).unwrap_or((filter.hz, filter.hz));
                let p = segment(p, [x(from), TOP], [x(from), bottom]);
                segment(p, [x(to), TOP], [x(to), bottom])
            }
        };
        let row = row + usize::from(name.is_some());
        let y = TOP + 10.0 + row as f32 * 14.0;
        p = p.fill_text(&filter_name(filter), x(filter.hz) + 5.0, y);
    }
    if let Some(name) = name {
        p = p
            .fill_color(rgb(0xffffff).to_hsla())
            .fill_text(name, left + 7.0, TOP + 10.0);
    }
    p = p
        .restore()
        .stroke_color(color(line()))
        .line_width(1.0)
        .font(CANVAS_MONO)
        .fill_color(color(look::ink_3()))
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle);
    let most = f64::from(room.width() / 84.0);
    for f in super::chart::round(0.0, room.end, most) {
        let at = x(f);
        if at > left + 16.0 && at < left + room.width() - 20.0 {
            p = p.fill_text(&format!("{f:.0} Hz"), at, bottom + FOOT - 7.0);
        }
    }
    p
}

/// A line through the rows that have a value, cut at those without
fn through(p: Painter, values: &[f64], point: impl Fn(usize, f64) -> (f32, f32)) -> Painter {
    let mut p = p.begin_path();
    let mut drawing = false;
    for (row, value) in values.iter().enumerate() {
        if !value.is_finite() {
            drawing = false;
            continue;
        }
        let (x, y) = point(row, *value);
        p = if drawing {
            p.line_to(x, y)
        } else {
            p.move_to(x, y)
        };
        drawing = true;
    }
    p.stroke()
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
    fn a_map_goes_from_black_to_white() {
        assert_eq!(heat(-1.0), [0, 0, 0]);
        assert_eq!(heat(2.0), [255, 255, 255]);
    }
}
