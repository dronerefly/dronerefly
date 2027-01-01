//! What lies over the map: the battery, the status of the aircraft, its figures, its attitude,
//! and the buttons that move the view. On glass, light or dark as the theme.

use std::f32::consts::TAU;
use std::rc::Rc;

use dronerefly_flight_display::format::{clock, number};
use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ramp;
use dronerefly_flight_display::{Hue, Shade, states};
use dronerefly_model::{Angle, BatteryChannel, Channel, Link, Stick};
use nsh_core::prelude::*;

use super::shown::{Layer, battery, has, has_figure};
use super::{Map, Scene};
use crate::icons::{self, icon};
use crate::look::{Clicked, MONO, hint, line, on, small};
use crate::panels::attitude::{DIAL, Stands, TILT, dial, home_mark, tilt};
use crate::panels::{painted, rect, segment};
use crate::phone::{is_lying, is_phone};
use crate::player::Player;
use crate::settings::{settings, units};

pub const INK: AdaptiveColor = AdaptiveColor::rgb(0x16181d, 0xf4f5f7);
pub const RED: AdaptiveColor = AdaptiveColor::rgb(0xd63a37, 0xff6166);
pub const AMBER: AdaptiveColor = AdaptiveColor::rgb(0xd08a10, 0xffb93d);
const GREEN: AdaptiveColor = AdaptiveColor::rgb(0x1f9d60, 0x5ccf86);
/// Around what is marked on a bar
const RIM: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x101216);

/// The least width and height of a map it leaves room on
fn least(layer: Layer) -> (f32, f32) {
    match layer {
        Layer::Status => (320.0, 90.0),
        Layer::Attitude => (660.0, 230.0),
        Layer::Sticks => (340.0, 360.0),
        Layer::Gimbal => (600.0, 330.0),
        Layer::Legend => LEGEND,
        _ => (200.0, 60.0),
    }
}

/// What the two bars of a phone on its side take over the map
const BARS: f32 = 80.0;
const LEGEND: (f32, f32) = (760.0, 230.0);
/// Of a figure, and the least map they show on
const FIGURE: f32 = 67.5;
const FIGURES: (f32, f32) = (200.0, 150.0);

fn ink(opacity: f32) -> AdaptiveColor {
    INK.opacity(opacity)
}

/// What the glass is made of
pub fn pane() -> AdaptiveColor {
    AdaptiveColor::new(
        rgb(0xfbfbfc).to_hsla().opacity(0.82),
        rgb(0x101216).to_hsla().opacity(0.74),
    )
}

fn hsla([r, g, b]: [u8; 3]) -> Hsla {
    rgb(u32::from_be_bytes([0, r, g, b])).to_hsla()
}

pub fn glass() -> View {
    view()
        .absolute()
        .rounded(px(7.0))
        .bg(pane())
        .backdrop_blur(px(12.0))
        .border_1()
        .border_color(line())
        .text_color(INK)
}

fn at(player: &Player, channel: Channel, t: f64) -> Option<f64> {
    player
        .channels()
        .value_at(channel, t)
        .filter(|v| v.is_finite())
}

/// Whether the log has at a time what a layer shows: often not yet when it starts. The bar of the
/// battery stays, empty: it is as wide as the map, and would leave a hole.
fn is_told(player: &Player, layer: Layer, t: f64) -> bool {
    let has = |channel| at(player, channel, t).is_some();
    match layer {
        Layer::Attitude => has(Channel::Attitude(Angle::Roll)),
        Layer::Gimbal => has(Channel::Gimbal(Angle::Pitch)),
        Layer::Sticks => has(Channel::Stick(Stick::Roll)),
        _ => true,
    }
}

