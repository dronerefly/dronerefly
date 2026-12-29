//! What shows the map otherwise: whose eyes it is seen from, and the panel of its display, which
//! stays open while it is set.

use std::rc::Rc;

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ColorBy;
use dronerefly_flight_map::sun;
use dronerefly_map::geo::{TileId, mercator};
use dronerefly_map::{Light, TileServer, TimeOfDay};
use dronerefly_model::Flight;
use nsh_core::prelude::*;

use super::over::rainbow;
use super::scene::Camera;
use super::shown::{Display, Layer, Lighting, PathShown, has_figure, toggle};
use super::{Displayed, Map};
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, CONTROL, Clicked, INK, PANEL, SUNKEN, hint, icon_button, small};
use crate::menu::{check, floating};
use crate::reorder::{Reorder, take};

const WIDTH: f32 = 312.0;
/// Of the tile of the land shown for the backgrounds: some 600 m across
const ZOOM: u8 = 16;
/// The land under the skies
const LAND: u32 = 0x6d6a50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Colors,
    Figures,
}

/// The cameras, and the button of the display's panel, in the map's title
pub fn modes(map: &Rc<Map>) -> View {
    let camera = map.camera;
    let open = signal(false);
    let button = element_ref();
    let map = map.clone();
    let cameras = segments(
        &Camera::ALL,
        Camera::name,
        move || camera.get(),
        move |of| camera.set(of),
    );
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(cameras.h(px(22.0)))
        .child(
            view()
                .element_ref(&button)
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(look::RADIUS))
                .hover(|s| s.bg(look::hover()))
                .label("Display")
                .on_click(move || open.update(|open| *open = !*open))
                .child(small("Display"))
                .child(icon(icons::DOWN).size(px(12.0)).text_color(look::ink_3())),
        )
        .child(when(open, move || {
            on_key("escape", move |_| open.set(false));
            overlay()
                .anchor(&button)
                .placement(Placement::Bottom)
                .align(Align::Start)
                .offset(px(6.0))
                .on_press_outside(move |_: &Point<Points>| open.set(false))
                .child(panel(&map))
        }))
}

/// One of a few, side by side
fn segments<T: Copy + PartialEq + 'static>(
    all: &[T],
    name: fn(T) -> &'static str,
    chosen: impl Fn() -> T + Copy + 'static,
    choose: impl Fn(T) + Copy + 'static,
) -> View {
    let parts = all.iter().map(|&of| {
        let on = move || chosen() == of;
        view()
            .flex_grow(1.0)
            .h_full()
            .items_center()
            .justify_center()
            .px(px(10.0))
            .rounded(px(look::RADIUS))
            .label(name(of))
            .style_when(on, |s| s.bg(CONTROL))
            .on_click(move || choose(of))
            .child(small(name(of)).style_when(on, |s| s.text_color(INK)))
    });
    view()
        .flex_row()
        .flex_none()
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .children(parts)
}

fn panel(map: &Rc<Map>) -> View {
    let page = signal(Page::Main);
    let of = map.clone();
    let content = dynamic(move || match page.get() {
        Page::Main => main(&of, page),
        Page::Colors => colors(&of, page),
        Page::Figures => figures(&of, page),
    });
    floating(view())
        .test_id("display")
        .w(px(WIDTH))
        // As much as the window has under the map's title
        .max_h(move || px((window().height.0 - 180.0).max(200.0)))
        .child(
            scroll()
                .flex_shrink_1()
                .child(view().px(px(12.0)).py(px(10.0)).child(content)),
        )
}

fn heading(name: &'static str) -> Text {
    text(name)
        .text_size(px(12.0))
        .line_height(px(16.0))
        .font_weight(FontWeight::SEMIBOLD)
}

/// A part of the panel under its name
fn part(name: &'static str) -> View {
    view().gap(px(6.0)).child(heading(name))
}

