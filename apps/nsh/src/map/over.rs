//! What lies over the map: the battery, the status of the aircraft, its figures, its attitude,
//! and the buttons that move the view. On glass, light or dark as the theme.

use std::f32::consts::{PI, TAU};
use std::rc::Rc;

use dronerefly_flight_display::format::{clock, number};
use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ramp;
use dronerefly_flight_display::{Hue, Shade, states};
use dronerefly_model::{Angle, BatteryChannel, BatteryId, Channel, Link, Stick};
use nsh_core::canvas::LineCap;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use super::{Map, scene::Scene};
use crate::icons::{self, icon};
use crate::look::{Clicked, MONO, hint, line, on, small};
use crate::panels::{painted, rect, segment};
use crate::player::Player;
use crate::settings::{settings, units};

const INK: AdaptiveColor = AdaptiveColor::rgb(0x16181d, 0xf4f5f7);
const RED: AdaptiveColor = AdaptiveColor::rgb(0xd63a37, 0xff6166);
const AMBER: AdaptiveColor = AdaptiveColor::rgb(0xd08a10, 0xffb93d);
const GREEN: AdaptiveColor = AdaptiveColor::rgb(0x1f9d60, 0x5ccf86);
/// Around what is marked on a bar
const RIM: AdaptiveColor = AdaptiveColor::rgb(0xffffff, 0x101216);
/// Of the home point, as on the land
const HOME: u32 = 0xffb93d;

/// What can be shown over the map, or left out
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    Battery,
    Status,
    Figures,
    Attitude,
    Sticks,
    Gimbal,
    Legend,
    /// Around the aircraft, in the scene
    Obstacles,
}

impl Over {
    pub const ALL: [Over; 8] = [
        Over::Battery,
        Over::Status,
        Over::Figures,
        Over::Attitude,
        Over::Sticks,
        Over::Gimbal,
        Over::Legend,
        Over::Obstacles,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Over::Battery => "Battery",
            Over::Status => "Status",
            Over::Figures => "Figures",
            Over::Attitude => "Attitude",
            Over::Sticks => "Sticks",
            Over::Gimbal => "Gimbal",
            Over::Legend => "Color scale",
            Over::Obstacles => "Obstacles",
        }
    }

    /// The least width and height of a map it leaves room on
    fn least(self) -> (f32, f32) {
        match self {
            Over::Battery | Over::Obstacles => (200.0, 60.0),
            Over::Status => (320.0, 90.0),
            Over::Figures => (430.0, 150.0),
            Over::Attitude => (660.0, 230.0),
            Over::Sticks => (440.0, 360.0),
            Over::Gimbal => (600.0, 330.0),
            Over::Legend => (760.0, 230.0),
        }
    }
}

fn ink(opacity: f32) -> AdaptiveColor {
    INK.opacity(opacity)
}

/// What the glass is made of
fn pane() -> AdaptiveColor {
    AdaptiveColor::new(
        rgb(0xfbfbfc).to_hsla().opacity(0.82),
        rgb(0x101216).to_hsla().opacity(0.74),
    )
}

fn hsla([r, g, b]: [u8; 3]) -> Hsla {
    rgb(u32::from_be_bytes([0, r, g, b])).to_hsla()
}

fn glass() -> View {
    view()
        .absolute()
        .rounded(px(7.0))
        .bg(pane())
        .backdrop_blur(px(12.0))
        .border_1()
        .border_color(line())
        .text_color(INK)
}

const fn battery(channel: BatteryChannel) -> Channel {
    Channel::Battery(BatteryId::Total, channel)
}

fn has(player: &Player, channel: Channel) -> bool {
    player
        .channels()
        .values(channel)
        .is_some_and(|v| v.has_values())
}

fn at(player: &Player, channel: Channel, t: f64) -> Option<f64> {
    player
        .channels()
        .value_at(channel, t)
        .filter(|v| v.is_finite())
}

