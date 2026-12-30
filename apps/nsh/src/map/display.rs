//! The panel of the map's display, whose eyes it is seen from included, which stays open while it
//! is set.

use std::rc::Rc;

use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::track::ColorBy;
use dronerefly_flight_map::sun;
use dronerefly_map::geo::{TileId, mercator};
use dronerefly_map::{Light, TileServer, TimeOfDay};
use dronerefly_model::Flight;
use nsh_base::{CheckboxElement, RadioGroupElement, radio_group};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use super::over::rainbow;
use super::scene::Camera;
use super::shown::{Display, Layer, Lighting, PathShown, has_figure, toggle};
use super::{Displayed, Map};
use crate::controls::{option, ticked};
use crate::current::Current;
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, CONTROL, Clicked, INK, PANEL, RAISED, SUNKEN, small};
use crate::menu::{check, floating};
use crate::reorder::{Reorder, take};

const WIDTH: f32 = 328.0;
/// Of a menu beside it
const MORE: f32 = 290.0;
/// Of the names at the left of what is chosen
const NAMES: f32 = 82.0;
/// Of the tile of the land shown for the backgrounds: some 600 m across
const ZOOM: u8 = 16;
/// The land under the skies
const LAND: u32 = 0x6d6a50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum More {
    Colors,
    Light,
    Figures,
}

/// The menu open beside its row, and what it is placed by
#[derive(Clone, Copy)]
struct Beside {
    open: Signal<Option<More>>,
    rows: [ElementRef; 3],
}

impl Beside {
    fn row(&self, of: More) -> &ElementRef {
        &self.rows[of as usize]
    }
}

/// The button of the display's panel, in the map's title
pub fn button(map: &Rc<Map>) -> View {
    let open = signal(false);
    let button = element_ref();
    let map = map.clone();
    view()
        .child(
            view()
                .element_ref(&button)
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(look::RADIUS))
                .mr(px(10.0))
                .bg(CONTROL)
                .hover(|s| s.bg(RAISED))
                .style_when(move || open.get(), |s| s.bg(RAISED))
                .label("Display")
                .on_click(move || open.update(|open| *open = !*open))
                .child(icon(icons::LAYERS).size(px(14.0)).text_color(INK))
                .child(
                    small("Display")
                        .text_color(INK)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(icon(icons::DOWN).size(px(12.0)).text_color(look::ink_2())),
        )
        .child(when(open, move || {
            on_key("escape", move |_| open.set(false));
            overlay()
                .anchor(&button)
                .placement(Placement::Bottom)
                .align(Align::End)
                .offset(px(6.0))
                .on_press_outside(move |_: &Point<Points>| open.set(false))
                .child(panel(&map))
        }))
}

/// One of a few, side by side
fn segments<T: Copy + PartialEq + 'static>(
    says: &'static str,
    all: &[T],
    name: fn(T) -> &'static str,
    chosen: impl Fn() -> T + Copy + 'static,
    choose: impl Fn(T) + Copy + 'static,
) -> RadioGroupElement {
    let tabs = Current::new();
    let parts = all.iter().map(|&of| {
        let on = move || chosen() == of;
        let part = option(name(of), on, move || choose(of))
            .flex_1()
            .px(px(6.0));
        let part = view().flex_grow(1.0).h_full().child(part);
        tabs.tab(part, on)
    });
    let parts: Vec<View> = parts.collect();
    let current = tabs.mark().top(px(2.0)).bottom(px(2.0));
    radio_group()
        .axis(Axis::Horizontal)
        .accessibility_label(says)
        .flex_row()
        .flex_none()
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .child(current.rounded(px(look::RADIUS)).bg(RAISED))
        .children(parts)
}

fn panel(map: &Rc<Map>) -> View {
    let beside = Beside {
        open: signal(None),
        rows: std::array::from_fn(|_| element_ref()),
    };
    let edges = element_ref();
    let of = map.clone();
    let more = dynamic(move || {
        beside.open.get().map(|which| {
            on_key("escape", move |_| beside.open.set(None));
            let content = match which {
                More::Colors => colors(&of),
                More::Light => lights(&of),
                More::Figures => figures(&of),
            };
            overlay()
                .anchor_beside(beside.row(which), &edges)
                .placement(Placement::Right)
                // The figures are many, and their row the last one: they go up from it
                .align(match which {
                    More::Figures => Align::End,
                    _ => Align::Start,
                })
                .offset(px(4.0))
                .on_press_outside(move |_: &Point<Points>| beside.open.set(None))
                .child(scrolled(content).test_id("more").w(px(MORE)))
        })
    });
    scrolled(main(map, beside))
        .element_ref(&edges)
        .test_id("display")
        .w(px(WIDTH))
        .child(more)
}

