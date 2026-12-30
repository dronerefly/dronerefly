//! All the flights at once: what they add up to, the longest and the farthest, what each
//! aircraft and battery did, or where they are on a map.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{FlightRow, Stats};
use dronerefly_model::Quantity;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::segments;
use crate::flights::{distance, measure};
use crate::icons;
use crate::list::{count, mark, time_flown};
use crate::look::{self, Clicked, line, small};
use crate::map::{Atlas, atlas};
use crate::panels::details::figure;
use crate::settings::{settings, units};
use crate::totals::{months, tables};

/// What is shown of the flights, in the order of the switch
const VIEWS: [bool; 2] = [false, true];

/// Shows the totals of the flights, or their map
pub fn show(tabs: &Tabs, map: bool) {
    settings().overview.update(|overview| overview.map = map);
    tabs.show(None);
}

/// Of the flights that are listed
pub fn overview(tabs: &Rc<Tabs>) -> View {
    let on = settings().overview;
    let is_map = computed(move || on.with(|on| on.map));
    let (stats, totals) = (tabs.shelf.stats, tabs.shelf.totals);
    let flights = computed(move || totals.with(|totals| totals.total.flights));
    let all = computed(move || stats.with(|stats| stats.total.flights));
    let left_out = move || (flights.get() < all.get()).then(|| all.get());
    let header = view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .h(px(56.0))
        .flex_none()
        .px(px(28.0))
        .child(
            text(move || count(flights.get() as usize))
                .text_size(px(19.0))
                .line_height(px(26.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(dynamic(move || {
            left_out().map(|all| small(format!("of {all}, with your filters")))
        }))
        .child(view().flex_1())
        .child(
            segments(
                "Overview",
                &VIEWS,
                |map| if map { "Map" } else { "Totals" },
                Some(|map| if map { icons::MAP } else { icons::STATUS }),
                move || is_map.get(),
                move |map| on.update(|on| on.map = map),
            )
            .w(px(190.0))
            .h(px(30.0)),
        );
    let of = tabs.clone();
    let shown = view()
        .flex_1()
        .min_h(px(0.0))
        .style_when(move || is_map.get(), |s| s.hidden())
        .child(
            scroll().flex_1().child(
                view()
                    .px(px(28.0))
                    .pt(px(4.0))
                    .pb(px(24.0))
                    .gap(px(22.0))
                    .child(dynamic(move || totals.with(|totals| summed(&of, totals))))
                    .child(tables(tabs)),
            ),
        )
        .child(months(tabs));
    // Made the first time it shows, then it stays where the user left it
    let was = Cell::new(false);
    let wanted = computed(move || {
        was.set(was.get() || is_map.get());
        was.get()
    });
    let of = tabs.clone();
    let on_map = view()
        .flex_1()
        .min_h(px(0.0))
        .border_t_1()
        .border_color(line())
        .style_when(move || !is_map.get(), |s| s.hidden())
        .child(when(wanted, move || atlas(&Atlas::new(&of), &of)));
    view()
        .flex_1()
        .min_h(px(0.0))
        .test_id("overview")
        .child(header)
        .child(shown)
        .child(on_map)
}

fn summed(tabs: &Rc<Tabs>, stats: &Stats) -> View {
    let total = &stats.total;
    if total.flights == 0 {
        return view().child(small("Nothing to add up with these filters."));
    }
    let figures = [
        ("in the air", time_flown(total.time)),
        ("flown", distance(total.distance, units())),
        ("photos", stats.photos.to_string()),
        ("videos", stats.videos.to_string()),
    ];
    let figures = figures.map(|(name, value)| {
        view()
            .child(figure(value, 25.0).line_height(px(32.0)))
            .child(small(name))
    });
    let best = &stats.records;
    let records = [
        record(tabs, "Longest", &best.longest, |row| {
            row.air_time.or(row.duration).map(clock)
        }),
        record(tabs, "Farthest", &best.farthest, |row| {
            Some(distance(row.max_distance?, units()))
        }),
        record(tabs, "Highest", &best.highest, |row| {
            Some(measure(row.max_height?, Quantity::Length, 0, units()))
        }),
        record(tabs, "Fastest", &best.fastest, |row| {
            Some(measure(row.max_speed?, Quantity::Speed, 1, units()))
        }),
    ];
    let mut records = records.into_iter().flatten().peekable();
    let records = records.peek().is_some().then(|| {
        view()
            .flex_row()
            .flex_wrap()
            .border_t_1()
            .border_b_1()
            .border_color(line())
            .children(records)
    });
    view()
        .gap(px(18.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(44.0))
                .children(figures),
        )
        .children(records)
}

/// The flight with the most of something, which it opens
fn record(
    tabs: &Rc<Tabs>,
    name: &'static str,
    of: &Option<FlightRow>,
    written: fn(&FlightRow) -> Option<String>,
) -> Option<View> {
    let entry = tabs.shelf.entry(tabs.shelf.held().as_ref(), of.clone()?);
    let value = written(&entry.row)?;
    let (tabs, opened) = (tabs.clone(), entry.clone());
    let shown = view()
        .flex_1()
        .min_w(px(176.0))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(10.0))
        .hover(|s| s.bg(look::hover()))
        .on_click(move || tabs.open(&opened, false))
        .child(mark(&entry, 52.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(small(name))
                .child(figure(value, 17.0).line_height(px(24.0)))
                .child(small(entry.title.clone()).text_color(look::ink_3())),
        );
    Some(shown)
}
