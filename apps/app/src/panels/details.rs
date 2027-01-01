//! What the log tells about the flight, as figures and rows.

use std::rc::Rc;

use dronerefly_flight_display::Shade;
use dronerefly_flight_display::details::{Part, Section, Topic, Visual, details as details_of};
use dronerefly_flight_display::format::clock;
use dronerefly_library::EquipmentKind;
use nsh_core::prelude::*;

use crate::icons::{self, icon};
use crate::info::{Own, Written};
use crate::look::{self, ACCENT, line, rule, small};
use crate::player::Player;
use crate::settings::{hides_serials, units};

/// Most flight modes in the legend: the longest ones
const MOST_MODES: usize = 5;
const TILES: usize = 3;

/// What the log tells, and what the user writes in the sections it is about
pub fn details(player: &Rc<Player>, part: Part, written: &Written) -> Scroll {
    let all = part == Part::All;
    let (of, grounded) = (player.clone(), player.grounded);
    // With more to show once the ground came. The sections don't need it, and the user may write
    // there.
    let tiles = dynamic(move || {
        grounded.get();
        tiles(&of, part)
    });
    let (of, own) = (player.clone(), written.clone());
    let sections = dynamic(move || {
        let shown = details_of(of.channels(), units(), hides_serials(), part);
        untracked(|| view().children(shown.sections.into_iter().map(|of| section(of, &own))))
    });
    let width = signal(0.0);
    scroll()
        .fading_edge_length(look::fade_across(width))
        .flex_1()
        .child(
            view()
                .test_id("info")
                .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
                .child(tiles)
                .children(all.then(|| written(Own::Tags)))
                .children(all.then(|| written(Own::Note)))
                .child(sections),
        )
}

fn tiles(player: &Rc<Player>, part: Part) -> Option<View> {
    let shown = details_of(player.channels(), units(), hides_serials(), part);
    let rows = shown.tiles.chunks(TILES).enumerate().map(|(index, tiles)| {
        let tiles = tiles.iter().enumerate().map(|(index, (name, value))| {
            view()
                .flex_1()
                .items_center()
                .py(px(9.0))
                .gap(px(2.0))
                .when(index > 0, |v| v.border_l_1().border_color(line()))
                .child(figure(value.clone(), 15.0).selectable(true))
                .child(small(*name))
        });
        view()
            .flex_row()
            .when(index > 0, |v| v.border_t_1().border_color(line()))
            .children(tiles)
    });
    (!shown.tiles.is_empty()).then(|| {
        view()
            .mx(px(14.0))
            .mt(px(4.0))
            .mb(px(12.0))
            .border_1()
            .border_color(line())
            .rounded(px(look::FRAME))
            .children(rows)
    })
}

/// A number that matters
pub fn figure(value: String, size: f32) -> Text {
    text(value)
        .font_family(look::MONO)
        .text_size(px(size))
        .number_of_lines(1u32)
}

/// A section, with only its heading and what is at the end of it
pub fn titled(sign: &'static str, title: impl Into<SharedString>, aside: Option<View>) -> View {
    view().px(px(14.0)).pt(px(10.0)).pb(px(16.0)).child(
        view()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .h(px(26.0))
            .child(icon(sign).size(px(14.0)).text_color(look::ink_2()))
            .child(
                text(title.into())
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children(aside),
    )
}

fn section(section: Section, written: &Written) -> View {
    let sign = match section.topic {
        Topic::Flight => icons::INFO,
        Topic::Position => icons::SENSORS,
        Topic::Aircraft => icons::AIRCRAFT,
        Topic::Battery => icons::BATTERY,
        Topic::Log => icons::LOG,
    };
    let mut rows = section.rows;
    let (mut first, mut last) = (None, None);
    match section.topic {
        Topic::Aircraft => {
            // The one the user gave comes before it
            let logged = rows.iter().position(|(name, ..)| *name == "Name");
            let logged = logged.map(|at| rows.remove(at).1);
            first = Some(Own::Name(EquipmentKind::Aircraft, section.serial, logged));
        }
        Topic::Battery => first = Some(Own::Name(EquipmentKind::Battery, section.serial, None)),
        Topic::Log => last = Some(Own::File),
        Topic::Flight => first = Some(Own::Start),
        Topic::Position => {}
    }
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(index, (name, value, shade))| {
            let ink = shade.map_or(look::INK, look::shade);
            view().when(index > 0, |v| v.child(rule())).child(
                view()
                    .flex_row()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(5.0))
                    .child(text(name).flex_none().text_color(look::ink_2()))
                    .child(
                        text(value)
                            .selectable(true)
                            .flex_shrink_1()
                            .text_right()
                            .text_color(ink),
                    ),
            )
        });
    titled(sign, section.title, None)
        .children(section.visuals.into_iter().map(visual))
        .children(first.map(|own| written(own)))
        .children(rows)
        .children(last.map(|own| written(own)))
}

/// A strip in parts, and its legend
fn visual(visual: Visual) -> View {
    let mode = |shade: Option<Shade>| shade.map_or(line(), |shade| look::state(shade, ""));
    let (parts, legend) = match visual {
        Visual::Charge(charge) => {
            let start = charge.start.clamp(0.0, 100.0);
            let end = charge.end.clamp(0.0, start);
            let (left, used, empty) = (look::shade(charge.shade), ACCENT, line());
            (
                vec![
                    (0.0, end / 100.0, left),
                    (end / 100.0, start / 100.0, used),
                    (start / 100.0, 1.0, empty),
                ],
                vec![
                    (left, format!("{end:.0}% left")),
                    (used, format!("{:.0}% used", start - end)),
                ],
            )
        }
        Visual::Modes(modes) => (
            modes
                .runs
                .iter()
                .map(|(from, to, shade)| (*from, *to, mode(*shade)))
                .collect(),
            modes
                .totals
                .iter()
                .take(MOST_MODES)
                .map(|(label, time, shade)| (mode(*shade), format!("{label} {}", clock(*time))))
                .collect(),
        ),
    };
    let strip = parts
        .into_iter()
        .map(|(from, to, ink)| view().h_full().bg(ink).flex_grow((to - from) as f32));
    let legend = legend.into_iter().map(|(ink, name)| {
        view()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .child(view().size(px(8.0)).bg(ink))
            .child(small(name))
    });
    view()
        .gap(px(6.0))
        .mb(px(6.0))
        .child(view().flex_row().h(px(8.0)).gap(px(1.0)).children(strip))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_x(px(12.0))
                .gap_y(px(2.0))
                .children(legend),
        )
}
