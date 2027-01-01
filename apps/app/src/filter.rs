//! What narrows the list, beside the search: the panel where it is chosen, and the filters set,
//! each taken off by a press.

use std::rc::Rc;

use dronerefly_library::{
    Bounds as Area, Equipment, EquipmentKind, EquipmentTotal, FlightRow, Query, Sort, TagCount,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use nsh_base::{CheckboxElement, radio_group, toggle, toggle_group};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use crate::controls::{button as named_button, option, ticked};
use crate::current::Current;
use crate::equipment::called;
use crate::icons::{self, icon};
use crate::info::{COLORS, dot};
use crate::list::count;
use crate::look::{self, ACCENT, CONTROL, Clicked, INK, TAG, hint, line, mono, small};
use crate::menu::{Row, check, dropped, menu_under, sheet_of};
use crate::phone::is_phone;
use crate::settings::settings;
use crate::shelf::Shelf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    #[default]
    All,
    Year,
    /// The last ones
    Days(u16),
    /// From one to another, in the local time of the flights
    Between(Date, Date),
}

/// The days from one to another: a year or a month by its name when they are all there
pub fn named(first: Date, last: Date) -> String {
    let is_whole = |from: Date, to: Date| from == first && to == last;
    let told = |day: Date, format: &str| day.strftime(format).to_string();
    if is_whole(first.first_of_year(), first.last_of_year()) {
        return first.year().to_string();
    }
    if is_whole(first.first_of_month(), first.last_of_month()) {
        return told(first, "%B %Y");
    }
    let end = told(last, "%-d %b %Y");
    let start = match (first.year() == last.year(), first.month() == last.month()) {
        _ if first == last => return end,
        (true, true) => told(first, "%-d"),
        (true, false) => told(first, "%-d %b"),
        _ => told(first, "%-d %b %Y"),
    };
    format!("{start} to {end}")
}

impl Period {
    const ALL: [Period; 5] = [
        Period::All,
        Period::Year,
        Period::Days(90),
        Period::Days(30),
        Period::Days(7),
    ];

    fn name(self) -> String {
        match self {
            Period::All => "All time".to_owned(),
            Period::Year => "This year".to_owned(),
            Period::Days(days) => format!("{days} days"),
            Period::Between(first, last) => named(first, last),
        }
    }

    /// The first and the last of its days
    pub fn days(self, now: Timestamp, zone: TimeZone) -> Option<(Date, Date)> {
        if let Period::Between(first, last) = self {
            return Some((first, last));
        }
        let from = self.from(now, zone.clone())?;
        let day = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
        Some((day(from), day(now)))
    }

    /// When it begins
    fn from(self, now: Timestamp, zone: TimeZone) -> Option<Timestamp> {
        match self {
            // By days, not from an instant
            Period::All | Period::Between(..) => None,
            Period::Year => {
                let year = now.to_zoned_datetime(zone).first_of_year().ok()?;
                Some(year.start_of_day().ok()?.timestamp())
            }
            Period::Days(days) => {
                let days = SignedDuration::from_hours(24 * i64::from(days));
                now.checked_sub(days).ok()
            }
        }
    }
}

/// Something flights are filtered by, several of which may be set
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facet {
    Tag,
    /// By serial
    Aircraft,
    /// By serial
    Battery,
    /// As `#rrggbb`
    Color,
    /// Who added them, by name
    Person,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    pub period: Period,
    pub tags: Vec<String>,
    pub aircraft: Vec<String>,
    pub batteries: Vec<String>,
    pub colors: Vec<String>,
    pub people: Vec<String>,
    /// Where they took off, as it was on the map
    pub area: Option<Area>,
    pub lacking: Vec<Lack>,
}

/// What a log may not tell, by which its flight is found to be completed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lack {
    Position,
    Date,
}

impl Lack {
    const ALL: [Lack; 2] = [Lack::Position, Lack::Date];

    fn name(self) -> &'static str {
        match self {
            Lack::Position => "Without position",
            Lack::Date => "Without date",
        }
    }

    pub fn is_of(self, row: &FlightRow) -> bool {
        match self {
            Lack::Position => row.takeoff.is_none(),
            Lack::Date => row.start.is_none(),
        }
    }
}

