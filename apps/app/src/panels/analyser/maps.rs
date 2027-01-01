//! The spectrum of a channel by the throttle, the motors' speed or the time, as maps in colors.

use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::analysis::{
    self, Named, Worked, blur, filter_name, level_text, top,
};
use dronerefly_flight_display::format::number;
use dronerefly_flight_drawing::chart::round;
use dronerefly_model::analyser::{Measure, Versus, VersusMap};
use dronerefly_model::{Filter, FilterKind};
use nsh_base::{SliderValue, slider};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;

use super::super::plot::{FOOT, LEFT, RIGHT, figures};
use super::super::{rect, segment};
use super::{Analyser, Done, band, filter_named, measured, unit};
use crate::fingers::Fingers;
use crate::look::{self, CANVAS_FONT, CANVAS_MONO, line, mono};
use crate::player::Player;
use crate::work::Shared;

/// What the colors of the density may go between
const DECIBELS_MOST: (f64, f64) = (-120.0, 60.0);
/// Between the darkest and the brightest, as shares of the whole scale at least
const APART: f64 = 0.02;
/// The moves of the aircraft are under this frequency, so much louder than its noise that the
/// colors are not fitted to them
const MOVES: f64 = 10.0;
/// The levels the colors go between at first, as shares of all of them in order
const FITTED: (f64, f64) = (0.1, 0.995);
/// The least between them, in decibels
const SPREAD: f64 = 20.0;
/// The density of a channel that doesn't move
const SILENCE: f64 = -119.0;
/// The pieces a row is read from at least
const ENOUGH: usize = 3;
/// The rows too little was measured in
const UNMEASURED: [u8; 3] = [0x2c, 0x2d, 0x33];
/// The filters and the motors over the maps, apart from their colors
const FILTERS: u32 = 0xffffff;
const MOTORS: u32 = 0xff9ad2;
/// Points between two maps
const GAP: f32 = 8.0;
const TOP: f32 = 4.0;
/// The scale of the colors
const SCALE: f32 = 84.0;