/// All that lies over the map, of what the flight has
pub fn over(map: &Rc<Map>) -> View {
    let player = &map.player;
    let (size, display) = (map.size, map.display);
    let figures_shown = figures_of(map);
    let shown_over = Layer::OVER
        .into_iter()
        .filter(|layer| layer.is_in(player.channels()));
    let layers: Vec<View> = shown_over
        .map(|layer| {
            let content = match layer {
                Layer::Status => status(map),
                Layer::Battery => charge(player),
                Layer::Attitude => attitude(player),
                Layer::Gimbal => gimbal(map),
                Layer::Sticks => sticks(player, figures_shown),
                _ => legend(map),
            };
            let of = player.clone();
            let is_told = computed(move || is_told(&of, layer, of.playhead.get()));
            let off = move || {
                let ((w, h), (least_w, least_h)) = (size.get(), least(layer));
                // As if its bars were always there: nothing comes nor goes with them
                let h = if is_lying() { h - BARS } else { h };
                let has_room = w >= least_w && h >= least_h;
                !has_room || !display.shown(|display| display.shows(layer)) || !is_told.get()
            };
            content.style_when(off, |s| s.hidden())
        })
        .collect();
    let inset = map.inset;
    view()
        .absolute()
        .left_0()
        .right_0()
        .top(move || px(inset.get().0))
        .bottom(move || px(inset.get().1))
        .pointer_events(PointerEvents::BoxNone)
        .children(layers)
        .child(figures(map, figures_shown))
        .child(buttons(map))
}

/// The charge left, against what the flight back needs and the warnings the pilot set
fn charge(player: &Rc<Player>) -> View {
    let of = player.clone();
    let level = battery(BatteryChannel::ChargeLevel);
    let now = move |channel| at(&of, channel, of.playhead.get());
    let read = now.clone();
    let text_of = move || read(level).map_or("–".to_owned(), |v| format!("{v:.0}%"));
    let read = now.clone();
    let left = move || {
        let left = read(battery(BatteryChannel::RemainingFlightTime));
        left.map_or("–:––".to_owned(), clock)
    };
    let bar = painted(move |w, h| {
        let x = |v: f64| w * (v / 100.0).clamp(0.0, 1.0) as f32;
        let y = h / 2.0;
        let mut p = rail(Painter::new().save(), w, y)
            .line_width(5.0)
            .stroke_color(color(ink(0.2)));
        p = segment(p, [0.0, y], [w, y]);
        let Some(charge) = now(level) else {
            return p.restore();
        };
        let set = |channel| now(battery(channel)).filter(|v| *v > 0.0);
        let critical = set(BatteryChannel::CriticalThreshold).unwrap_or(0.0);
        let low = set(BatteryChannel::LowThreshold)
            .unwrap_or(0.0)
            .max(critical);
        for (from, to, ink) in [
            (0.0, critical, RED),
            (critical, low, AMBER),
            (low, 100.0, GREEN),
        ] {
            let to = to.min(charge);
            if to > from {
                p = p.stroke_color(color(ink));
                p = segment(p, [x(from), y], [x(to), y]);
            }
        }
        p = p.restore();
        for (at, ink) in [(critical, RED), (low, AMBER)] {
            if at > 0.0 {
                p = knob(p, x(at), y, [2.0, 12.0], ink);
            }
        }
        if let Some(home) = set(BatteryChannel::ReturnCharge) {
            p = p
                .fill_color(color(RIM))
                .begin_path()
                .arc(x(home), y, 8.5, 0.0, TAU)
                .fill();
            p = home_mark(p, [x(home), y], 7.5);
        }
        knob(p, x(charge).clamp(3.0, w - 3.0), y, [4.0, 13.0], INK)
    });
    view()
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .h(px(24.0))
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .px(px(12.0))
        .bg(pane())
        .backdrop_blur(px(12.0))
        .text_color(INK)
        .child(view().flex_1().h_full().child(bar))
        // The bar keeps its length whatever they tell
        .child(figure(text_of).min_w(px(30.0)).text_right())
        .when(
            has(player, battery(BatteryChannel::RemainingFlightTime)),
            |v| {
                v.child(
                    figure(left)
                        .min_w(px(37.0))
                        .text_right()
                        .text_color(ink(0.7)),
                )
            },
        )
}

/// Keeps what is drawn next within a bar with round ends
fn rail(p: Painter, w: f32, y: f32) -> Painter {
    p.begin_path()
        .round_rect(rect(0.0, y - 2.5, w, 5.0), px(2.0))
        .clip()
}