fn main(map: &Rc<Map>, page: Signal<Page>) -> View {
    let (player, at) = (&map.player, map.display);
    let path = segments(
        &PathShown::ALL,
        PathShown::name,
        move || at.shown(|display| display.path),
        move |path| at.show(|display| display.path = path),
    );
    let of = map.clone();
    let by = move || {
        let asked = at.shown(|display| display.color_by);
        of.player.grounded.get();
        let scene = of.scene.borrow();
        // What the flight has in place of what is asked
        let track = &scene.track;
        match track.offered.contains(&asked) {
            true => asked,
            false => track.drawn_by,
        }
        .label()
        .to_owned()
    };
    let of = player.clone();
    let count = move || {
        of.grounded.get();
        match at.shown(|display| {
            let figures = display.figures.iter();
            figures.filter(|figure| has_figure(&of, **figure)).count()
        }) {
            0 => "None".to_owned(),
            count => format!("{count} shown"),
        }
    };
    let lands = [("Satellite", false), ("Map", true)]
        .map(|(name, drawn)| land(at, name, drawn, tile(&player.flight)));
    let lights = Lighting::ALL.map(|lighting| light(at, lighting, &player.flight));
    view()
        .gap(px(12.0))
        .child(part("Path").child(path.h(px(28.0)).p(px(2.0))).child(leads(
            "Color",
            Some(rainbow()),
            by,
            page,
            Page::Colors,
        )))
        .child(
            part("Background")
                .child(view().flex_row().gap(px(8.0)).children(lands))
                .child(view().flex_row().gap(px(6.0)).mt(px(2.0)).children(lights)),
        )
        .child(part("In the scene").children(tiles(&Layer::SCENE, map)))
        .child(
            part("Over the map")
                .children(tiles(&Layer::OVER, map))
                .child(leads("Figures", None, count, page, Page::Figures)),
        )
}

/// A row to another page, with what is chosen there
fn leads(
    name: &'static str,
    drawn: Option<View>,
    now: impl Fn() -> String + 'static,
    page: Signal<Page>,
    to: Page,
) -> View {
    row(name)
        .on_click(move || page.set(to))
        .child(text(name).flex_1())
        .children(drawn.map(|drawn| view().w(px(44.0)).h(px(5.0)).child(drawn)))
        .child(small(now))
        .child(icon(icons::RIGHT).size(px(12.0)).text_color(look::ink_2()))
}

fn row(name: &'static str) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h(px(28.0))
        .mx(px(-6.0))
        .px(px(6.0))
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label(name)
}

/// The picture of the land around the takeoff
fn tile(flight: &Flight) -> Option<String> {
    let summary = &flight.summary;
    let [lat, lon] = summary.takeoff_position.or(summary.home_position)?;
    let (x, y) = mercator(lat, lon);
    let count = f64::from(1_u32 << ZOOM);
    let at = |v: f64| (v * count).clamp(0.0, count - 1.0) as u32;
    let TileId { z, x, y } = TileId {
        z: ZOOM,
        x: at(x),
        y: at(y),
    };
    Some(TileServer::esri_world_imagery().tile_url(z, x, y))
}

/// A background, as it looks there
fn land(at: Displayed, name: &'static str, drawn: bool, tile: Option<String>) -> View {
    let on = move || at.shown(|display| display.drawn) == drawn;
    let picture = tile.map(|url| {
        let picture = image(url)
            .absolute()
            .inset_0()
            .object_fit(ResizeMode::Cover);
        match drawn {
            true => picture.grayscale(1.0),
            false => picture,
        }
    });
    view()
        .flex_1()
        .h(px(56.0))
        .rounded(px(6.0))
        .overflow_hidden()
        .bg(rgb(if drawn { 0xc9ccd1 } else { 0x4d5a3f }))
        .label(name)
        .on_click(move || at.show(|display| display.drawn = drawn))
        .children(picture)
        // Pale, as a map
        .when(drawn, |v| {
            let veil = view().absolute().inset_0();
            v.child(veil.bg(rgb(0xffffff).to_hsla().opacity(0.42)))
        })
        .child(
            view()
                .absolute()
                .left(px(6.0))
                .bottom(px(6.0))
                .px(px(6.0))
                .rounded(px(4.0))
                .bg(rgb(0x101216).to_hsla().opacity(0.74))
                .child(
                    text(name)
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(0xffffff)),
                ),
        )
        .child(when(on, || {
            view()
                .absolute()
                .inset_0()
                .rounded(px(6.0))
                .border_2()
                .border_color(ACCENT)
                .pointer_events(PointerEvents::None)
                .child(
                    view()
                        .flex_1()
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(PANEL),
                )
        }))
}

