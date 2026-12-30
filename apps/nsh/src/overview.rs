//! All the flights at once: what they add up to, the longest and the farthest, the aircraft, or
//! where they are on a map.

use std::cell::Cell;
use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{EquipmentTotal, FlightRow, Stats};
use dronerefly_model::Quantity;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::segments;
use crate::flights::{distance, measure};
use crate::icons;
use crate::list::{count, mark, time_flown};
use crate::look::{self, ACCENT, Clicked, line, rule, small};
use crate::map::{Atlas, atlas};
use crate::panels::details::figure;
use crate::settings::{settings, units};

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
        .child(dynamic(move || totals.with(|totals| summed(&of, totals))));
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

fn summed(tabs: &Rc<Tabs>, stats: &Stats) -> Scroll {
    let total = &stats.total;
    let figures = [
        ("In the air", time_flown(total.time)),
        ("Flights", total.flights.to_string()),
        ("Flown", distance(total.distance, units())),
        ("Photos", stats.photos.to_string()),
        ("Videos", stats.videos.to_string()),
    ];
    let cards = figures.map(|(name, value)| {
        card()
            .flex_1()
            .min_w(px(124.0))
            .px(px(16.0))
            .py(px(13.0))
            .gap(px(3.0))
            .child(figure(value, 21.0))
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
    scroll().flex_1().child(
        view()
            .px(px(28.0))
            .pt(px(4.0))
            .pb(px(24.0))
            .gap(px(14.0))
            .child(cards_in_rows().children(cards))
            .child(cards_in_rows().children(records.into_iter().flatten()))
            .children((total.flights > 0).then(|| aircraft(&stats.aircraft))),
    )
}

/// On more rows where there is less room, as between the two side panels
fn cards_in_rows() -> View {
    view().flex_row().flex_wrap().gap(px(12.0))
}

fn card() -> View {
    view()
        .rounded(px(8.0))
        .border_1()
        .border_color(line())
        .bg(look::PANEL)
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
    let shown = card()
        .flex_1()
        .min_w(px(176.0))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(13.0))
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

/// The time each aircraft flew, the most first
fn aircraft(flown: &[EquipmentTotal]) -> View {
    let most = flown.first().map_or(1.0, |first| first.total.time.max(1.0));
    // A log not read yet tells none
    let known = |aircraft: &&EquipmentTotal| aircraft.model.is_some() || aircraft.total.time > 0.0;
    let rows = flown.iter().filter(known).map(|aircraft| {
        let name = aircraft.name.clone().or_else(|| aircraft.model.clone());
        let name = name.unwrap_or("Unknown aircraft".to_owned());
        let (flights, time) = (aircraft.total.flights as usize, aircraft.total.time);
        view().child(rule()).child(
            view()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .h(px(38.0))
                .px(px(16.0))
                .child(
                    text(name)
                        .w(px(220.0))
                        .min_w(px(0.0))
                        .flex_shrink_1()
                        .number_of_lines(1u32),
                )
                .child(small(count(flights)).w(px(70.0)).flex_none())
                .child(
                    view().flex_1().h(px(6.0)).child(
                        view()
                            .h_full()
                            .w(relative((time / most) as f32))
                            .rounded(px(2.0))
                            .bg(ACCENT),
                    ),
                )
                .child(
                    look::mono(time_flown(time))
                        .w(px(74.0))
                        .flex_none()
                        .text_right(),
                ),
        )
    });
    card()
        .child(
            text("Aircraft")
                .px(px(16.0))
                .py(px(11.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(rows.collect::<Vec<_>>())
}