impl Filters {
    pub fn tagged(tag: String) -> Filters {
        Filters {
            tags: vec![tag],
            ..Filters::default()
        }
    }

    fn of(&self, facet: Facet) -> &Vec<String> {
        match facet {
            Facet::Tag => &self.tags,
            Facet::Aircraft => &self.aircraft,
            Facet::Battery => &self.batteries,
            Facet::Color => &self.colors,
            Facet::Person => &self.people,
        }
    }

    /// Without those of one kind: what the others leave to choose from
    pub fn without(&self, facet: Facet) -> Filters {
        let mut filters = self.clone();
        filters.of_mut(facet).clear();
        filters
    }

    fn of_mut(&mut self, facet: Facet) -> &mut Vec<String> {
        match facet {
            Facet::Tag => &mut self.tags,
            Facet::Aircraft => &mut self.aircraft,
            Facet::Battery => &mut self.batteries,
            Facet::Color => &mut self.colors,
            Facet::Person => &mut self.people,
        }
    }

    /// Sets a filter, or takes it off
    fn turn(&mut self, facet: Facet, value: &str) {
        let values = self.of_mut(facet);
        match values.iter().position(|one| one == value) {
            Some(at) => drop(values.remove(at)),
            None => values.push(value.to_owned()),
        }
    }

    fn turn_lack(&mut self, lack: Lack) {
        match self.lacking.contains(&lack) {
            true => self.lacking.retain(|one| *one != lack),
            false => self.lacking.push(lack),
        }
        // None of an area is without a position
        if self.lacking.contains(&Lack::Position) {
            self.area = None;
        }
    }

    pub fn count(&self) -> usize {
        let facets = [
            &self.tags,
            &self.aircraft,
            &self.batteries,
            &self.colors,
            &self.people,
        ];
        let values: usize = facets.iter().map(|values| values.len()).sum();
        let values = values + self.lacking.len();
        values + usize::from(self.period != Period::All) + usize::from(self.area.is_some())
    }

    pub fn query(&self, text: String) -> Query {
        Query {
            text,
            tags: self.tags.clone(),
            aircraft: self.aircraft.clone(),
            batteries: self.batteries.clone(),
            colors: self.colors.clone(),
            people: self.people.clone(),
            bounds: self.area,
            unplaced: self.lacking.contains(&Lack::Position),
            undated: self.lacking.contains(&Lack::Date),
            from: self.period.from(Timestamp::now(), TimeZone::system()),
            days: match self.period {
                Period::Between(first, last) => Some((first, last)),
                _ => None,
            },
            ..Query::default()
        }
    }
}

/// How many flights each choice would leave, with the filters of the other kinds
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub tags: Vec<(String, usize)>,
    pub aircraft: Vec<EquipmentTotal>,
    pub batteries: Vec<EquipmentTotal>,
    /// Of all the flights, whatever the filters
    pub people: Vec<(String, usize)>,
    /// In the order of [`Lack::ALL`], those listed as the other filters are now
    pub lacking: [usize; 2],
}

impl Counts {
    pub fn lacking(rows: &[FlightRow]) -> [usize; 2] {
        Lack::ALL.map(|lack| rows.iter().filter(|row| lack.is_of(row)).count())
    }

    fn of(&self, facet: Facet, value: &str) -> usize {
        let equipment = |all: &[EquipmentTotal]| {
            let one = all.iter().find(|one| one.serial.as_deref() == Some(value));
            one.map_or(0, |one| one.total.flights as usize)
        };
        match facet {
            Facet::Tag => {
                let tag = self.tags.iter().find(|(tag, _)| tag == value);
                tag.map_or(0, |(_, flights)| *flights)
            }
            Facet::Aircraft => equipment(&self.aircraft),
            Facet::Battery => equipment(&self.batteries),
            Facet::Person => {
                let person = self.people.iter().find(|(name, _)| name == value);
                person.map_or(0, |(_, flights)| *flights)
            }
            Facet::Color => 0,
        }
    }
}