/// A light, as its sky
fn light(at: Displayed, lighting: Lighting, flight: &Flight) -> View {
    let on = move || at.shown(|display| display.lighting) == lighting;
    let sky = |time| {
        let (high, low) = match time {
            TimeOfDay::Dawn => (0x8fb0d8, 0xffd9bd),
            TimeOfDay::Day => (0x5f9bdc, 0xd5e6f5),
            TimeOfDay::Dusk => (0x41517f, 0xf3a981),
            TimeOfDay::Night => (0x0b1020, 0x27345c),
        };
        view().absolute().inset_0().bg(rgb(LAND)).child(
            view()
                .h(relative(0.72))
                .bg_linear_to_b()
                .gradient_from(rgb(high))
                .gradient_to(rgb(low)),
        )
    };
    let half = |ink| view().flex_1().bg(rgb(ink));
    let (drawn, says) = match lighting {
        Lighting::Auto => {
            // As it was at the start
            let time = sun(flight, 0.0).map_or(TimeOfDay::Day, |sun| {
                Light::under(sun).time_of_day(sun.morning)
            });
            let clock = icon(icons::CLOCK).size(px(14.0)).text_color(rgb(0xffffff));
            let clock = view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(clock);
            (
                view().absolute().inset_0().child(sky(time)).child(clock),
                Some("The light at the time of the flight"),
            )
        }
        Lighting::Theme => (
            view()
                .absolute()
                .inset_0()
                .flex_row()
                .child(half(0x5f9bdc))
                .child(half(0x0b1020)),
            Some("Day or night, as the app"),
        ),
        Lighting::Dawn => (sky(TimeOfDay::Dawn), None),
        Lighting::Day => (sky(TimeOfDay::Day), None),
        Lighting::Dusk => (sky(TimeOfDay::Dusk), None),
        Lighting::Night => (sky(TimeOfDay::Night), None),
    };
    view()
        .flex_1()
        .gap(px(4.0))
        .label(lighting.name())
        .when_some(says, |v, says| v.tooltip(hint(says)))
        .on_click(move || at.show(|display| display.lighting = lighting))
        .child(
            view()
                .h(px(26.0))
                .rounded(px(5.0))
                .style_when(on, |s| {
                    s.ring(px(2.0))
                        .ring_color(ACCENT)
                        .ring_offset(px(1.5))
                        .ring_offset_color(PANEL)
                })
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .rounded(px(5.0))
                        .overflow_hidden()
                        .child(drawn),
                ),
        )
        .child(
            text(lighting.name())
                .text_center()
                .text_size(px(11.0))
                .line_height(px(14.0))
                .number_of_lines(1u32)
                .text_color(look::ink_2())
                .style_when(on, |s| s.text_color(INK).font_weight(FontWeight::MEDIUM)),
        )
}

/// What can be shown or not, by rows of three
fn tiles(layers: &[Layer], map: &Map) -> Vec<View> {
    let rows = layers.chunks(3).map(|layers| {
        let tiles = layers.iter().map(|&layer| switch(layer, map));
        view().flex_row().gap(px(6.0)).children(tiles)
    });
    rows.collect()
}