/// A mark across a bar, round and apart from it
fn knob(p: Painter, x: f32, y: f32, [w, h]: [f32; 2], ink: AdaptiveColor) -> Painter {
    let shape = |p: Painter, more: f32| {
        let (w, h) = (w + 2.0 * more, h + 2.0 * more);
        p.begin_path()
            .round_rect(rect(x - w / 2.0, y - h / 2.0, w, h), px((w / 2.0).min(2.5)))
            .fill()
    };
    let p = shape(p.fill_color(color(RIM)), 1.0);
    shape(p.fill_color(color(ink)), 0.0)
}

fn figure(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .font_family(MONO)
        .text_size(px(12.0))
        .number_of_lines(1u32)
        .text_color(INK)
}

/// Bars of a signal, from 0 to 1
fn bars(level: impl Fn() -> f64 + 'static) -> View {
    view().w(px(20.0)).h(px(12.0)).child(painted(move |_, h| {
        let lit = (level() * 5.0).ceil() as usize;
        (0..5).fold(Painter::new(), |p, index| {
            let tall = 4.0 + index as f32 * 2.0;
            p.fill_color(color(ink(if index < lit { 0.95 } else { 0.28 })))
                .fill_rect(index as f32 * 4.0, h - tall, 3.0, tall)
        })
    }))
}

/// The top of what is under the bar of the battery, at the top of the map without it
fn under_charge(map: &Rc<Map>) -> impl Fn() -> Points + 'static {
    let (size, display) = (map.size, map.display);
    let has_charge = Layer::Battery.is_in(map.player.channels());
    move || {
        let ((w, h), (least_w, least_h)) = (size.get(), least(Layer::Battery));
        let is_shown = has_charge
            && w >= least_w
            && h >= least_h
            && display.shown(|display| display.shows(Layer::Battery));
        px(if is_shown { 34.0 } else { 10.0 })
    }
}

/// The mode, the recording, the satellites and the links
fn status(map: &Rc<Map>) -> View {
    let player = &map.player;
    let mut parts: Vec<View> = Vec::new();
    let part = || {
        let part = view().flex_row().flex_none().items_center();
        part.h(px(28.0)).gap(px(7.0)).px(px(12.0))
    };
    let name = |name: &'static str| small(name).text_color(ink(0.68));
    if !player.curves().modes.is_empty() {
        let of = player.clone();
        let mode = computed(move || {
            let mode = states::mode_at(&of.curves().modes, of.playhead.get());
            mode.map(|mode| (mode.label.clone(), mode.shade))
        });
        let dot = move || {
            let shade = mode.get().map(|(_, shade)| shade.unwrap_or(Shade::Normal));
            shade.map_or(crate::look::hue(Hue::Gray), |s| crate::look::state(s, ""))
        };
        parts.push(
            part()
                .child(view().size(px(8.0)).rounded(px(4.0)).bg(dot))
                .child(
                    small(move || mode.get().map_or("No mode".to_owned(), |(label, _)| label))
                        .text_color(INK)
                        .font_weight(FontWeight::MEDIUM),
                ),
        );
    }
    if !player.flight.recordings().is_empty() {
        let of = player.clone();
        let since = computed(move || {
            let t = of.playhead.get();
            of.flight.recording_at(t).map(|r| clock(t - r.span.start))
        });
        parts.push(
            part()
                .style_when(move || since.get().is_none(), |s| s.hidden())
                .child(view().size(px(8.0)).rounded(px(4.0)).bg(RED))
                .child(figure(move || since.get().unwrap_or_default()).text_color(RED)),
        );
    }
    if has(player, Channel::GnssSatellites) {
        let (of, level) = (player.clone(), player.clone());
        let count = computed(move || at(&of, Channel::GnssSatellites, of.playhead.get()));
        parts.push(
            part()
                .child(name("GPS"))
                .child(figure(move || {
                    count.get().map_or("–".to_owned(), |v| format!("{v:.0}"))
                }))
                .child(bars(move || {
                    let t = level.playhead.get();
                    // Fifteen satellites are plenty
                    at(&level, Channel::GnssSatellites, t).unwrap_or(0.0) / 15.0
                })),
        );
    }
    for (link, title) in [(Link::Uplink, "Up"), (Link::Downlink, "Down")] {
        let channel = Channel::Signal(link);
        if has(player, channel) {
            let of = player.clone();
            parts.push(part().child(name(title)).child(bars(move || {
                at(&of, channel, of.playhead.get()).unwrap_or(0.0) / 100.0
            })));
        }
    }
    let empty = parts.is_empty();
    let parts = parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| part.when(index > 0, |v| v.border_l_1().border_color(ink(0.12))));
    let size = map.size;
    glass()
        .left(px(10.0))
        .top(under_charge(map))
        .h(px(30.0))
        .flex_row()
        // Beside the buttons: those without room go to a line that isn't seen, the last first
        .max_w(move || px((size.get().0 - 20.0 - glass_size() - 10.0).max(0.0)))
        .flex_wrap()
        .overflow_hidden()
        .items_center()
        .children(parts)
        .when(empty, |v| v.opacity(0.0))
}

