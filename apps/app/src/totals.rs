//! What each aircraft and each battery did, where they are named too.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{EquipmentKind, EquipmentTotal, Total};
use nsh_base::{table, table_body, table_cell, table_head, table_header, table_row};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::equipment::{self, called};
use crate::filter::{Facet, only};
use crate::flights::{Entry, distance};
use crate::icons;
use crate::in_place::in_place;
use crate::info::{has, pencil};
use crate::list::time_flown;
use crate::look::{self, ACCENT, Clicked, RADIUS, line, small};
use crate::menu::{Row, menu_on};
use crate::settings::{settings, units};

/// Under this width, in points, only what matters most is kept of the tables
const NARROW: f32 = 860.0;
const NARROWER: f32 = 620.0;

/// An aircraft or a battery. Its name isn't here: a table made again would lose the one typed.
#[derive(Clone, PartialEq)]
struct Flown {
    serial: Option<String>,
    model: Option<String>,
    total: Total,
    cycles: Option<u32>,
    last: Option<String>,
    /// What a battery flew last: the serial and the model of the aircraft
    on: Option<(Option<String>, Option<String>)>,
}

impl Flown {
    fn of(kind: EquipmentKind, one: &EquipmentTotal, found: &[Rc<Entry>]) -> Flown {
        let serial = one.serial.as_ref();
        let flights = found
            .iter()
            .filter(|entry| serial.is_some_and(|serial| has(entry, kind, serial)));
        let last = flights.max_by_key(|entry| entry.row.start);
        let date = "%-d %b %Y";
        // In the time of where it was, as in the list
        let day = last.and_then(|entry| entry.start(date));
        let elsewhere = || {
            let last = one
                .last_flight?
                .to_zoned_datetime(jiff::tz::TimeZone::system());
            Some(last.strftime(date).to_string())
        };
        let on = last.filter(|_| kind == EquipmentKind::Battery).map(|last| {
            let aircraft = &last.row.aircraft;
            (aircraft.serial.clone(), aircraft.model.clone())
        });
        Flown {
            serial: one.serial.clone(),
            model: one.model.clone(),
            total: one.total,
            cycles: one.cycles,
            last: day.or_else(elsewhere),
            on,
        }
    }

    /// Of a flight with a known time
    fn average(&self) -> Option<f64> {
        let timed = self.total.flights.saturating_sub(self.total.without_time);
        (timed > 0).then_some(self.total.time / timed as f64)
    }
}

/// How much room a column takes, and whether it goes first when there is little
#[derive(Clone, Copy)]
enum Room {
    /// A part of what the others leave
    Part(f32),
    /// Points, for a figure at the right
    Figure(f32),
}

#[derive(Clone, Copy)]
struct Column {
    name: &'static str,
    room: Room,
    /// Hidden under this width
    from: f32,
}

const fn column(name: &'static str, room: Room, from: f32) -> Column {
    Column { name, room, from }
}

type Columns = [Column; 8];

const AIRCRAFT: Columns = [
    column("Name", Room::Part(1.5), 0.0),
    column("Model", Room::Part(1.0), NARROWER),
    column("", Room::Part(1.2), NARROWER),
    column("Flight time", Room::Figure(78.0), 0.0),
    column("Flights", Room::Figure(56.0), 0.0),
    column("Average", Room::Figure(66.0), NARROW),
    column("Flown", Room::Figure(84.0), NARROW),
    column("Last flight", Room::Figure(92.0), 0.0),
];

const BATTERIES: Columns = [
    column("Name", Room::Part(1.5), 0.0),
    column("Aircraft", Room::Part(1.0), NARROWER),
    column("", Room::Part(1.2), NARROWER),
    column("Flight time", Room::Figure(78.0), 0.0),
    column("Flights", Room::Figure(56.0), 0.0),
    column("Average", Room::Figure(66.0), NARROW),
    column("Cycles", Room::Figure(84.0), NARROW),
    column("Last flight", Room::Figure(92.0), 0.0),
];

impl Column {
    fn fits<T: Styled>(self, cell: T) -> T {
        match self.room {
            Room::Part(part) => cell.flex_1().flex_grow(part).min_w(px(0.0)),
            Room::Figure(wide) => cell.w(px(wide)).flex_none().items_end(),
        }
    }
}

/// The aircraft, then the batteries, with the most flown first
pub fn tables(tabs: &Rc<Tabs>) -> View {
    let width = signal(0.0_f32);
    view()
        .gap(px(22.0))
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(flown(tabs, EquipmentKind::Aircraft, width))
        .child(flown(tabs, EquipmentKind::Battery, width))
}

