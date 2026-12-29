//! All the flights at once: what they add up to, the longest and the farthest, the aircraft.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_model::{EventKind, Quantity, Summary};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::flights::{Entry, distance, measure};
use crate::list::{count, mark, time_flown};
use crate::look::{self, ACCENT, line, rule, small};
use crate::panels::UNITS;
use crate::panels::details::figure;

pub fn overview(tabs: &Rc<Tabs>) -> AnyElement {
    let tabs = tabs.clone();
    dynamic(move || of(&tabs, &tabs.flights.get())).into_element()
}

fn of(tabs: &Rc<Tabs>, flights: &[Rc<Entry>]) -> Scroll {
    let total = |of: fn(&Entry) -> f64| flights.iter().map(|entry| of(entry)).sum::<f64>();
    let events = |kind: EventKind| -> u32 {
        let all = flights.iter().flat_map(|entry| entry.flight.events());
        all.filter(|event| event.kind == kind)
            .map(|event| event.count)
            .sum()
    };
    let figures = [
        ("In the air", time_flown(total(Entry::air_time))),
        ("Flights", flights.len().to_string()),
        (
            "Flown",
            distance(
                total(|entry| entry.flight.summary.distance_traveled.unwrap_or(0.0)),
                UNITS,
            ),
        ),
        ("Photos", events(EventKind::Photo).to_string()),
        ("Videos", events(EventKind::VideoStart).to_string()),
    ];
    let cards = figures.map(|(name, value)| {
        card()
            .flex_1()
            .px(px(16.0))
            .py(px(13.0))
            .gap(px(3.0))
            .child(figure(value, 21.0))
            .child(small(name))
    });
    let records = [
        record(tabs, flights, "Longest", |s| s.air_time, clock),
        record(tabs, flights, "Farthest", farthest, |v| distance(v, UNITS)),
        record(
            tabs,
            flights,
            "Highest",
            |s| s.max_height,
            |v| measure(v, Quantity::Length, 0, UNITS),
        ),
        record(
            tabs,
            flights,
            "Fastest",
            |s| s.max_horizontal_speed,
            |v| measure(v, Quantity::Speed, 1, UNITS),
        ),
    ];
    scroll().flex_1().child(
        view()
            .px(px(28.0))
            .py(px(24.0))
            .gap(px(14.0))
            .child(
                text(count(flights.len()))
                    .text_size(px(19.0))
                    .line_height(px(26.0))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(view().flex_row().gap(px(12.0)).children(cards))
            .child(
                view()
                    .flex_row()
                    .gap(px(12.0))
                    .children(records.into_iter().flatten()),
            )
            .child(aircraft(flights)),
    )
}

fn farthest(summary: &Summary) -> Option<f64> {
    summary
        .max_distance_to_home
        .or(summary.max_distance_to_takeoff)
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
    flights: &[Rc<Entry>],
    name: &'static str,
    of: fn(&Summary) -> Option<f64>,
    written: impl Fn(f64) -> String,
) -> Option<View> {
    let known = flights
        .iter()
        .filter_map(|entry| Some((entry.clone(), of(&entry.flight.summary)?)));
    let (entry, value) = known.max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (tabs, opened) = (tabs.clone(), entry.clone());
    let shown = card()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(13.0))
        .hover(|s| s.bg(look::hover()))
        .on_press(move || tabs.open(&opened))
        .child(mark(&entry, 52.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(small(name))
                .child(figure(written(value), 17.0).line_height(px(24.0)))
                .child(small(entry.title.clone()).text_color(look::ink_3())),
        );
    Some(shown)
}

/// The time each aircraft flew, the most first
fn aircraft(flights: &[Rc<Entry>]) -> View {
    let mut flown: Vec<(String, usize, f64)> = Vec::new();
    for entry in flights {
        let name = entry.aircraft();
        let name = name.unwrap_or("Unknown aircraft".to_owned());
        match flown.iter_mut().find(|(known, ..)| *known == name) {
            Some((_, flights, time)) => {
                *flights += 1;
                *time += entry.air_time();
            }
            None => flown.push((name, 1, entry.air_time())),
        }
    }
    flown.sort_by(|a, b| b.2.total_cmp(&a.2));
    let most = flown.first().map_or(1.0, |(_, _, time)| time.max(1.0));
    let rows = flown.into_iter().map(|(name, flights, time)| {
        view().child(rule()).child(
            view()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .h(px(38.0))
                .px(px(16.0))
                .child(text(name).w(px(220.0)).number_of_lines(1u32))
                .child(small(count(flights)).w(px(70.0)))
                .child(
                    view().flex_1().h(px(6.0)).child(
                        view()
                            .h_full()
                            .w(relative((time / most) as f32))
                            .rounded(px(2.0))
                            .bg(ACCENT),
                    ),
                )
                .child(look::mono(time_flown(time)).w(px(74.0)).text_right()),
        )
    });
    card()
        .child(
            text("Aircraft")
                .px(px(16.0))
                .py(px(11.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(rows)
}
