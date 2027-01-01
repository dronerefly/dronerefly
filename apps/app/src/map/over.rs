//! What lies over the map: the battery, the status of the aircraft, its figures, its attitude,
//! and the buttons that move the view. On glass, light or dark as the theme.

use std::rc::Rc;

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_drawing::attitude::{DIAL, TILT};
use dronerefly_flight_drawing::over::{self, Part, has_room, is_told};
use dronerefly_flight_drawing::paint::Tint;
use dronerefly_model::BatteryChannel;
use nsh_core::prelude::*;

use super::shown::{Layer, battery, has};
use super::{Map, Scene};
use crate::icons::{self, icon};
use crate::look::{Clicked, MONO, hint, line, on, small};
use crate::panels::canvas::{adaptive, drawn, tinted};
use crate::phone::{is_lying, is_phone};
use crate::player::Player;
use crate::settings::{settings, units};

/// What the two bars of a phone on its side take over the map
const BARS: f32 = 80.0;
fn full() -> AdaptiveColor {
    adaptive(over::INK)
}

fn ink(opacity: f32) -> AdaptiveColor {
    full().opacity(opacity)
}

/// What the glass is made of
pub fn pane() -> AdaptiveColor {
    adaptive(Tint::Pane)
}

pub fn glass() -> View {
    view()
        .absolute()
        .rounded(px(crate::look::FRAME))
        .bg(pane())
        .backdrop_blur(px(12.0))
        .border_1()
        .border_color(line())
        .text_color(full())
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
            let is_told = computed(move || is_told(of.channels(), layer, of.playhead.get()));
            let off = move || {
                let (w, h) = size.get();
                // As if its bars were always there: nothing comes nor goes with them
                let h = if is_lying() { h - BARS } else { h };
                !has_room(layer, (w, h))
                    || !display.shown(|display| display.shows(layer))
                    || !is_told.get()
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
    let told = computed(move || over::charge_told(of.channels(), of.playhead.get()));
    let text_of = move || told.with(|[charge, _]| charge.clone());
    let left = move || told.with(|[_, left]| left.clone());
    let of = player.clone();
    let bar = drawn(move |w, h| over::charge(of.channels(), of.playhead.get(), w, h));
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
        .text_color(full())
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

fn figure(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .font_family(MONO)
        .text_size(px(12.0))
        .number_of_lines(1u32)
        .text_color(full())
}

/// Bars of a signal, from 0 to 1
fn bars(level: impl Fn() -> f64 + 'static) -> View {
    let bars = drawn(move |_, h| over::bars(level(), h));
    view().w(px(20.0)).h(px(12.0)).child(bars)
}

/// The top of what is under the bar of the battery, at the top of the map without it
fn under_charge(map: &Rc<Map>) -> impl Fn() -> Points + 'static {
    let (size, display) = (map.size, map.display);
    let has_charge = Layer::Battery.is_in(map.player.channels());
    move || {
        let is_shown = has_charge
            && has_room(Layer::Battery, size.get())
            && display.shown(|display| display.shows(Layer::Battery));
        px(if is_shown { 34.0 } else { 10.0 })
    }
}

/// The mode, the recording, the satellites and the links
fn status(map: &Rc<Map>) -> View {
    let player = &map.player;
    let parts = Part::of(player.channels(), player.curves());
    let parts: Vec<View> = parts.into_iter().map(|part| told(player, part)).collect();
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

fn told(player: &Rc<Player>, part: Part) -> View {
    let of = player.clone();
    let now = computed(move || part.told(of.channels(), of.curves(), of.playhead.get()));
    let text_of = move || {
        now.with(|now| now.as_ref()?.text.clone())
            .unwrap_or_default()
    };
    let dot = move || {
        let dot = now.with(|now| now.as_ref()?.dot);
        tinted(dot.unwrap_or(over::INK.opacity(0.0)))
    };
    let level = move || now.with(|now| now.as_ref()?.level).unwrap_or_default();
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .h(px(28.0))
        .gap(px(7.0))
        .px(px(12.0))
        .style_when(move || now.with(Option::is_none), |s| s.hidden())
        .when(matches!(part, Part::Mode | Part::Recording), |v| {
            v.child(view().size(px(8.0)).rounded(px(4.0)).bg(dot))
        })
        .children(part.name().map(|name| small(name).text_color(ink(0.68))))
        .children(match part {
            Part::Mode => Some(
                small(text_of)
                    .text_color(full())
                    .font_weight(FontWeight::MEDIUM),
            ),
            Part::Recording => Some(figure(text_of).text_color(adaptive(over::RED))),
            Part::Satellites => Some(figure(text_of)),
            Part::Link(_) => None,
        })
        .when(matches!(part, Part::Satellites | Part::Link(_)), |v| {
            v.child(bars(level))
        })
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
    icon(path).size(px(15.0)).text_color(full())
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
    let compass = drawn(move |w, h| over::compass(heading.get(), w, h));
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
                        .text_color(full()),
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
        display.shown(|display| over::figures(of.channels(), display, size.get()))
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
        let now = computed(move || over::figure(of.channels(), units(), value, of.playhead.get()));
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
                    .child(figure(move || now.with(|(value, _)| value.clone())).text_size(px(14.0)))
                    .child(
                        text(move || SharedString::from(now.with(|(_, unit)| *unit)))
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
        .child(drawn(move |w, h| {
            over::attitude(of.channels(), of.playhead.get(), w, h)
        }))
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
        .child(view().w(px(120.0)).h(px(54.0)).child(drawn(move |w, h| {
            let mode = settings().sticks.get();
            over::sticks(of.channels(), mode, of.playhead.get(), w, h)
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
        .child(
            view()
                .w(px(TILT + 10.0))
                .h(px(150.0))
                .child(drawn(move |w, h| {
                    let t = of.playhead.get();
                    over::gimbal(of.channels(), t, inked.ink(), w, h)
                })),
        )
}

pub fn rainbow() -> View {
    drawn(over::rainbow)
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
        if track.color_by != asked {
            return None;
        }
        let ends = over::legend_ends(track, units())?;
        Some((track.drawn_by.label(), ends))
    });
    let of = map.clone();
    let level = computed(move || {
        let t = player.playhead.get();
        told.with(Option::is_some).then_some(())?;
        let scene = of.scene.borrow();
        scene.track.level(scene.track.at(t)?)
    });
    let end = move |last: usize| {
        move || {
            let end = told.with(|told| told.as_ref().map(|(_, ends)| ends[last].clone()));
            end.unwrap_or_default()
        }
    };
    let bar = drawn(move |w, h| over::legend(level.get(), w, h));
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
            text(move || {
                told.with(|told| told.as_ref().map_or("", |(name, _)| *name))
                    .to_owned()
            })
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
                .child(figure(end(0)).text_size(px(10.0)))
                .child(view().flex_1().h(px(15.0)).child(bar))
                .child(figure(end(1)).text_size(px(10.0))),
        )
}