fn flown(tabs: &Rc<Tabs>, kind: EquipmentKind, width: Signal<f32>) -> View {
    let (totals, found) = (tabs.shelf.totals, tabs.shelf.found);
    let rows = computed(move || {
        found.with(|found| {
            totals.with(|totals| {
                let all = match kind {
                    EquipmentKind::Aircraft => &totals.aircraft,
                    EquipmentKind::Battery => &totals.batteries,
                };
                // A log not read yet tells none, and many don't tell their battery
                let known = |one: &&EquipmentTotal| match kind {
                    EquipmentKind::Aircraft => one.model.is_some() || one.total.time > 0.0,
                    EquipmentKind::Battery => one.serial.is_some(),
                };
                let all = all.iter().filter(known);
                all.map(|one| Flown::of(kind, one, found))
                    .collect::<Vec<_>>()
            })
        })
    });
    // The one whose name is typed
    let typing = signal(None::<String>);
    let tabs = tabs.clone();
    view().child(dynamic(move || {
        rows.with(|rows| {
            let (title, columns) = match kind {
                EquipmentKind::Aircraft => ("Aircraft", &AIRCRAFT),
                EquipmentKind::Battery => ("Batteries", &BATTERIES),
            };
            if rows.is_empty() {
                return None;
            }
            let most = longest(rows);
            let heads = columns.iter().map(|column| {
                let name = small(column.name).text_color(look::ink_3());
                let head = column.fits(table_head().child(name));
                let from = column.from;
                head.style_when(move || width.get() < from, |s| s.hidden())
            });
            let head = across(table_row().children(heads.collect::<Vec<_>>())).h(px(26.0));
            let lines = rows
                .iter()
                .map(|one| row(&tabs, kind, one, most, typing, (columns, width)));
            Some(
                view()
                    .test_id(match kind {
                        EquipmentKind::Aircraft => "aircraft",
                        EquipmentKind::Battery => "batteries",
                    })
                    .child(text(title).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        table()
                            .accessibility_label(SharedString::from(title))
                            .child(table_header().child(head))
                            .child(table_body().children(lines.collect::<Vec<_>>())),
                    ),
            )
        })
    }))
}

/// The time of the one flown the most, for the bars: not always the first, as those unknown come
/// last whatever they flew
fn longest(rows: &[Flown]) -> f64 {
    let times = rows.iter().map(|one| one.total.time);
    times.fold(1.0, f64::max)
}

fn across<T: Styled>(row: T) -> T {
    row.flex_row()
        .items_center()
        .gap(px(14.0))
        .border_b_1()
        .border_color(line())
}

fn row(
    tabs: &Rc<Tabs>,
    kind: EquipmentKind,
    one: &Flown,
    most: f64,
    typing: Signal<Option<String>>,
    (columns, width): (&Columns, Signal<f32>),
) -> AnyElement {
    let (equipment, models) = (tabs.shelf.equipment, tabs.shelf.models);
    let hidden = settings().hide_serials;
    let second = match kind {
        EquipmentKind::Aircraft => text(one.model.clone().unwrap_or_default()),
        EquipmentKind::Battery => {
            let on = one.on.clone();
            text(move || {
                let name = on.as_ref().and_then(|(serial, model)| {
                    let kind = EquipmentKind::Aircraft;
                    let (serial, model) = (serial.as_deref(), model.as_deref());
                    equipment.with(|all| {
                        models.with(|models| called(all, models, kind, serial, model, hidden.get()))
                    })
                });
                SharedString::from(name.unwrap_or_default())
            })
        }
    };
    let bar = view()
        .h(px(6.0))
        .w(relative((one.total.time / most) as f32))
        .min_w(px(1.0))
        .rounded(px(2.0))
        .bg(ACCENT);
    let number = |told: String| look::mono(told).number_of_lines(1u32).into_element();
    let last_but_one = match kind {
        EquipmentKind::Aircraft => {
            let far = one.total.distance;
            (far > 0.0).then(|| distance(far, units()))
        }
        EquipmentKind::Battery => one.cycles.map(|cycles| cycles.to_string()),
    };
    let cells: [AnyElement; 8] = [
        named(tabs, kind, one, typing).into_element(),
        second
            .number_of_lines(1u32)
            .text_color(look::ink_2())
            .into_element(),
        bar.into_element(),
        number(match one.total.time {
            // Not nothing
            time if time > 0.0 && time < 60.0 => format!("{time:.0} s"),
            time => time_flown(time),
        }),
        number(one.total.flights.to_string()),
        number(one.average().map(clock).unwrap_or_default()),
        number(last_but_one.unwrap_or_default()),
        number(one.last.clone().unwrap_or_default()),
    ];
    let cells = columns.iter().zip(cells).map(|(column, cell)| {
        let from = column.from;
        let cell = column.fits(table_cell().child(cell));
        cell.style_when(move || width.get() < from, |s| s.hidden())
    });
    let line = across(table_row().children(cells.collect::<Vec<_>>()))
        .h(px(34.0))
        .hover(|s| s.bg(look::hover()));
    let Some((facet, value)) = filtered_by(kind, one) else {
        return line.into_element();
    };
    let serial = one.serial.clone();
    let shelf = tabs.shelf.clone();
    menu_on(
        view().child(line),
        signal(false),
        |_| true,
        move || {
            let (of, listed) = (shelf.clone(), value.clone());
            let mut rows = vec![Row::act(
                icons::FILTER,
                "Show only these flights",
                "",
                move || {
                    only(&of, facet, &listed);
                },
            )];
            if let Some(serial) = serial.clone().filter(|_| shelf.names()) {
                rows.push(Row::act(icons::PENCIL, "Rename", "", move || {
                    typing.set(Some(serial.clone()));
                }));
            }
            rows
        },
    )
    .into_element()
}