/// As high as the window has room for under the map's title
fn scrolled(content: View) -> View {
    floating(view())
        .max_h(move || px((window().height.0 - 180.0).max(200.0)))
        .child(
            scroll()
                .flex_shrink_1()
                .child(view().px(px(12.0)).py(px(10.0)).child(content)),
        )
}

/// What there is to show, under a name fainter than what is in it
fn part(name: &'static str) -> View {
    let name = small(name)
        .text_color(look::ink_3())
        .font_weight(FontWeight::MEDIUM);
    view().gap(px(2.0)).child(name.mb(px(2.0)))
}

/// What is chosen in place, its name at the left
fn setting(name: &'static str, control: impl IntoElement + Styled) -> View {
    view()
        .flex_row()
        .items_center()
        .child(text(name).w(px(NAMES)).flex_none())
        .child(control.flex_1())
}

fn main(map: &Rc<Map>, beside: Beside) -> View {
    let (player, at, camera) = (&map.player, map.display, map.camera);
    let cameras = segments(
        "Camera",
        &Camera::ALL,
        Camera::name,
        move || camera.get(),
        move |of| camera.set(of),
    );
    let path = segments(
        "Path",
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
    let flight = player.flight.clone();
    let now = move || at.shown(|display| display.lighting);
    let light = view().absolute().inset_0().child(dynamic(move || {
        let drawn = sky(now(), &flight);
        view().absolute().inset_0().child(drawn)
    }));
    let light = view()
        .h(px(16.0))
        .rounded(px(4.0))
        .overflow_hidden()
        .child(light);
    let line = || view().h(px(1.0)).bg(look::line());
    view()
        .gap(px(12.0))
        .child(setting("Camera", cameras.h(px(28.0)).p(px(2.0))))
        .child(line())
        .child(
            view()
                .gap(px(6.0))
                .child(setting("Path", path.h(px(28.0)).p(px(2.0))))
                .child(leads(
                    "Color",
                    Some(view().h(px(5.0)).child(rainbow())),
                    by,
                    beside,
                    More::Colors,
                ))
                .child(setting(
                    "Background",
                    view().flex_row().gap(px(8.0)).children(lands),
                ))
                .child(leads(
                    "Light",
                    Some(light),
                    move || now().name().to_owned(),
                    beside,
                    More::Light,
                )),
        )
        .child(line())
        .child(part("On the map").children(switches(&Layer::SCENE, map)))
        .child(
            part("Overlays")
                .children(switches(&Layer::OVER, map))
                .child(leads("Figures", None, count, beside, More::Figures)),
        )
}

/// A row that opens a menu beside it, with what is chosen there
fn leads(
    name: &'static str,
    drawn: Option<View>,
    now: impl Fn() -> String + 'static,
    beside: Beside,
    to: More,
) -> View {
    let open = beside.open;
    let is_open = move || open.get() == Some(to);
    row(name)
        .element_ref(beside.row(to))
        .style_when(is_open, |s| s.bg(look::hover()))
        .on_click(move || {
            let shut = open.get_untracked() == Some(to);
            open.set((!shut).then_some(to));
        })
        .child(text(name).flex_1())
        .children(drawn.map(|drawn| drawn.w(px(44.0))))
        .child(small(now))
        .child(icon(icons::RIGHT).size(px(12.0)).text_color(look::ink_2()))
}

/// What the rows of the panel share
fn lined<T: Styled>(row: T) -> T {
    row.items_center()
        .gap(px(8.0))
        .h(px(28.0))
        .mx(px(-6.0))
        .px(px(6.0))
        .rounded(px(look::RADIUS))
}

fn row(name: &'static str) -> View {
    lined(view().flex_row())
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
        .h(px(44.0))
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
                .left(px(5.0))
                .bottom(px(5.0))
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

/// The sky of a light, over all of its parent
fn sky(lighting: Lighting, flight: &Flight) -> View {
    let of = |time| {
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
    match lighting {
        // As it was at the start
        Lighting::Auto => of(sun(flight, 0.0).map_or(TimeOfDay::Day, |sun| {
            Light::under(sun).time_of_day(sun.morning)
        })),
        Lighting::Theme => view()
            .absolute()
            .inset_0()
            .flex_row()
            .child(half(0x5f9bdc))
            .child(half(0x0b1020)),
        Lighting::Dawn => of(TimeOfDay::Dawn),
        Lighting::Day => of(TimeOfDay::Day),
        Lighting::Dusk => of(TimeOfDay::Dusk),
        Lighting::Night => of(TimeOfDay::Night),
    }
}

fn lights(map: &Rc<Map>) -> View {
    let at = map.display;
    let rows = Lighting::ALL.map(|lighting| {
        let on = move || at.shown(|display| display.lighting) == lighting;
        let says = match lighting {
            Lighting::Auto => "as at the time of the flight",
            Lighting::Theme => "day or night, as the app",
            _ => "",
        };
        let drawn = view()
            .w(px(36.0))
            .h(px(20.0))
            .flex_none()
            .rounded(px(4.0))
            .overflow_hidden()
            .child(sky(lighting, &map.player.flight));
        row(lighting.name())
            .on_click(move || at.show(|display| display.lighting = lighting))
            .child(drawn)
            .child(text(lighting.name()).flex_1())
            .child(small(says).text_color(look::ink_3()))
            .child(dynamic(move || check(on())))
    });
    view().children(rows)
}

/// What the flight has that can be shown or not, by rows of two
fn switches(layers: &[Layer], map: &Map) -> Vec<View> {
    let there: Vec<_> = layers
        .iter()
        .copied()
        .filter(|layer| layer.is_in(&map.player))
        .collect();
    let rows = there.chunks(2).map(|layers| {
        let row = view().flex_row().gap(px(20.0));
        let row = row.children(layers.iter().map(|&layer| switch(layer, map)));
        // One alone keeps to its column
        row.when(layers.len() == 1, |row| row.child(view().flex_1()))
    });
    rows.collect()
}

fn switch(layer: Layer, map: &Map) -> CheckboxElement {
    let at = map.display;
    let on = move || at.shown(|display| display.shows(layer));
    let drawn = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            icon(layer.icon())
                .size(px(15.0))
                .text_color(look::ink_3())
                .style_when(on, |s| s.text_color(look::ink_2())),
        )
        .child(
            text(layer.name())
                .flex_1()
                .number_of_lines(1u32)
                .text_color(look::ink_3())
                .style_when(on, |s| s.text_color(INK)),
        );
    let turn = move || at.show(|display| toggle(&mut display.hidden, layer));
    let mark = dynamic(move || check(on()));
    lined(ticked(layer.name(), on, turn, drawn, mark))
        .hover(|s| s.bg(look::hover()))
        .flex_1()
}

/// Beside what the flight doesn't have
fn missing() -> Text {
    small("not in this flight").text_color(look::ink_3())
}

fn colors(map: &Rc<Map>) -> View {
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
    view().children(rows)
}

/// The figures over the map: those shown first, in the order they are dragged to
fn figures(map: &Rc<Map>) -> View {
    let at = map.display;
    let order = Reorder::down(
        move || untracked(|| at.shown(|display| display.figures.clone())),
        move |which, before| {
            at.show(|display| take(&mut display.figures, |f| *f, &which, before.as_ref()));
        },
    );
    let mark = order.mark();
    let player = map.player.clone();
    let drawn = Rc::new(move |figure: MapValue| {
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
        let drawn = view()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(grip)
            .child(
                text(figure.title())
                    .flex_1()
                    .text_color(look::ink_2())
                    .style_when(on, |s| s.text_color(INK)),
            )
            .child(when(move || !has.get(), missing));
        let turn = move || at.show(|display| toggle(&mut display.figures, figure));
        let mark = dynamic(move || check(on()));
        let drawn = lined(ticked(figure.title(), on, turn, drawn, mark));
        view().child(drawn.hover(|s| s.bg(look::hover())))
    });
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
            let draw = drawn.clone();
            order.tab(figure, drawn(figure), move || draw(figure))
        },
    );
    let reset = view()
        .h(px(28.0))
        .mt(px(4.0))
        .mx(px(-6.0))
        .justify_center()
        .px(px(6.0))
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label("Reset")
        .on_click(move || at.show(|display| display.figures = Display::default().figures))
        .child(small("Reset"));
    view().child(view().child(rows).child(mark)).child(reset)
}