/// What the flights are listed by, and how it is called
pub const SORTS: [(Sort, &str); 6] = [
    (Sort::Start, "Date"),
    (Sort::Added, "Date added"),
    (Sort::Name, "Name"),
    (Sort::AirTime, "Flight time"),
    (Sort::Distance, "Distance"),
    (Sort::MaxHeight, "Height"),
];

/// Lists the flights in another order; the same one asked again turns it over
pub fn sorts(shelf: &Rc<Shelf>) -> View {
    let (sort, shelf) = (shelf.sort, shelf.clone());
    let name = move || {
        let (by, _) = sort.get();
        let known = SORTS.iter().find(|(sort, _)| *sort == by);
        SharedString::from(known.map_or("", |(_, name)| name))
    };
    let on_phone = untracked(is_phone);
    let arrow = icons::icon_of(move || match sort.get().1 {
        true => icons::DOWN,
        false => icons::UP,
    });
    let button = view()
        .flex_row()
        .items_center()
        .gap(px(if on_phone { 6.0 } else { 3.0 }))
        .h(px(if on_phone { 36.0 } else { 24.0 }))
        .px(px(if on_phone { 12.0 } else { 8.0 }))
        .child(
            small(name)
                .text_color(INK)
                .when(on_phone, |t| t.text_size(px(15.0)).line_height(px(20.0))),
        )
        .child(
            arrow
                .size(px(if on_phone { 14.0 } else { 12.0 }))
                .text_color(look::ink_3()),
        );
    let dropped = menu_under(button, "Sort", false, move || {
        let (now, descending) = sort.get();
        let row = |&(by, name): &(Sort, &'static str)| {
            let shelf = shelf.clone();
            Row::choice(name, by == now, move || {
                let descending = match by == now {
                    true => !descending,
                    // From A to Z, but the latest and the longest first
                    false => by != Sort::Name,
                };
                shelf.sort_by(by, descending);
            })
        };
        SORTS.iter().map(row).collect()
    });
    // Under the button, whose own color is the one of the pointer
    dropped.rounded(px(look::RADIUS)).bg(CONTROL)
}

/// What a value of a filter is called
fn name_of(shelf: &Shelf, facet: Facet, value: &str) -> String {
    let kind = match facet {
        Facet::Tag | Facet::Person => return value.to_owned(),
        Facet::Color => {
            let known = COLORS.iter().find(|(color, _)| written(*color) == value);
            return known.map_or(value, |(_, name)| name).to_owned();
        }
        Facet::Aircraft => EquipmentKind::Aircraft,
        Facet::Battery => EquipmentKind::Battery,
    };
    let hidden = settings().hide_serials.get();
    let all = &shelf.equipment;
    let name = all.with(|all| called(all, kind, Some(value), None, hidden));
    name.unwrap_or_else(|| value.to_owned())
}

fn written(color: u32) -> String {
    format!("#{color:06x}")
}

fn turn(shelf: &Rc<Shelf>, facet: Facet, value: &str) {
    let mut filters = shelf.filters.get_untracked();
    filters.turn(facet, value);
    shelf.filter(filters);
}

/// Lists the flights of this one alone among its kind, or of all again
pub fn only(shelf: &Rc<Shelf>, facet: Facet, value: &str) {
    let now = shelf.filters.get_untracked();
    let mut filters = now.without(facet);
    if now.of(facet).as_slice() != [value] {
        filters.turn(facet, value);
    }
    shelf.filter(filters);
}

/// Lists the flights that lack something alone, or the others too again
pub fn turn_lack(shelf: &Rc<Shelf>, lack: Lack) {
    let mut filters = shelf.filters.get_untracked();
    filters.turn_lack(lack);
    shelf.filter(filters);
}