/// What lists its flights: its serial, or the model of an aircraft without one
fn filtered_by(kind: EquipmentKind, one: &Flown) -> Option<(Facet, String)> {
    let serial = one.serial.clone();
    match kind {
        EquipmentKind::Battery => Some((Facet::Battery, serial?)),
        EquipmentKind::Aircraft => {
            let by_serial = serial.map(|serial| (Facet::Aircraft, serial));
            by_serial.or_else(|| Some((Facet::Model, one.model.clone()?)))
        }
    }
}

/// Its name, which lists its flights alone, and what lets the user change it
fn named(
    tabs: &Rc<Tabs>,
    kind: EquipmentKind,
    one: &Flown,
    typing: Signal<Option<String>>,
) -> View {
    let (equipment, models) = (tabs.shelf.equipment, tabs.shelf.models);
    let hidden = settings().hide_serials;
    let (serial, model) = (one.serial.clone(), one.model.clone());
    let name = computed(move || {
        let (serial, model) = (serial.as_deref(), model.as_deref());
        let name = equipment.with(|all| {
            models.with(|models| called(all, models, kind, serial, model, hidden.get()))
        });
        name.unwrap_or("Unknown aircraft".to_owned())
    });
    let shown = move || text(move || SharedString::from(name.get())).number_of_lines(1u32);
    let Some((facet, value)) = filtered_by(kind, one) else {
        return view().child(shown());
    };
    let shelf = tabs.shelf.clone();
    let pressed = move || {
        let (shelf, value) = (shelf.clone(), value.clone());
        view()
            .flex_shrink_1()
            .min_w(px(0.0))
            .ml(px(-6.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(RADIUS))
            .hover(|s| s.bg(look::on()))
            .on_click(move || only(&shelf, facet, &value))
            .child(shown())
    };
    let Some(serial) = one.serial.clone() else {
        // As wide as its name
        return view().flex_row().child(pressed());
    };
    let of = serial.clone();
    let is_typed = computed(move || typing.with(|typing| typing.as_ref() == Some(&of)));
    let (label, hint) = match kind {
        EquipmentKind::Aircraft => ("Rename this aircraft", "Aircraft name"),
        EquipmentKind::Battery => ("Rename this battery", "Battery name"),
    };
    let tabs = tabs.clone();
    view().child(dynamic(move || {
        let (tabs, serial) = (tabs.clone(), serial.clone());
        if is_typed.get() {
            let own = equipment.with_untracked(|all| {
                let one = equipment::find(all, kind, &serial)?;
                one.name.clone()
            });
            let field = in_place(&own.unwrap_or_default(), move |name| {
                // Another may be typed already
                if typing.with_untracked(|typing| typing.as_ref() == Some(&serial)) {
                    typing.set(None);
                }
                if let (Some(name), Some(home)) = (name, tabs.shelf.held()) {
                    let told = tabs.clone();
                    let failed = move |why| told.opening.fail(why);
                    let serial = serial.clone();
                    tabs.shelf.name_equipment(&home, kind, serial, name, failed);
                }
            });
            return field
                .placeholder(hint)
                .placeholder_color(move || color(look::ink_3()))
                .ml(px(-6.0))
                .h(px(24.0))
                .into_element();
        }
        let renamed = serial;
        let may = tabs.shelf.names();
        let rename = may.then(|| {
            view()
                .size(px(24.0))
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS))
                .hover(|s| s.bg(look::on()))
                .label(label)
                .on_click(move || typing.set(Some(renamed.clone())))
                .child(pencil())
        });
        view()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .child(pressed())
            .children(rename)
            .into_element()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_average_is_of_the_flights_with_a_time() {
        let mut one = Flown::of(EquipmentKind::Aircraft, &EquipmentTotal::default(), &[]);
        assert_eq!(one.average(), None);
        one.total = Total {
            flights: 3,
            time: 600.0,
            without_time: 1,
            ..Total::default()
        };
        assert_eq!(one.average(), Some(300.0));
    }

    #[test]
    fn no_bar_is_longer_than_that_of_the_unknown_ones_which_come_last() {
        let flown = |time| {
            let total = Total {
                time,
                ..Total::default()
            };
            let one = EquipmentTotal {
                total,
                ..EquipmentTotal::default()
            };
            Flown::of(EquipmentKind::Aircraft, &one, &[])
        };
        assert_eq!(longest(&[flown(600.0), flown(60.0), flown(5400.0)]), 5400.0);
        assert_eq!(longest(&[flown(0.0)]), 1.0);
    }
}
