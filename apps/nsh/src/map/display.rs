//! What shows the map otherwise: whose eyes it is seen from, and the panel of its display.

use std::rc::Rc;

use dronerefly_flight_display::track::ColorBy;
use nsh_core::prelude::*;

use super::over::Over;
use super::scene::{Camera, PathShown};
use super::{Chosen, Map};
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, CONTROL, Clicked, FONT, INK, PANEL, SUNKEN, line, small};

/// The cameras, and the button of the display's panel, in the map's title
pub fn modes(map: &Rc<Map>) -> View {
    let chosen = map.chosen;
    let offered = map.scene.borrow().track.offered.clone();
    let open = signal(false);
    let button = element_ref();
    let cameras = segments(&Camera::ALL, chosen.camera, Camera::name);
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(cameras)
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
            overlay()
                .anchor(&button)
                .placement(Placement::Bottom)
                .align(Align::Start)
                .offset(px(6.0))
                .on_press_outside(move |_: &Point<Points>| open.set(false))
                .child(panel(chosen, &offered))
        }))
}

/// One of a few, side by side
fn segments<T: Copy + PartialEq + 'static>(
    all: &[T],
    chosen: Signal<T>,
    name: fn(T) -> &'static str,
) -> View {
    let parts = all.iter().map(|&of| {
        let on = move || chosen.get() == of;
        view()
            .h_full()
            .justify_center()
            .px(px(10.0))
            .rounded(px(look::RADIUS))
            .label(name(of))
            .style_when(on, |s| s.bg(CONTROL))
            .on_click(move || chosen.set(of))
            .child(small(name(of)).style_when(on, |s| s.text_color(INK)))
    });
    view()
        .flex_row()
        .flex_none()
        .h(px(22.0))
        .rounded(px(look::RADIUS))
        .bg(SUNKEN)
        .children(parts)
}

fn heading(name: &'static str) -> Text {
    text(name).font_weight(FontWeight::SEMIBOLD)
}

/// A row of choices under its name
fn group(name: &'static str, choices: impl IntoElement) -> View {
    view().gap(px(7.0)).child(heading(name)).child(choices)
}

fn chip(name: &'static str, on: impl Fn() -> bool + Copy + 'static) -> View {
    view()
        .h(px(26.0))
        .justify_center()
        .px(px(10.0))
        .rounded(px(look::RADIUS))
        .bg(CONTROL)
        .hover(|s| s.bg(look::on()))
        .style_when(on, |s| s.bg(look::picked()))
        .label(name)
        .child(small(name).style_when(on, |s| s.text_color(ACCENT)))
}

fn wrapped(chips: impl IntoIterator<Item = View>) -> View {
    view().flex_row().flex_wrap().gap(px(6.0)).children(chips)
}

fn panel(chosen: Chosen, offered: &[ColorBy]) -> View {
    let Chosen {
        color_by, drawn, ..
    } = chosen;
    let colors = offered.iter().map(|&by| {
        chip(by.label(), move || color_by.get() == by).on_click(move || color_by.set(by))
    });
    let lands = [("Satellite", false), ("Map", true)]
        .map(|(name, map)| chip(name, move || drawn.get() == map).on_click(move || drawn.set(map)));
    let over = Over::ALL.map(|over| {
        chip(over.name(), move || chosen.shows(over)).on_click(move || chosen.toggle(over))
    });
    view()
        .w(px(312.0))
        .p(px(14.0))
        .gap(px(16.0))
        .rounded(px(8.0))
        .bg(PANEL)
        .border_1()
        .border_color(line())
        .shadow_lg()
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
        .child(group(
            "Path",
            view()
                .flex_row()
                .child(segments(&PathShown::ALL, chosen.path, PathShown::name)),
        ))
        .child(group("Path color", wrapped(colors)))
        .child(group("Background", wrapped(lands)))
        .child(group("Over the map", wrapped(over)))
}