/// The button that drops the panel of the filters, with how many are set
pub fn button(shelf: &Rc<Shelf>) -> View {
    let filters = shelf.filters;
    let set = move || filters.with(Filters::count);
    let drawn = view()
        .size(px(if untracked(is_phone) { 40.0 } else { 30.0 }))
        .items_center()
        .justify_center()
        .child(
            icon(icons::FILTER)
                .size(px(16.0))
                .text_color(look::ink_2())
                .style_when(move || set() > 0, |s| s.text_color(ACCENT)),
        )
        .child(
            view()
                .absolute()
                .top(px(1.0))
                .right(px(0.0))
                .min_w(px(13.0))
                .h(px(13.0))
                .px(px(3.0))
                .items_center()
                .justify_center()
                .rounded(px(6.5))
                .bg(ACCENT)
                .style_when(move || set() == 0, |s| s.hidden())
                .child(
                    mono(move || SharedString::from(set().to_string()))
                        .text_size(px(9.0))
                        .line_height(px(13.0))
                        .text_color(rgb(0xffffff)),
                ),
        );
    let shelf = shelf.clone();
    if untracked(is_phone) {
        let open = signal(false);
        let button = drawn.rounded(px(look::RADIUS)).label("Filter");
        return sheet_of(button, open, "Filter", move || sheet(&shelf, open));
    }
    dropped(drawn, "Filter", Placement::Bottom, move || panel(&shelf))
}

/// All of it at the bottom of a phone, over the list: what it leaves is told by its button
fn sheet(shelf: &Rc<Shelf>, open: Signal<bool>) -> View {
    let found = shelf.found;
    let left = computed(move || found.with(|found| found.len()));
    let show = named_button("Show flights", true, move || open.set(false))
        .h(px(46.0))
        .rounded(px(10.0));
    let told = small(move || SharedString::from(count(left.get())));
    view()
        .flex_shrink_1()
        .min_h(px(0.0))
        .child(head(shelf))
        .child(scroll().flex_shrink_1().child(choices(shelf)))
        .child(
            view()
                .flex_none()
                .gap(px(8.0))
                .px(px(10.0))
                .pt(px(10.0))
                .child(told.self_center())
                .child(show),
        )
}

/// It stays while the filters are set, and the list changes beside it
fn panel(shelf: &Rc<Shelf>) -> View {
    view()
        .test_id("filters")
        .w(px(600.0))
        .child(head(shelf))
        .child(choices(shelf))
}

fn head(shelf: &Rc<Shelf>) -> View {
    let (filters, cleared) = (shelf.filters, shelf.clone());
    let on_phone = untracked(is_phone);
    let name = text("Filter").font_weight(FontWeight::SEMIBOLD);
    view()
        .flex_row()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(36.0))
        .pl(px(if on_phone { 10.0 } else { 14.0 }))
        .pr(px(8.0))
        .child(name.when(on_phone, |t| t.text_size(px(18.0)).line_height(px(24.0))))
        .child(
            link("Clear all", move || cleared.filter(Filters::default()))
                .style_when(move || filters.with(Filters::count) == 0, |s| s.hidden()),
        )
}