/// How large a button is: more under a finger
fn glass_size() -> f32 {
    match untracked(is_phone) {
        true => 40.0,
        false => 30.0,
    }
}

/// A button on the glass, over a map
pub fn glass_button(name: &'static str) -> View {
    view()
        .size(px(glass_size()))
        .items_center()
        .justify_center()
        .hover(|s| s.bg(on()))
        .label(name)
        .tooltip(hint(name))
}

pub fn sign(path: &'static str) -> Svg {
    icon(path).size(px(15.0)).text_color(INK)
}

/// The view's buttons: closer, farther, the whole flight, 3D and the north
fn buttons(map: &Rc<Map>) -> View {
    let size = map.size;
    // On a phone on its side: two fingers do the same
    let is_low = move || untracked(is_phone) && size.get().1 < 400.0;
    let (flat, heading) = (map.flat, map.heading);
    let act = |act: fn(&mut Scene)| {
        let map = map.clone();
        move || map.change(act)
    };
    let button = glass_button;
    let single = || glass().relative().overflow_hidden();
    let compass = painted(move |w, h| {
        let half = |p: Painter, ink: AdaptiveColor, up: f32| {
            p.fill_color(color(ink))
                .begin_path()
                .move_to(-3.6, 0.0)
                .line_to(0.0, up)
                .line_to(3.6, 0.0)
                .close_path()
                .fill()
        };
        let p = Painter::new()
            .translate(w / 2.0, h / 2.0)
            .rotate(Radians(-heading.get()));
        half(half(p, RED, -10.0), INK, 10.0)
    });
    view()
        .absolute()
        .right(px(10.0))
        .top(under_charge(map))
        .gap(px(6.0))
        .child(
            single()
                .style_when(is_low, |s| s.hidden())
                .child(
                    button("Zoom in")
                        .on_click(act(|s| s.zoom(0.6)))
                        .child(sign(icons::PLUS)),
                )
                .child(view().h(px(1.0)).bg(ink(0.12)))
                .child(
                    button("Zoom out")
                        .on_click(act(|s| s.zoom(1.0 / 0.6)))
                        .child(sign(icons::MINUS)),
                ),
        )
        .child(
            single().child(
                button("Fit flight")
                    .on_click(act(Scene::fit))
                    .child(sign(icons::FIT)),
            ),
        )
        .child(
            single().child(
                button("Toggle 3D").on_click(act(Scene::toggle_flat)).child(
                    small(move || SharedString::from(if flat.get() { "3D" } else { "2D" }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(INK),
                ),
            ),
        )
        .child(
            single()
                .style_when(is_low, |s| s.hidden())
                .rounded(px(glass_size() / 2.0))
                .child(
                    button("Reset to north")
                        .on_click(act(Scene::face_north))
                        .child(compass),
                ),
        )
}

/// The figures chosen that the flight has: the first where there is no room for all
fn figures_of(map: &Rc<Map>) -> Memo<Vec<MapValue>> {
    let (size, display, of) = (map.size, map.display, map.player.clone());
    computed(move || {
        // The height above the ground comes later
        of.grounded.get();
        let (w, h) = size.get();
        if w < FIGURES.0 || h < FIGURES.1 {
            return Vec::new();
        }
        display.shown(|display| {
            // Between the attitude and the legend, where they are
            let beside = match w {
                w if w >= LEGEND.0 && display.shows(Layer::Legend) => 170.0,
                w if w >= least(Layer::Attitude).0 && display.shows(Layer::Attitude) => 110.0,
                _ => 10.0,
            };
            let room = ((w - 2.0 * beside - 10.0) / FIGURE) as usize;
            let figures = display.figures.iter().copied();
            let figures = figures.filter(|figure| has_figure(&of, *figure));
            figures.take(room).collect()
        })
    })
}

fn figures(map: &Rc<Map>, shown_now: Memo<Vec<MapValue>>) -> View {
    let of = map.player.clone();
    let cells = dynamic(move || cells(&of, &shown_now.get()));
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(20.0))
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(
            glass()
                .relative()
                .flex_row()
                .py(px(6.0))
                .px(px(4.0))
                .style_when(move || shown_now.with(Vec::is_empty), |s| s.hidden())
                .child(cells),
        )
}

fn cells(player: &Rc<Player>, figures: &[MapValue]) -> Vec<View> {
    let cells = figures.iter().copied().enumerate().map(|(index, value)| {
        let of = player.clone();
        let channel = value.channel_of(player.channels());
        let quantity = channel.info().quantity;
        let now = computed(move || {
            at(&of, channel, of.playhead.get()).map_or("–".to_owned(), |v| {
                number(units().convert(quantity, v), value.precision())
            })
        });
        view()
            .min_w(px(66.0))
            .px(px(7.0))
            .items_center()
            .gap(px(1.0))
            .when(index > 0, |v| v.border_l_1().border_color(ink(0.12)))
            .child(
                text(value.name())
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .number_of_lines(1u32)
                    .text_color(ink(0.68)),
            )
            .child(
                view()
                    .flex_row()
                    .items_baseline()
                    .gap(px(1.0))
                    .child(figure(move || now.get()).text_size(px(14.0)))
                    .child(
                        text(move || SharedString::from(units().channel_unit(channel)))
                            .text_size(px(10.5))
                            .text_color(ink(0.6)),
                    ),
            )
    });
    cells.collect()
}

/// The horizon and the headings around it: the north and the way home on its edge
fn attitude(player: &Rc<Player>) -> View {
    let of = player.clone();
    view()
        .absolute()
        .left(px(6.0))
        .bottom(px(14.0))
        .size(px(2.0 * DIAL + 4.0))
        .pointer_events(PointerEvents::None)
        .child(painted(move |w, h| {
            let t = of.playhead.get();
            let angle = |angle| {
                let degrees = at(&of, Channel::Attitude(angle), t).unwrap_or(0.0);
                degrees.to_radians() as f32
            };
            let stands = Stands {
                roll: angle(Angle::Roll),
                pitch: angle(Angle::Pitch),
                yaw: Some(angle(Angle::Yaw)),
                home: home(&of, t),
            };
            dial(Painter::new().translate(w / 2.0, h / 2.0), &stands, pane())
        }))
}

/// Where home is from the aircraft, in radians clockwise from the north; none too near to tell
pub fn home(player: &Player, t: f64) -> Option<f32> {
    let summary = &player.flight.summary;
    let [lat, lon] = summary.home_position.or(summary.takeoff_position)?;
    let (from_lat, from_lon) = (
        at(player, Channel::Latitude, t)?,
        at(player, Channel::Longitude, t)?,
    );
    let (north, east) = (lat - from_lat, (lon - from_lon) * lat.to_radians().cos());
    // Degrees, about three meters
    (north.hypot(east) > 3e-5).then(|| east.atan2(north) as f32)
}

/// The two sticks, over the figures or where they would be
fn sticks(player: &Rc<Player>, figures: Memo<Vec<MapValue>>) -> View {
    let of = player.clone();
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom(move || match figures.with(Vec::is_empty) {
            true => px(20.0),
            false => px(72.0),
        })
        .items_center()
        .pointer_events(PointerEvents::None)
        .child(view().w(px(120.0)).h(px(54.0)).child(painted(move |w, h| {
            let t = of.playhead.get();
            let stick = |stick| at(&of, Channel::Stick(stick), t).unwrap_or(0.0) as f32;
            let [left, right] = settings().sticks.get().axes();
            let sides = [
                (27.0, stick(left[0]), stick(left[1])),
                (w - 27.0, stick(right[0]), stick(right[1])),
            ];
            sides.into_iter().fold(Painter::new(), |p, (x, right, up)| {
                let y = h / 2.0;
                // The gate is round here: a corner is on its edge
                let by = 18.0 / right.hypot(up).max(1.0);
                let to = [x + right * by, y - up * by];
                let p = p
                    .fill_color(color(pane()))
                    .begin_path()
                    .arc(x, y, 26.0, 0.0, TAU)
                    .fill()
                    .stroke_color(color(ink(0.25)))
                    .line_width(1.0)
                    .stroke();
                let p = segment(p, [x - 19.0, y], [x + 19.0, y]);
                let p = segment(p, [x, y - 19.0], [x, y + 19.0])
                    .stroke_color(color(ink(0.8)))
                    .line_width(2.0);
                segment(p, [x, y], to)
                    .fill_color(color(INK))
                    .begin_path()
                    .arc(to[0], to[1], 5.5, 0.0, TAU)
                    .fill()
            })
        })))
}

/// How far the camera looks down, on a scale
fn gimbal(map: &Rc<Map>) -> View {
    let (of, inked) = (map.player.clone(), map.clone());
    view()
        .absolute()
        .right(px(48.0))
        .top_0()
        .bottom_0()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(view().w(px(70.0)).h(px(150.0)).child(painted(move |w, h| {
            let pitch = at(&of, Channel::Gimbal(Angle::Pitch), of.playhead.get());
            let place = [w - TILT - 2.0, 10.0];
            tilt(Painter::new(), place, h - 20.0, pitch, inked.ink(), pane())
        })))
}

/// The colors of the track, from the first to the last
fn colored(w: f32, y: f32) -> Painter {
    const PARTS: usize = 40;
    let part = w / PARTS as f32;
    let p = (0..PARTS).fold(rail(Painter::new().save(), w, y), |p, index| {
        let ink = hsla(ramp(index as f32 / (PARTS - 1) as f32));
        p.fill_color(ink)
            .fill_rect(index as f32 * part, y - 2.5, part + 0.5, 5.0)
    });
    p.restore()
}

pub fn rainbow() -> View {
    painted(|w, h| colored(w, h / 2.0))
}

/// What the colors of the track tell, and its value now
fn legend(map: &Rc<Map>) -> View {
    let (of, player, display) = (map.clone(), map.player.clone(), map.display);
    // The scene has the track of the new color before this is asked
    let color_by = computed(move || display.shown(|display| display.color_by));
    let told = computed(move || {
        let (asked, _) = (color_by.get(), of.player.grounded.get());
        let scene = of.scene.borrow();
        let track = &scene.track;
        let range = track.range.filter(|_| track.color_by == asked)?;
        Some((track.drawn_by, range))
    });
    let of = map.clone();
    let level = computed(move || {
        let t = player.playhead.get();
        told.get()?;
        let scene = of.scene.borrow();
        scene.track.level(scene.track.at(t)?)
    });
    let end = move |last: bool| {
        move || {
            told.get().map_or(String::new(), |(by, (low, high))| {
                // The gradient goes the other way where the low values matter
                let value = if last != by.low_matters() { high } else { low };
                by.text(value, units())
            })
        }
    };
    let bar = painted(move |w, h| {
        let y = h / 2.0;
        let p = colored(w, y);
        match level.get() {
            Some(level) => knob(p, (w * level).clamp(3.0, w - 3.0), y, [4.0, h - 2.0], INK),
            None => p,
        }
    });
    glass()
        .right(px(10.0))
        .bottom(px(20.0))
        .w(px(150.0))
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(3.0))
        .items_center()
        .pointer_events(PointerEvents::None)
        .style_when(move || told.with(Option::is_none), |s| s.hidden())
        .child(
            text(move || told.get().map_or("", |(by, _)| by.label()).to_owned())
                .text_size(px(11.0))
                .line_height(px(14.0))
                .text_color(ink(0.68)),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(figure(end(false)).text_size(px(10.0)))
                .child(view().flex_1().h(px(15.0)).child(bar))
                .child(figure(end(true)).text_size(px(10.0))),
        )
}