/// All that lies over the map, of what the flight has
pub fn over(map: &Rc<Map>) -> View {
    let player = &map.player;
    let stick = Channel::Stick(Stick::Roll);
    let all: Vec<(Over, View)> = [
        has(player, battery(BatteryChannel::ChargeLevel)).then(|| (Over::Battery, charge(player))),
        Some((Over::Status, status(player))),
        Some((Over::Figures, figures(player))),
        has(player, Channel::Attitude(Angle::Roll)).then(|| (Over::Attitude, attitude(player))),
        has(player, stick).then(|| (Over::Sticks, sticks(player))),
        has(player, Channel::Gimbal(Angle::Pitch)).then(|| (Over::Gimbal, gimbal(map))),
        Some((Over::Legend, legend(map))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let (size, chosen) = (map.size, map.chosen);
    let shown = all.into_iter().map(move |(over, content)| {
        let off = move || {
            let ((w, h), (least_w, least_h)) = (size.get(), over.least());
            !chosen.shows(over) || w < least_w || h < least_h
        };
        content.style_when(off, |s| s.hidden())
    });
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::BoxNone)
        .children(shown)
        .child(buttons(map))
}

/// The charge left, against what the flight back needs and the warnings the pilot set
fn charge(player: &Rc<Player>) -> View {
    let of = player.clone();
    let level = battery(BatteryChannel::ChargeLevel);
    let now = move |channel| at(&of, channel, of.playhead.get());
    let read = now.clone();
    let text_of = move || read(level).map_or(String::new(), |v| format!("{v:.0}%"));
    let read = now.clone();
    let left = move || {
        let left = read(battery(BatteryChannel::RemainingFlightTime));
        left.map_or(String::new(), clock)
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
            p = home_mark(p, x(home), y, 7.5);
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
        .child(figure(text_of))
        .child(figure(left).text_color(ink(0.7)))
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

/// The home point, as the map marks it
fn home_mark(p: Painter, x: f32, y: f32, radius: f32) -> Painter {
    p.fill_color(rgb(HOME).to_hsla())
        .begin_path()
        .arc(x, y, radius, 0.0, TAU)
        .fill()
        .fill_color(rgb(0x16181d).to_hsla())
        .font("700 9px Inter, sans-serif")
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text("H", x, y + 0.5)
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

/// The mode, the recording, the satellites and the links
fn status(player: &Rc<Player>) -> View {
    let mut parts: Vec<View> = Vec::new();
    let part = || view().flex_row().items_center().gap(px(7.0)).px(px(12.0));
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
    glass()
        .left(px(10.0))
        .top(px(34.0))
        .h(px(30.0))
        .flex_row()
        .items_center()
        .children(parts)
        .when(empty, |v| v.opacity(0.0))
}

/// The view's buttons: closer, farther, the whole flight, 3D and the north
fn buttons(map: &Rc<Map>) -> View {
    let (flat, heading) = (map.flat, map.heading);
    let act = |act: fn(&mut Scene)| {
        let map = map.clone();
        move || map.change(act)
    };
    let button = |name: &'static str| {
        view()
            .size(px(30.0))
            .items_center()
            .justify_center()
            .hover(|s| s.bg(on()))
            .label(name)
            .tooltip(hint(name))
    };
    let single = || glass().relative().overflow_hidden();
    let sign = |path| icon(path).size(px(15.0)).text_color(INK);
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
        .top(px(34.0))
        .gap(px(6.0))
        .child(
            single()
                .child(
                    button("Closer")
                        .on_click(act(|s| s.zoom(0.6)))
                        .child(sign(icons::PLUS)),
                )
                .child(view().h(px(1.0)).bg(ink(0.12)))
                .child(
                    button("Farther")
                        .on_click(act(|s| s.zoom(1.0 / 0.6)))
                        .child(sign(icons::MINUS)),
                ),
        )
        .child(
            single().child(
                button("Whole flight")
                    .on_click(act(Scene::fit))
                    .child(sign(icons::FIT)),
            ),
        )
        .child(
            single().child(
                button("2D or 3D").on_click(act(Scene::toggle_flat)).child(
                    small(move || SharedString::from(if flat.get() { "3D" } else { "2D" }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(INK),
                ),
            ),
        )
        .child(
            single().rounded(px(15.0)).child(
                button("Face the north")
                    .on_click(act(Scene::face_north))
                    .child(compass),
            ),
        )
}

/// The figures that matter while it flies, the first the flight has
fn figures(player: &Rc<Player>) -> View {
    let of = player.clone();
    // The height above the ground comes later
    let cells = dynamic(move || {
        of.grounded.get();
        untracked(|| cells(&of))
    });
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
                .child(cells),
        )
}

fn cells(player: &Rc<Player>) -> Vec<View> {
    let cells = MapValue::ALL
        .into_iter()
        .filter(|value| has(player, value.channel_of(player.channels())))
        .take(6)
        .enumerate()
        .map(|(index, value)| {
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
    const SIZE: f32 = 100.0;
    /// Of the horizon, of the glass around it, and of the marks on its edge
    const DISC: f32 = 32.0;
    const RIM: f32 = 41.0;
    const MARK: f32 = 7.0;
    let of = player.clone();
    view()
        .absolute()
        .left(px(6.0))
        .bottom(px(14.0))
        .size(px(SIZE))
        .pointer_events(PointerEvents::None)
        .child(painted(move |w, h| {
            let t = of.playhead.get();
            let angle = |angle| {
                let degrees = at(&of, Channel::Attitude(angle), t).unwrap_or(0.0);
                degrees.to_radians() as f32
            };
            let (roll, pitch, yaw) = (angle(Angle::Roll), angle(Angle::Pitch), angle(Angle::Yaw));
            let lower = |angle: f32| angle / (PI / 4.0) * DISC;
            let horizon = lower(pitch).clamp(-0.9 * DISC, 0.9 * DISC);
            let white = rgb(0xffffff).to_hsla();
            let mut p = Painter::new()
                .translate(w / 2.0, h / 2.0)
                .fill_color(color(pane()))
                .begin_path()
                .arc(0.0, 0.0, RIM, 0.0, TAU)
                .fill()
                .save()
                .begin_path()
                .arc(0.0, 0.0, DISC, 0.0, TAU)
                .clip()
                .rotate(Radians(-roll))
                .fill_color(rgb(0x3f74b5).to_hsla())
                .fill_rect(-60.0, -60.0, 120.0, 60.0 + horizon)
                .fill_color(rgb(0x76583a).to_hsla())
                .fill_rect(-60.0, horizon, 120.0, 60.0)
                .stroke_color(white.opacity(0.95))
                .line_width(1.5);
            p = segment(p, [-60.0, horizon], [60.0, horizon])
                .stroke_color(white.opacity(0.55))
                .line_width(1.0);
            // 15 degrees above it and under it
            for y in [horizon - lower(PI / 12.0), horizon + lower(PI / 12.0)] {
                p = segment(p, [-6.0, y], [6.0, y]);
            }
            // The aircraft, which stays level, and what is ahead of it
            p = p
                .restore()
                .fill_color(white)
                .begin_path()
                .move_to(0.0, -DISC + 1.5)
                .line_to(-4.0, -DISC + 8.0)
                .line_to(4.0, -DISC + 8.0)
                .close_path()
                .fill()
                .stroke_color(rgb(0xff6166).to_hsla())
                .line_width(2.5)
                .line_cap(LineCap::Round);
            p = segment(p, [-17.0, 0.0], [-7.0, 0.0]);
            p = segment(p, [7.0, 0.0], [17.0, 0.0])
                .fill_color(rgb(0xff6166).to_hsla())
                .begin_path()
                .arc(0.0, 0.0, 2.0, 0.0, TAU)
                .fill()
                .stroke_color(color(ink(0.5)))
                .line_width(1.0);
            // Around, turning as it does: ahead is up
            for index in 0..24 {
                let (sin, cos) = (index as f32 * TAU / 24.0 - yaw).sin_cos();
                let long = if index % 6 == 0 { 5.0 } else { 2.5 };
                let (from, to) = (RIM - 1.5 - long, RIM - 1.5);
                p = segment(p, [sin * from, -cos * from], [sin * to, -cos * to]);
            }
            let (sin, cos) = (-yaw).sin_cos();
            p = p
                .fill_color(color(INK))
                .begin_path()
                .arc(sin * RIM, -cos * RIM, MARK, 0.0, TAU)
                .fill()
                .fill_color(color(AdaptiveColor::rgb(0xffffff, 0x16181d)))
                .font("700 9px Inter, sans-serif")
                .text_align(CanvasTextAlign::Center)
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_text("N", sin * RIM, -cos * RIM + 0.5);
            match home(&of, t) {
                Some(bearing) => {
                    let (sin, cos) = (bearing - yaw).sin_cos();
                    home_mark(p, sin * RIM, -cos * RIM, MARK)
                }
                None => p,
            }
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

/// The two sticks
fn sticks(player: &Rc<Player>) -> View {
    let of = player.clone();
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(72.0))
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
    let (of, chosen) = (map.player.clone(), map.chosen);
    view()
        .absolute()
        .right(px(48.0))
        .top_0()
        .bottom_0()
        .justify_center()
        .pointer_events(PointerEvents::None)
        .child(view().w(px(70.0)).h(px(150.0)).child(painted(move |w, h| {
            let (top, bottom, x) = (10.0, h - 10.0, w - 12.0);
            // From 30° up to straight down
            let y = |degrees: f32| top + (bottom - top) * ((30.0 - degrees) / 120.0);
            let bare = chosen.ink();
            let mut p = Painter::new()
                .stroke_color(bare.opacity(0.8))
                .line_width(1.5);
            for index in 0..=12 {
                let long = if index % 3 == 0 { 7.0 } else { 4.0 };
                let at = y(30.0 - index as f32 * 10.0);
                p = segment(p, [x - long, at], [x + long, at]);
            }
            let Some(pitch) = at(&of, Channel::Gimbal(Angle::Pitch), of.playhead.get()) else {
                return p;
            };
            let at = y((pitch as f32).clamp(-90.0, 30.0));
            p.fill_color(bare)
                .begin_path()
                .arc(x, at, 6.0, 0.0, TAU)
                .fill()
                .fill_color(color(pane()))
                .begin_path()
                .round_rect(rect(8.0, at - 9.0, 34.0, 18.0), px(5.0))
                .fill()
                .fill_color(color(INK))
                .font("11px 'Geist Mono', monospace")
                .text_align(CanvasTextAlign::Center)
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_text(&format!("{pitch:.0}°"), 25.0, at + 0.5)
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

/// What the colors of the track tell, and its value now
fn legend(map: &Rc<Map>) -> View {
    let (of, player) = (map.clone(), map.player.clone());
    // The scene has the track of the new color before this is asked
    let color_by = map.chosen.color_by;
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