fn choices(shelf: &Rc<Shelf>) -> View {
    let filters = shelf.filters;
    let on_phone = untracked(is_phone);
    let tabs = Current::new();
    let periods = Period::ALL.map(|period| {
        let shelf = shelf.clone();
        let on = move || filters.with(|filters| filters.period == period);
        let pick = move || {
            let filters = shelf.filters.get_untracked();
            shelf.filter(Filters { period, ..filters });
        };
        let name = option(period.name(), on, pick)
            .h(px(if on_phone { 40.0 } else { 26.0 }))
            .px(px(9.0))
            // All of them in the width of a phone
            .when(on_phone, |v| v.px(px(7.0)).text_size(px(15.0)))
            .hover(|s| s.bg(look::hover_unless(on)));
        let name = view().child(name);
        tabs.tab(name, on)
    });
    let current = tabs.mark().top_0().bottom_0();
    let current = current.rounded(px(look::RADIUS)).bg(look::on());
    let colors = COLORS.map(|(color, name)| {
        let (shelf, value) = (shelf.clone(), written(color));
        let of = value.clone();
        let on = move || filters.with(|filters| filters.colors.contains(&of));
        toggle()
            .pressed(on)
            .pressed_style(|s| s.border_color(INK))
            .on_change(move |_: &bool| turn(&shelf, Facet::Color, &value))
            .accessibility_label(name)
            .cursor_pointer()
            .focus_visible(look::ring)
            .size(px(if on_phone { 40.0 } else { 24.0 }))
            .items_center()
            .justify_center()
            .rounded(px(20.0))
            .border_1()
            .border_color(rgb(0x000000).to_hsla().opacity(0.0))
            .hover(|s| s.bg(look::on()))
            .tooltip(hint(name))
            .child(
                dot(color)
                    .size(px(if on_phone { 22.0 } else { 14.0 }))
                    .rounded(px(11.0)),
            )
    });
    let when = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .px(px(8.0))
        .pb(px(10.0))
        .child(
            radio_group()
                .axis(Axis::Horizontal)
                .accessibility_label("Period")
                .flex_row()
                .child(current)
                .children(periods),
        )
        .child(
            toggle_group()
                .axis(Some(Axis::Horizontal))
                .flex_row()
                .gap(px(2.0))
                .pr(px(4.0))
                .children(colors),
        );
    // Each search tells them again, most often the same
    let (tags, equipment, people) = (shelf.tags, shelf.equipment, shelf.people);
    let (tags, equipment) = (
        computed(move || tags.get()),
        computed(move || equipment.get()),
    );
    let people = computed(move || {
        let names = people.with(|people| people.iter().map(|one| one.name.clone()).collect());
        // One's own flights only aren't told apart
        Some(names).filter(|names: &Vec<String>| names.len() > 1)
    });
    let of = shelf.clone();
    view()
        .child(when)
        .child(
            view()
                .when(!on_phone, |v| v.flex_row().gap(px(6.0)).px(px(6.0)))
                .pb(px(8.0))
                .children(Lack::ALL.into_iter().enumerate().map(|(at, lack)| {
                    let on = move || filters.with(|filters| filters.lacking.contains(&lack));
                    let shelf = shelf.clone();
                    let counts = shelf.counts;
                    let flights = move || counts.with(|counts| counts.lacking[at]);
                    let turn = move || turn_lack(&shelf, lack);
                    let ticked = chosen(lack.name().to_owned(), on, flights, turn);
                    view().when(!on_phone, |v| v.w(px(190.0))).child(ticked)
                })),
        )
        .child(look::rule())
        .child(dynamic(move || {
            tags.with(|tags| equipment.with(|all| columns(&of, tags, all, people.get())))
        }))
}

/// The tags, the aircraft, the batteries and the people there are, side by side
fn columns(
    shelf: &Rc<Shelf>,
    tags: &[TagCount],
    equipment: &[Equipment],
    people: Option<Vec<String>>,
) -> View {
    let tags: Vec<_> = tags.iter().map(|counted| counted.tag.clone()).collect();
    let serials = |kind| {
        let some = equipment
            .iter()
            .filter(|one| one.kind == kind && one.flights > 0);
        some.map(|one| one.serial.clone()).collect::<Vec<_>>()
    };
    let people = people.map(|names| ("Added by", Facet::Person, names));
    let columns = [
        ("Tags", Facet::Tag, tags),
        (
            "Aircraft",
            Facet::Aircraft,
            serials(EquipmentKind::Aircraft),
        ),
        ("Batteries", Facet::Battery, serials(EquipmentKind::Battery)),
    ];
    let columns = columns.into_iter().chain(people);
    if untracked(is_phone) {
        // One under the other, without those there is nothing to choose in
        let there = columns.filter(|(_, _, values)| !values.is_empty());
        return view().children(there.map(|(name, facet, values)| {
            let values = values.into_iter();
            view()
                .child(heading(shelf, name, facet))
                .children(values.map(|value| choice(shelf, facet, value)))
        }));
    }
    let columns = columns.enumerate();
    view()
        .flex_row()
        .children(columns.map(|(at, (name, facet, values))| {
            // The others can't be told from one another
            let none = match facet {
                Facet::Tag => "No tags yet",
                _ => "No serial numbers found",
            };
            let column = view().flex_1().min_w(px(0.0)).border_color(line());
            let column = match at {
                0 => column,
                _ => column.border_l_1(),
            };
            column.child(heading(shelf, name, facet)).child(
                scroll().max_h(px(300.0)).child(
                    view().px(px(6.0)).pb(px(8.0)).children(match values.len() {
                        0 => vec![
                            small(none)
                                .px(px(8.0))
                                .text_color(look::ink_3())
                                .into_element(),
                        ],
                        _ => values
                            .into_iter()
                            .map(|value| choice(shelf, facet, value).into_element())
                            .collect(),
                    }),
                ),
            )
        }))
}