/// The colors of a map, a pixel for each frequency across and each row up
struct Heat {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

/// From quiet to loud: a dark blue, blue, cyan and yellow, told apart whatever the eyes see of
/// red and green
fn heat(value: f64) -> [u8; 3] {
    const STOPS: [[f64; 3]; 4] = [
        [14.0, 18.0, 40.0],
        [38.0, 70.0, 190.0],
        [43.0, 160.0, 200.0],
        [244.0, 224.0, 77.0],
    ];
    let value = if value.is_finite() { value } else { 0.0 };
    let at = value.clamp(0.0, 1.0) * (STOPS.len() - 1) as f64;
    let index = (at as usize).min(STOPS.len() - 2);
    let t = at - index as f64;
    [0, 1, 2].map(|k| (STOPS[index][k] * (1.0 - t) + STOPS[index + 1][k] * t) as u8)
}

/// The pixels of values that go between two
fn pixels(values: impl Iterator<Item = f64>, (low, high): (f64, f64)) -> Arc<[u8]> {
    let span = (high - low).max(1e-12);
    let colors = values.flat_map(|v| {
        let [r, g, b] = heat((v - low) / span);
        [r, g, b, 0xff]
    });
    colors.collect::<Vec<u8>>().into()
}

/// Whether a row has enough to be read, with the ones next to it: the throttle that only goes
/// through a level says nothing of it
fn is_measured(map: &VersusMap, row: usize) -> bool {
    let least = if map.versus == Versus::Time {
        1
    } else {
        ENOUGH
    };
    let near = row.saturating_sub(1)..(row + 2).min(map.pieces.len());
    map.pieces[near].iter().sum::<usize>() >= least
}

/// The pixels of a map, from its top row: gray where too little was measured
fn rows_pixels(map: &VersusMap, cells: &[Vec<f64>], between: (f64, f64)) -> Arc<[u8]> {
    let mut all = Vec::new();
    for (row, cells) in cells.iter().enumerate().rev() {
        if is_measured(map, row) {
            all.extend_from_slice(&pixels(cells.iter().copied(), between));
        } else {
            let [r, g, b] = UNMEASURED;
            all.extend([r, g, b, 0xff].repeat(cells.len()));
        }
    }
    all.into()
}

/// The levels of the maps from a frequency to another, in order
fn levels(maps: &[Named], (from, to): (f64, f64)) -> Vec<f64> {
    let mut levels = Vec::new();
    for (_, map) in maps {
        let first = map.frequencies.partition_point(|f| *f < from);
        let last = map.frequencies.partition_point(|f| *f <= to);
        let shown = map.rows.iter().filter_map(|row| row.get(first..last));
        levels.extend(shown.flatten().filter(|v| v.is_finite()));
    }
    levels.sort_by(f64::total_cmp);
    levels
}

/// The decibels the colors go between at first, of levels in order
fn fitted(levels: &[f64]) -> (f64, f64) {
    let heard = &levels[levels.partition_point(|v| *v < SILENCE)..];
    let Some(last) = heard.len().checked_sub(1) else {
        return (-40.0, 10.0);
    };
    let at = |share: f64| heard[(last as f64 * share) as usize];
    let high = at(FITTED.1).ceil().min(DECIBELS_MOST.1);
    let low = at(FITTED.0).floor().min(high - SPREAD);
    (low.max(DECIBELS_MOST.0), high)
}

/// The same for amplitudes, as places on their scale
fn fitted_places(levels: &[f64], most: f64) -> (f64, f64) {
    let last = levels.len().saturating_sub(1) as f64;
    let high = levels.get((last * FITTED.1) as usize).copied();
    (0.0, place(high.unwrap_or(most), most).clamp(0.1, 1.0))
}

/// Where an amplitude is on the scale up to the loudest: its cube root, that the noise has more
/// than its very end
fn place(value: f64, most: f64) -> f64 {
    (value / most).cbrt()
}

fn at_place(place: f64, most: f64) -> f64 {
    place.powi(3) * most
}

/// Where the maps are, side by side
#[derive(Clone, Copy)]
struct Room {
    w: f32,
    h: f32,
    count: usize,
    /// The frequencies at the left edge and at the right one
    from: f64,
    to: f64,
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
        self.width() * ((f - self.from) / (self.to - self.from).max(1e-12)) as f32
    }

    fn y(&self, level: f64) -> f32 {
        let share = (level - self.low) / (self.high - self.low).max(1e-12);
        self.bottom() - (self.bottom() - TOP) * share as f32
    }

    fn level(&self, y: f32) -> f64 {
        let share = (self.bottom() - y) / (self.bottom() - TOP);
        self.low + (self.high - self.low) * f64::from(share)
    }

    /// The map at a place across, and the frequency there
    fn across(&self, x: f32) -> Option<(usize, f64)> {
        (0..self.count).find_map(|index| {
            let x = x - self.left(index);
            let inside = (0.0..=self.width()).contains(&x);
            let share = f64::from(x / self.width());
            inside.then_some((index, self.from + (self.to - self.from) * share))
        })
    }

    /// The same, for a point over them
    fn under(&self, [x, y]: [f32; 2]) -> Option<(usize, f64)> {
        let inside = (TOP..=self.bottom()).contains(&y);
        inside.then(|| self.across(x)).flatten()
    }
}

