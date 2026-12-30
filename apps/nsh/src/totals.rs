//! What each aircraft and each battery did, where they are named too, and the flights month by
//! month.

use std::rc::Rc;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{EquipmentKind, EquipmentTotal, MonthTotal, Total};
use nsh_base::{table, table_body, table_cell, table_head, table_header, table_row};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::segments;
use crate::equipment::{self, called};
use crate::filter::{Facet, only};
use crate::flights::{Entry, distance};
use crate::icons;
use crate::in_place::in_place;
use crate::info::{has, pencil};
use crate::list::{count, time_flown};
use crate::look::{self, ACCENT, Clicked, INK, RADIUS, line, small};
use crate::menu::{Row, menu_on};
use crate::panels::{painted, rect};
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
        (timed > 0).then(|| self.total.time / timed as f64)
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
    column("In the air", Room::Figure(78.0), 0.0),
    column("Flights", Room::Figure(56.0), 0.0),
    column("Average", Room::Figure(66.0), NARROW),
    column("Flown", Room::Figure(84.0), NARROW),
    column("Last flight", Room::Figure(92.0), 0.0),
];

const BATTERIES: Columns = [
    column("Name", Room::Part(1.5), 0.0),
    column("Aircraft", Room::Part(1.0), NARROWER),
    column("", Room::Part(1.2), NARROWER),
    column("In the air", Room::Figure(78.0), 0.0),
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
            let first = rows.first()?;
            let most = first.total.time.max(1.0);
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
    let equipment = tabs.shelf.equipment;
    let hidden = settings().hide_serials;
    let second = match kind {
        EquipmentKind::Aircraft => text(one.model.clone().unwrap_or_default()),
        EquipmentKind::Battery => {
            let on = one.on.clone();
            text(move || {
                let name = on.as_ref().and_then(|(serial, model)| {
                    let kind = EquipmentKind::Aircraft;
                    let (serial, model) = (serial.as_deref(), model.as_deref());
                    equipment.with(|all| called(all, kind, serial, model, hidden.get().0))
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
    let Some(serial) = one.serial.clone() else {
        return line.into_element();
    };
    let shelf = tabs.shelf.clone();
    menu_on(
        view().child(line),
        signal(false),
        |_| true,
        move || {
            let (of, listed) = (shelf.clone(), serial.clone());
            let mut rows = vec![Row::act(
                icons::FILTER,
                "Show only its flights",
                "",
                move || {
                    only(&of, facet(kind), &listed);
                },
            )];
            if shelf.names() {
                let serial = serial.clone();
                rows.push(Row::act(icons::PENCIL, "Rename", "", move || {
                    typing.set(Some(serial.clone()));
                }));
            }
            rows
        },
    )
    .into_element()
}

fn facet(kind: EquipmentKind) -> Facet {
    match kind {
        EquipmentKind::Aircraft => Facet::Aircraft,
        EquipmentKind::Battery => Facet::Battery,
    }
}

/// Its name, which lists its flights alone, and what lets the user change it
fn named(
    tabs: &Rc<Tabs>,
    kind: EquipmentKind,
    one: &Flown,
    typing: Signal<Option<String>>,
) -> View {
    let equipment = tabs.shelf.equipment;
    let hidden = settings().hide_serials;
    let (serial, model) = (one.serial.clone(), one.model.clone());
    let name = computed(move || {
        let (serial, model) = (serial.as_deref(), model.as_deref());
        let name = equipment.with(|all| called(all, kind, serial, model, hidden.get().0));
        name.unwrap_or("Unknown aircraft".to_owned())
    });
    let shown = move || text(move || SharedString::from(name.get())).number_of_lines(1u32);
    let Some(serial) = one.serial.clone() else {
        return view().child(shown());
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
        let shelf = tabs.shelf.clone();
        let (renamed, listed) = (serial.clone(), serial);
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
            .child(
                view()
                    .flex_shrink_1()
                    .min_w(px(0.0))
                    .ml(px(-6.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(RADIUS))
                    .hover(|s| s.bg(look::on()))
                    .on_click(move || only(&shelf, facet(kind), &listed))
                    .child(shown()),
            )
            .children(rename)
            .into_element()
    }))
}

/// A month, from January of the year 0
type Month = i32;

fn parsed(month: &str) -> Option<Month> {
    let (year, month) = month.split_once('-')?;
    let month: i32 = month.parse().ok()?;
    Some(year.parse::<i32>().ok()? * 12 + month - 1)
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// From the first with flights to the last, those between without any too
fn filled(months: &[MonthTotal]) -> Vec<(Month, Total)> {
    let known = months
        .iter()
        .filter_map(|one| Some((parsed(&one.month)?, one.total)));
    let known: Vec<(Month, Total)> = known.collect();
    let (Some((first, _)), Some((last, _))) = (known.first(), known.last()) else {
        return Vec::new();
    };
    let mut known = known.iter().peekable();
    // A log with a wrong clock would make thousands
    let first = (*first).max(last - 12 * 40);
    (first..=*last)
        .map(|month| {
            while known.next_if(|(one, _)| *one < month).is_some() {}
            let total = known.next_if(|(one, _)| *one == month);
            (month, total.map(|(_, total)| *total).unwrap_or_default())
        })
        .collect()
}

/// The room of each month in a width, in points
fn step(width: f32, months: usize) -> f32 {
    (width / months.max(1) as f32).min(48.0)
}

const AXIS: f32 = 20.0;

/// The flights month by month, by their time or by their count
pub fn months(tabs: &Rc<Tabs>) -> View {
    let totals = tabs.shelf.totals;
    let all = computed(move || totals.with(|totals| filled(&totals.months)));
    let on = settings().overview;
    let by_flights = computed(move || on.with(|on| on.by_flights));
    let width = signal(0.0_f32);
    let over = signal(None::<usize>);
    let told = move || {
        let (month, total) = all.with(|all| all.get(over.get()?).copied())?;
        let name = MONTHS[month.rem_euclid(12) as usize];
        let (year, flights) = (month.div_euclid(12), count(total.flights as usize));
        Some(match total.flights {
            0 => format!("{name} {year}, {flights}"),
            _ => format!("{name} {year}, {flights}, {}", time_flown(total.time)),
        })
    };
    let header = view()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .h(px(40.0))
        .child(text("By month").font_weight(FontWeight::SEMIBOLD))
        .child(small(move || {
            SharedString::from(told().unwrap_or_default())
        }))
        .child(view().flex_1())
        .child(
            segments(
                "By month",
                &[false, true],
                |flights| if flights { "Flights" } else { "Hours" },
                None,
                move || by_flights.get(),
                move |flights| on.update(|on| on.by_flights = flights),
            )
            .w(px(130.0))
            .h(px(26.0)),
        );
    let bars = painted(move |w, h| all.with(|all| bars(all, by_flights.get(), over.get(), w, h)));
    let chart = view()
        .flex_1()
        .min_h(px(0.0))
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .on_mouse_move(move |event: &MouseEvent| {
            let months = all.with_untracked(Vec::len);
            let at = event.position.x.0 / step(width.get_untracked(), months);
            over.set((at >= 0.0 && at < months as f32).then_some(at as usize));
        })
        .on_mouse_leave(move |_: &MouseEvent| over.set(None))
        .child(bars.pointer_events(PointerEvents::None));
    view()
        .flex_none()
        .h(px(164.0))
        .px(px(28.0))
        .pb(px(8.0))
        .border_t_1()
        .border_color(line())
        .test_id("months")
        .style_when(move || all.with(Vec::is_empty), |s| s.hidden())
        .child(header)
        .child(chart)
}

fn bars(all: &[(Month, Total)], by_flights: bool, over: Option<usize>, w: f32, h: f32) -> Painter {
    let value = |total: &Total| match by_flights {
        true => total.flights as f64,
        false => total.time,
    };
    let most = all.iter().map(|(_, total)| value(total));
    let most = most.fold(0.0, f64::max).max(f64::MIN_POSITIVE);
    let (step, high) = (step(w, all.len()), (h - AXIS).max(1.0));
    let gap = (step * 0.2).min(4.0);
    let mut p = Painter::new()
        .text_align(CanvasTextAlign::Left)
        .text_baseline(CanvasTextBaseline::Middle);
    let mut free = 0.0;
    for (index, (month, total)) in all.iter().enumerate() {
        let x = index as f32 * step;
        let is_left_out = over.is_some_and(|over| over != index);
        let tall = match value(total) {
            0.0 => 0.0,
            // One flight among hundreds still shows
            value => ((value / most) as f32 * (high - 2.0)).max(2.0),
        };
        if tall > 0.0 {
            p = p
                .global_alpha(if is_left_out { 0.45 } else { 1.0 })
                .fill_color(color(ACCENT))
                .begin_path()
                .round_rect(
                    rect(x, high - tall, step - gap, tall),
                    px(1.5_f32.min(tall / 2.0)),
                )
                .fill()
                .global_alpha(1.0);
        }
        let place = month.rem_euclid(12) as usize;
        let (name, font, ink) = match place {
            _ if place == 0 || index == 0 => (
                month.div_euclid(12).to_string(),
                "600 11px Inter, sans-serif",
                color(INK),
            ),
            // Not when the next year would have no room
            3 | 6 | 9 if step * 3.0 >= 34.0 => (
                MONTHS[place][..3].to_owned(),
                look::CANVAS_FONT,
                color(look::ink_3()),
            ),
            _ => continue,
        };
        let wide = measure_text(font, &name).0;
        if x >= free && x + wide <= w {
            p = p
                .font(font)
                .fill_color(ink)
                .fill_text(&name, x, high + AXIS / 2.0 + 2.0);
            free = x + wide + 8.0;
        }
    }
    p.fill_color(color(line()))
        .begin_path()
        .rect(rect(0.0, high, w, 1.0))
        .fill()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_months_without_flights_are_there_too() {
        let one = |month: &str, flights| MonthTotal {
            month: month.to_owned(),
            total: Total {
                flights,
                ..Total::default()
            },
        };
        let all = filled(&[one("2025-11", 2), one("2026-02", 5)]);
        let flights: Vec<u64> = all.iter().map(|(_, total)| total.flights).collect();
        assert_eq!(flights, [2, 0, 0, 5]);
        assert_eq!(all[2].0, 2026 * 12);
        assert!(filled(&[]).is_empty());
        // A clock that was never set
        let all = filled(&[one("1970-01", 1), one("2026-02", 5)]);
        assert_eq!(all.len(), 481);
        assert_eq!(all.last().unwrap().1.flights, 5);
    }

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
}