fn heading(shelf: &Rc<Shelf>, name: &'static str, facet: Facet) -> View {
    let (filters, shelf) = (shelf.filters, shelf.clone());
    let none = move || filters.with(|filters| filters.of(facet).is_empty());
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(32.0))
        .pl(px(if untracked(is_phone) { 10.0 } else { 14.0 }))
        .pr(px(6.0))
        .child(small(name).text_color(look::ink_3()))
        .child(
            link("Clear", move || {
                shelf.filter(shelf.filters.get_untracked().without(facet));
            })
            .style_when(none, |s| s.hidden()),
        )
}

fn choice(shelf: &Rc<Shelf>, facet: Facet, value: String) -> CheckboxElement {
    let (filters, counts) = (shelf.filters, shelf.counts);
    let name = name_of(shelf, facet, &value);
    let (of, counted) = (value.clone(), value.clone());
    let on = computed(move || filters.with(|filters| filters.of(facet).contains(&of)));
    let flights = computed(move || counts.with(|counts| counts.of(facet, &counted)));
    let shelf = shelf.clone();
    let turn = move || turn(&shelf, facet, &value);
    chosen(name, move || on.get(), move || flights.get(), turn)
}

/// A choice with how many flights it leaves, or its check
fn chosen(
    name: String,
    on: impl Fn() -> bool + Copy + 'static,
    flights: impl Fn() -> usize + Copy + 'static,
    turn: impl Fn() + 'static,
) -> CheckboxElement {
    let drawn = view().child(text(name.clone()).number_of_lines(1u32).style_when(
        move || flights() == 0 && !on(),
        |s| s.text_color(look::ink_3()),
    ));
    let mark = dynamic(move || match on() {
        true => check(true).into_element(),
        false => mono(flights().to_string())
            .text_color(look::ink_3())
            .into_element(),
    });
    let on_phone = untracked(is_phone);
    ticked(name, on, turn, drawn, mark)
        .h(px(if on_phone { 44.0 } else { 26.0 }))
        .px(px(if on_phone { 10.0 } else { 8.0 }))
        .gap(px(8.0))
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .style_when(on, |s| s.bg(look::picked()))
}