pub fn maps(done: Shared<Done>, analyser: &Rc<Analyser>, player: &Rc<Player>) -> View {
    let Worked::Map(named, _) = &done.0.worked else {
        return view();
    };
    let named: Rc<[Named]> = named.clone().into();
    let (kind, channel) = (done.0.key.kind, done.0.key.channel);
    let all = || named.iter().map(|(_, map)| &**map);
    let end = all().map(|map| top(map.rate)).fold(1.0, f64::max);
    let low = all().map(|map| map.low).fold(f64::INFINITY, f64::min);
    let high = all().map(|map| map.high).fold(f64::NEG_INFINITY, f64::max);
    let (versus, measure) = (named[0].1.versus, named[0].1.measure);
    let density = measure == Measure::Density;
    let (zoomed, dragged) = (analyser.zoomed, analyser.dragged);

    // On one scale: what is as loud in either is as bright
    let of = named.clone();
    let most = computed(move || {
        let levels = levels(&of, zoomed.within(end));
        levels.last().copied().unwrap_or(0.0).max(1e-12)
    });
    let of = named.clone();
    let first = computed(move || {
        let (from, to) = zoomed.within(end);
        // Unless only the moves are shown
        let from = if to > 2.0 * MOVES {
            from.max(MOVES)
        } else {
            from
        };
        let levels = levels(&of, (from, to));
        match density {
            true => fitted(&levels),
            false => fitted_places(&levels, most.get()),
        }
    });
    let scale = computed(move || match dragged.get() {
        Some((of, by, ends)) if (of, by) == (channel, measure) => ends,
        _ => first.get(),
    });
    let of = named.clone();
    let background = computed(move || if density { scale.get().0 } else { 0.0 });
    let cells = computed(move || {
        let maps = of.iter().map(|(_, map)| blur(&map.rows, background.get()));
        Shared(Rc::new(maps.collect::<Vec<_>>()))
    });
    let between = computed(move || {
        let (low, high) = scale.get();
        match density {
            true => (low, high),
            false => (at_place(low, most.get()), at_place(high, most.get())),
        }
    });
    let of = named.clone();
    let heats = computed(move || {
        let between = between.get();
        let heats = cells.with(|cells| {
            let heats = of.iter().zip(cells.0.iter()).map(|((_, map), rows)| Heat {
                width: rows.first().map_or(0, Vec::len) as u32,
                height: rows.len() as u32,
                pixels: rows_pixels(map, rows, between),
            });
            heats.collect::<Vec<_>>()
        });
        Shared(Rc::new(heats))
    });

    let size = signal((0.0_f32, 0.0_f32));
    let count = named.len();
    let room = move || {
        let (w, h) = size.get();
        let (from, to) = zoomed.within(end);
        Room {
            w,
            h,
            count,
            from,
            to,
            low,
            high,
        }
    };
    // The colors under what is drawn over them: a pixel has its middle at its frequency
    let images = named.iter().enumerate().map(|(index, (_, map))| {
        let step = map.frequencies.get(1).copied().unwrap_or(1.0);
        let wide = map.frequencies.len() as f64 * step;
        let (from, to) = (map.low, map.high);
        let source = move || {
            heats.with(|heats| {
                let heat = &heats.0[index];
                ImageSrc::rgba(heat.width, heat.height, heat.pixels.clone())
            })
        };
        let [r, g, b] = heat(0.0);
        view()
            .absolute()
            .overflow_hidden()
            .bg(rgb(u32::from_be_bytes([0, r, g, b])))
            .left(move || px(room().left(index)))
            .top(px(TOP))
            .w(move || px(room().width()))
            .h(move || px(room().bottom() - TOP))
            .child(
                image(source)
                    .absolute()
                    .left(move || px(room().x(-step / 2.0)))
                    .top(move || px(room().y(to) - TOP))
                    .w(move || {
                        let room = room();
                        px(room.x(wide - step / 2.0) - room.x(-step / 2.0))
                    })
                    .h(move || px(room().y(from) - room().y(to)))
                    .object_fit(ResizeMode::Stretch),
            )
    });
    let images: Vec<View> = images.collect();
    let pointed = signal(None::<[f32; 2]>);
    let (overlay, flight) = (analyser.overlay, player.flight.clone());
    let filters = computed(move || analysis::filters(&flight, overlay.get(), channel));
    let over_time = versus == Versus::Time;
    let (unit, playhead) = (unit(kind, channel), player.playhead);
    let by = match versus {
        Versus::Throttle => "by throttle",
        Versus::Rpm => "by motor speed",
        Versus::Time => "over time",
    };
    let head = figures()
        .child(measured(format!("{unit} {by}"), &done.0.key, player))
        .child(view().flex_1())
        .child(shades(scale, density, between, move |ends| {
            dragged.set(Some((channel, measure, ends)));
        }));
    let maps = named.clone();
    let over = canvas(move || {
        let room = room();
        if room.w < 1.0 || room.h < 1.0 {
            return Painter::new();
        }
        let mut p = Painter::new();
        for (index, (name, map)) in maps.iter().enumerate() {
            p = filters.with(|filters| over_map(p, &room, index, *name, map, filters));
        }
        p = p
            .font(CANVAS_MONO)
            .fill_color(color(look::ink_3()))
            .text_align(CanvasTextAlign::Right)
            .text_baseline(CanvasTextBaseline::Middle);
        for part in 0..=4 {
            let level = room.low + (room.high - room.low) * f64::from(part) / 4.0;
            let y = room.y(level).clamp(TOP + 6.0, room.bottom() - 6.0);
            p = p.fill_text(&level_text(versus, level), LEFT - 6.0, y);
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
        let map = &maps[index].1;
        let level = room.level(at[1]);
        let column = map.frequencies.partition_point(|x| *x < f);
        let row = map.rows.get(map.row_of(level));
        let value = row
            .and_then(|row| row.get(column))
            .filter(|v| v.is_finite() && is_measured(map, map.row_of(level)));
        let unit = if density { "dB" } else { &unit };
        let value = value.map_or(", no data".to_owned(), |v| {
            format!(", {} {unit}", number(*v, 1))
        });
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
    // Over time, a drag moves the playhead rather than the frequencies
    let fingers = Fingers::default();
    let mut whole = zoomed.moves(whole, &fingers, end, !over_time, move |x| {
        let room = untracked(room);
        let (from, to) = (room.from, room.to);
        let at = room.across(x).map_or((from + to) / 2.0, |(_, f)| f);
        (at, (to - from) / f64::from(room.width()))
    });
    if over_time {
        let (grabbed, dragged) = (player.clone(), player.clone());
        whole = whole
            .claim_touches(TouchClaim::on_start())
            .on_responder_grant(move |event: &ResponderEvent| {
                grabbed.seek(untracked(room).level(event.location.y.0));
            })
            .on_responder_move(move |event: &ResponderEvent| {
                // They zoom
                if !fingers.are_two() {
                    dragged.seek(untracked(room).level(event.location.y.0));
                }
            });
    }
    view().flex_1().child(head).child(whole)
}

/// The scale of the colors, whose two ends are dragged: under the first all is dark, over the
/// other all is bright
fn shades(
    scale: Memo<(f64, f64)>,
    density: bool,
    between: Memo<(f64, f64)>,
    drag: impl Fn((f64, f64)) + 'static,
) -> View {
    let (least, most) = if density { DECIBELS_MOST } else { (0.0, 1.0) };
    let share = move |v: f64| ((v - least) / (most - least)) as f32;
    let strip = || {
        let steps = (0..64).map(|i| f64::from(i) / 63.0);
        ImageSrc::rgba(64, 1, pixels(steps, (0.0, 1.0)))
    };
    let edge = |i| {
        let [r, g, b] = heat(i);
        rgb(u32::from_be_bytes([0, r, g, b]))
    };
    let read = move |v: f64| match density {
        true => format!("{v:.0} dB"),
        false => number(v, if v < 1.0 { 2 } else { 1 }),
    };
    let ends = slider()
        .accessibility_label("Brightest")
        .start_accessibility_label("Darkest")
        .min(least)
        .max(most)
        .step(if density { 1.0 } else { 0.01 })
        .value(move || {
            let (low, high) = scale.get();
            Some(SliderValue::Range(low, high))
        })
        .on_change(move |value: &SliderValue| {
            let apart = (most - least) * APART;
            if value.end() - value.start() >= apart {
                drag((value.start(), value.end()));
            }
        })
        .absolute()
        .inset_0()
        .cursor_pointer()
        .track_class("h-full justify-center")
        .thumb_class(
            "w-[5px] h-[14px] rounded-[2px] bg-white border border-black/40 focus-visible:h-[18px]",
        );
    let bar = view()
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .top(px(7.0))
        .h(px(6.0))
        .rounded(px(3.0))
        .overflow_hidden()
        .bg(edge(0.0))
        .child(
            view()
                .absolute()
                .top(px(0.0))
                .bottom(px(0.0))
                .right(px(0.0))
                .left(move || percentage(share(scale.get().1)))
                .bg(edge(1.0)),
        )
        .child(
            image(strip())
                .absolute()
                .top(px(0.0))
                .h(px(6.0))
                .left(move || percentage(share(scale.get().0)))
                .w(move || percentage(share(scale.get().1) - share(scale.get().0)))
                .object_fit(ResizeMode::Stretch),
        );
    let faint = |text: Text| text.text_color(look::ink_3());
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .pr(px(RIGHT))
        .child(faint(mono(move || {
            SharedString::from(read(between.get().0))
        })))
        .child(
            view()
                .w(px(SCALE))
                .h(px(20.0))
                .test_id("shades")
                .child(bar)
                .child(ends),
        )
        .child(faint(mono(move || {
            SharedString::from(read(between.get().1))
        })))
}

/// Whether the colors were changed, and what puts them back
pub fn first_colors(analyser: &Analyser, player: &Player) -> Option<impl Fn() + use<>> {
    let measure = analyser.kind.get().map()?.1;
    let channel = analyser.channel(&player.flight)?;
    let dragged = analyser.dragged;
    let (of, by, _) = dragged.get()?;
    ((of, by) == (channel, measure)).then_some(move || dragged.set(None))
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
        .rect(rect(left, TOP, room.width(), bottom - TOP))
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
    p = p
        .stroke_color(rgb(FILTERS).to_hsla().opacity(0.8))
        .line_dash(&[]);
    p = p
        .font(CANVAS_FONT)
        .fill_color(rgb(FILTERS).to_hsla())
        .text_align(CanvasTextAlign::Left)
        .text_baseline(CanvasTextBaseline::Middle);
    for filter in filters {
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
                let max = filter.max_hz.unwrap_or(filter.hz);
                let (from, to) = band(filter).unwrap_or((filter.hz, max));
                let p = segment(p, [x(from), TOP], [x(from), bottom]);
                segment(p, [x(to), TOP], [x(to), bottom])
            }
        };
    }
    let [r, g, b] = heat(0.0);
    let ground = rgb(u32::from_be_bytes([0, r, g, b])).to_hsla();
    let inks = (ground.opacity(0.6), rgb(FILTERS).to_hsla());
    let named = filters.iter().filter(|filter| filter.hz <= room.to);
    for (row, filter) in named.enumerate() {
        let row = row + usize::from(name.is_some());
        let (at, y) = (x(filter.hz), TOP + 10.0 + row as f32 * 14.0);
        let right = left + room.width();
        p = filter_named(p, &filter_name(filter), [at, y], (left, right), inks);
    }
    if let Some(name) = name {
        p = p
            .fill_color(rgb(0xffffff).to_hsla())
            .text_align(CanvasTextAlign::Left)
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
    for f in round(room.from, room.to, most) {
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
    fn a_map_goes_from_a_dark_blue_to_yellow() {
        assert_eq!(heat(-1.0), [14, 18, 40]);
        assert_eq!(heat(f64::NAN), [14, 18, 40]);
        assert_eq!(heat(2.0), [244, 224, 77]);
    }

    #[test]
    fn the_colors_are_fitted_to_the_levels() {
        // A channel at rest for a part: its silence is left out
        let mut levels = vec![-120.0; 500];
        levels.extend((0..=1000).map(|i| -60.0 + f64::from(i) * 0.04));
        assert_eq!(fitted(&levels), (-56.0, -20.0));
        // Nearly the same everywhere: not all of the colors for nothing
        assert_eq!(fitted(&[-30.0, -29.5]), (-50.0, -30.0));
        assert_eq!(fitted(&[-120.0]), (-40.0, 10.0));
        assert_eq!(fitted_places(&[], 1.0), (0.0, 1.0));
        assert!((at_place(place(0.17, 4.36), 4.36) - 0.17).abs() < 1e-12);
    }

    #[test]
    fn the_frequencies_shown_fill_each_map() {
        let room = Room {
            w: LEFT + RIGHT + GAP + 400.0,
            h: 200.0,
            count: 2,
            from: 100.0,
            to: 300.0,
            low: 0.0,
            high: 100.0,
        };
        assert_eq!((room.x(100.0), room.x(300.0)), (0.0, 200.0));
        let middle = room.left(1) + 100.0;
        assert_eq!(room.under([middle, 50.0]), Some((1, 200.0)));
        assert_eq!(room.under([middle, 199.0]), None);
    }
}