fn switch(layer: Layer, map: &Map) -> View {
    let (has, at) = (layer.is_in(&map.player), map.display);
    let on = move || has && at.shown(|display| display.shows(layer));
    let tile = view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(30.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(look::line())
        .style_when(on, |s| {
            s.bg(ACCENT.opacity(0.16)).border_color(ACCENT.opacity(0.0))
        })
        .label(layer.name())
        .child(
            icon(layer.icon())
                .size(px(14.0))
                .text_color(look::ink_2())
                .style_when(on, |s| s.text_color(ACCENT)),
        )
        .child(small(layer.name()).style_when(on, |s| s.text_color(INK)));
    match has {
        true => tile.on_click(move || at.show(|display| toggle(&mut display.hidden, layer))),
        false => tile.opacity(0.4).tooltip(hint("Not in this flight")),
    }
}

/// The title of a page, with the way back
fn back(name: &'static str, page: Signal<Page>) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .mx(px(-6.0))
        .mb(px(4.0))
        .child(icon_button(icons::LEFT, "Back", move || {
            page.set(Page::Main)
        }))
        .child(heading(name).flex_1())
}

/// Beside what the flight doesn't have
fn missing() -> Text {
    small("not in this flight").text_color(look::ink_3())
}

fn colors(map: &Rc<Map>, page: Signal<Page>) -> View {
    let (of, at) = (map.clone(), map.display);
    let offered = computed(move || {
        of.player.grounded.get();
        of.scene.borrow().track.offered.clone()
    });
    let rows = ColorBy::ALL.map(|by| {
        let has = move || offered.with(|offered| offered.contains(&by));
        let on = move || has() && at.shown(|display| display.color_by) == by;
        row(by.label())
            .on_click(move || {
                if untracked(has) {
                    at.show(|display| display.color_by = by);
                }
            })
            .style_when(move || !has(), |s| s.opacity(0.5))
            .child(text(by.label()).flex_1())
            .child(when(move || !has(), missing))
            .child(dynamic(move || check(on())))
    });
    view().child(back("Color of the path", page)).children(rows)
}

/// The figures over the map: those shown first, in the order they are dragged to
fn figures(map: &Rc<Map>, page: Signal<Page>) -> View {
    let at = map.display;
    let order = Reorder::down(
        move || untracked(|| at.shown(|display| display.figures.clone())),
        move |which, before| {
            at.show(|display| take(&mut display.figures, |f| *f, &which, before.as_ref()));
        },
    );
    let mark = order.mark();
    let player = map.player.clone();
    let rows = each(
        move || {
            at.shown(|display| {
                let others = MapValue::ALL.into_iter();
                let others = others.filter(|figure| !display.figures.contains(figure));
                let all: Vec<_> = display.figures.iter().copied().chain(others).collect();
                all
            })
        },
        |figure| *figure,
        move |figure, _| {
            let figure = figure.get_untracked();
            let on = move || at.shown(|display| display.figures.contains(&figure));
            let of = player.clone();
            let has = computed(move || {
                of.grounded.get();
                has_figure(&of, figure)
            });
            let grip = icon(icons::GRIP)
                .size(px(14.0))
                .text_color(look::ink_3())
                .style_when(move || !on(), |s| s.opacity(0.0));
            let row = row(figure.title())
                .on_click(move || at.show(|display| toggle(&mut display.figures, figure)))
                .child(grip)
                .child(
                    text(figure.title())
                        .flex_1()
                        .text_color(look::ink_2())
                        .style_when(on, |s| s.text_color(INK)),
                )
                .child(when(move || !has.get(), missing))
                .child(dynamic(move || check(on())));
            order.tab(figure, row)
        },
    );
    let reset = view()
        .h(px(26.0))
        .justify_center()
        .px(px(6.0))
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label("Reset")
        .on_click(move || at.show(|display| display.figures = Display::default().figures))
        .child(small("Reset"));
    view()
        .child(back("Figures", page).child(reset))
        .child(view().child(rows).child(mark))
}