fn link(name: &'static str, act: impl Fn() + 'static) -> View {
    view()
        .h(px(if untracked(is_phone) { 36.0 } else { 22.0 }))
        .px(px(6.0))
        .justify_center()
        .rounded(px(look::RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label(name)
        .on_click(act)
        .child(small(name))
}

/// The filters set, under the search
pub fn chips(shelf: &Rc<Shelf>) -> AnyElement {
    let shelf = shelf.clone();
    dynamic(move || {
        let filters = shelf.filters.get();
        let count = filters.count();
        if count == 0 {
            return None;
        }
        let mut chips = Vec::with_capacity(count);
        if filters.period != Period::All {
            let name = match filters.period {
                Period::Days(days) => format!("Last {days} days"),
                period => period.name(),
            };
            let (shelf, period) = (shelf.clone(), Period::All);
            chips.push(chip(name, None, move || {
                let filters = shelf.filters.get_untracked();
                shelf.filter(Filters { period, ..filters });
            }));
        }
        for facet in [
            Facet::Color,
            Facet::Tag,
            Facet::Aircraft,
            Facet::Battery,
            Facet::Person,
        ] {
            for value in filters.of(facet) {
                let color = match facet {
                    Facet::Color => u32::from_str_radix(value.trim_start_matches('#'), 16).ok(),
                    _ => None,
                };
                let (name, of, value) =
                    (name_of(&shelf, facet, value), shelf.clone(), value.clone());
                chips.push(chip(name, color, move || turn(&of, facet, &value)));
            }
        }
        if filters.area.is_some() {
            let of = shelf.clone();
            chips.push(chip("In this area".to_owned(), None, move || {
                let filters = of.filters.get_untracked();
                of.filter(Filters {
                    area: None,
                    ..filters
                });
            }));
        }
        for &lack in &filters.lacking {
            let of = shelf.clone();
            chips.push(chip(lack.name().to_owned(), None, move || {
                turn_lack(&of, lack);
            }));
        }
        let cleared = shelf.clone();
        Some(
            view()
                .test_id("chips")
                .flex_row()
                .flex_wrap()
                .flex_none()
                .items_center()
                .gap(px(5.0))
                .px(px(10.0))
                .pt(px(8.0))
                .children(chips)
                .children(
                    (count > 1)
                        .then(|| link("Clear all", move || cleared.filter(Filters::default()))),
                ),
        )
    })
    .into_element()
}

fn chip(name: String, color: Option<u32>, off: impl Fn() + 'static) -> View {
    look::chip()
        .max_w_full()
        .pr(px(5.0))
        .bg(look::tag())
        .hover(|s| s.bg(ACCENT.opacity(0.34)))
        .label(format!("Remove the filter {name}"))
        .on_click(off)
        .children(color.map(dot))
        .child(small(name).flex_shrink_1().text_color(TAG))
        .child(
            icon(icons::CLOSE)
                .size(px(12.0))
                .flex_none()
                .text_color(TAG),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_begins_where_it_says() {
        let now: Timestamp = "2026-12-29T10:00:00Z".parse().unwrap();
        let from = |period: Period, zone| period.from(now, zone).map(|from| from.to_string());
        assert_eq!(from(Period::All, TimeZone::UTC), None);
        let week = from(Period::Days(7), TimeZone::UTC).unwrap();
        assert_eq!(week, "2026-12-22T10:00:00Z");
        // Of the year there
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        assert_eq!(from(Period::Year, zone).unwrap(), "2025-12-31T22:00:00Z");
    }

    #[test]
    fn a_whole_month_or_year_has_its_name() {
        let of = |first: &str, last: &str| named(first.parse().unwrap(), last.parse().unwrap());
        assert_eq!(of("2024-01-01", "2024-12-31"), "2024");
        assert_eq!(of("2024-02-01", "2024-02-29"), "February 2024");
        assert_eq!(of("2024-02-10", "2024-02-10"), "10 Feb 2024");
        assert_eq!(of("2024-02-10", "2024-02-16"), "10 to 16 Feb 2024");
        assert_eq!(of("2024-02-26", "2024-03-03"), "26 Feb to 3 Mar 2024");
        assert_eq!(of("2023-12-30", "2024-01-02"), "30 Dec 2023 to 2 Jan 2024");
    }

    #[test]
    fn a_filter_is_set_then_taken_off() {
        let mut filters = Filters::tagged("sea".to_owned());
        filters.turn(Facet::Battery, "B1");
        filters.period = Period::Year;
        assert_eq!(filters.count(), 3);
        assert!(filters.without(Facet::Tag).tags.is_empty());
        filters.turn(Facet::Battery, "B1");
        filters.turn(Facet::Tag, "sea");
        assert_eq!(filters.count(), 1);
        filters.area = Some(Area::WORLD);
        assert_eq!(filters.count(), 2);
        assert_eq!(filters.query(String::new()).bounds, filters.area);
        // None in the area is without a position
        filters.turn_lack(Lack::Position);
        assert_eq!((filters.count(), filters.area), (2, None));
        assert!(filters.query(String::new()).unplaced);
        filters.turn_lack(Lack::Position);
        assert_eq!(filters.count(), 1);
    }
}
