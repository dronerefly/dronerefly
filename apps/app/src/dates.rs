//! The date of a flight whose log tells none: typed, or picked in a calendar.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::{Datelike, NaiveDate};
use dronerefly_library::{Edit, Fields, FlightState};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use nsh_base::{
    CalendarElement, CalendarEntry, CalendarItemKind, Date as Picked, Matcher, YearRange, calendar,
};
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::info::Told;
use crate::look::{self, ERROR, INK, MONO, RADIUS, SUNKEN, rule, small};
use crate::shelf::Change;

/// As it is typed, in the time of the clocks here
pub const FORMAT: &str = "%Y-%m-%d %H:%M";
const DAY: &str = "%Y-%m-%d";
const DAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
/// Before the first drones that logged
const FIRST_YEAR: i32 = 2005;
const CELL: f32 = 30.0;
const ROW: f32 = 26.0;
/// Of the card, with its padding and its border
const WIDTH: f32 = 7.0 * CELL + 26.0;
/// A little more than the card takes
const HEIGHT: f32 = 340.0;

/// Where the card goes from a point of the window, to stay in it
pub fn side(at: Point<Points>) -> (Placement, Align) {
    let room = window();
    let placement = match at.y.0 + HEIGHT > room.height.0 && at.y.0 > HEIGHT {
        true => Placement::Top,
        false => Placement::Bottom,
    };
    let align = match at.x.0 + WIDTH > room.width.0 {
        true => Align::End,
        false => Align::Start,
    };
    (placement, align)
}

/// Its log tells no date, so that the user may write one, or change theirs. One still encrypted
/// may tell it once it is read.
pub fn is_open(entry: &Entry) -> bool {
    let row = &entry.row;
    row.state != FlightState::Waiting && (row.start.is_none() || row.own_start)
}

/// The date typed, as a library takes it. A day alone is enough.
fn read(text: &str, zone: &TimeZone, now: Timestamp) -> Option<String> {
    let at = DateTime::strptime(FORMAT, text).ok();
    let day = || {
        Some(
            Date::strptime(DAY, text)
                .ok()?
                .to_datetime(Time::midnight()),
        )
    };
    let at = at.or_else(day)?.to_zoned_datetime(zone.clone()).ok()?;
    // A flight was flown
    (at.timestamp() <= now).then(|| at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
}

/// What to write in the library, an empty text to have no date again; none when it is none
fn written(typed: &str) -> Option<String> {
    match typed.trim() {
        "" => Some(String::new()),
        typed => read(typed, &TimeZone::system(), Timestamp::now()),
    }
}

/// The day typed so far
fn day_of(typed: &str) -> Option<Date> {
    Date::strptime(DAY, typed.split_whitespace().next()?).ok()
}

/// The same with another day: its time stays
fn with_day(typed: &str, day: Date) -> String {
    let day = day.strftime(DAY);
    match typed.split_whitespace().nth(1) {
        Some(time) => format!("{day} {time}"),
        None => format!("{day} "),
    }
}

/// The date of a flight, over the window: kept when it is left, but by escape
pub fn card(tabs: &Rc<Tabs>, told: Told, open: Signal<bool>) -> View {
    let Some(entry) = told.get_untracked().map(|(entry, _)| entry) else {
        return view();
    };
    let was = entry.start(FORMAT).unwrap_or_default();
    let typed = signal(was.clone());
    let wrong = signal(false);
    // Apart from the field, whose signal goes with it
    let last = Rc::new(RefCell::new(was.clone()));
    let dropped = Rc::new(Cell::new(false));
    let write = {
        let last = last.clone();
        move |text: String| {
            last.borrow_mut().clone_from(&text);
            batch(|| {
                typed.set(text);
                wrong.set(false);
            });
        }
    };
    let (kept, left, own, tabs) = (last.clone(), dropped.clone(), was.clone(), tabs.clone());
    let of = [entry.clone()];
    cleanup(move || {
        let now = kept.borrow();
        if left.get() || now.trim() == own {
            return;
        }
        if let Some(start) = written(&now) {
            let set = Fields {
                start: Some(start),
                ..Fields::default()
            };
            let edit = Edit {
                set,
                ..Edit::default()
            };
            tabs.change(&of, Change::Edit(edit));
        }
    });
    let save = Rc::new(move || match written(&last.borrow()) {
        Some(_) => open.set(false),
        None => wrong.set(true),
    });
    let escape = Rc::new(move || {
        dropped.set(true);
        open.set(false);
    });
    let (escaped, entered) = (escape.clone(), save.clone());
    on_key("escape", move |_| escaped());
    // Not to the flight picked in the list
    on_key("enter", move |_| entered());
    let (entered, typing, picking) = (save.clone(), write.clone(), write.clone());
    let field = element_ref();
    let typed_in = input()
        .element_ref(&field)
        .value(move || typed.get())
        .on_change(move |text: &str| typing(text.to_owned()))
        .on_submit(move |_: &str| entered())
        // The field has the key for itself
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                escape();
            }
        })
        .submit_behavior(SubmitBehavior::Submit)
        .auto_focus(true)
        .placeholder("2024-04-13 16:03")
        .placeholder_color(move || color(look::ink_3()))
        .test_id("date")
        .h(px(30.0))
        .px(px(9.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(MONO)
        .text_size(px(13.0))
        .text_color(INK);
    let pick = move |day: Date| {
        picking(typed.with_untracked(|typed| with_day(typed, day)));
        // To go on with the time
        field.focus();
    };
    let removes = !was.is_empty();
    let foot = view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .children(removes.then(|| {
            button("Remove", false, move || {
                write(String::new());
                open.set(false);
            })
        }))
        .child(button("Save", true, move || save()));
    view()
        .test_id("dating")
        .w(px(WIDTH))
        .p(px(12.0))
        .gap(px(8.0))
        .child(typed_in)
        .child(when(wrong, || {
            small("Enter a past date, such as 2024-04-13 16:03 or 2024-04-13")
                .number_of_lines(2u32)
                .text_color(ERROR)
        }))
        .child(days(typed, pick))
        .child(rule())
        .child(foot)
}

/// The days of the month of the date typed, else of today's; its month and its year are picked too
fn days(typed: Signal<String>, pick: impl Fn(Date) + 'static) -> CalendarElement {
    let today = ZonedDateTime::now().date();
    let day = computed(move || typed.with(|typed| day_of(typed)));
    calendar()
        .value(move || Picked::Single(day.get().and_then(theirs)))
        .on_change(move |picked: &Picked| {
            if let Picked::Single(Some(day)) = picked
                && let Some(day) = ours(*day)
            {
                pick(day);
            }
        })
        .first_day_of_week(1u32)
        // The days to come have no flights
        .disabled_matcher(Some(Matcher::interval(None, theirs(today))))
        .year_range(Some(YearRange::new(
            FIRST_YEAR,
            i32::from(today.year()) + 1,
        )))
        .previous_accessibility_label("Before")
        .next_accessibility_label("After")
        .header_style(|s| s.flex_row().items_center())
        // As high for each month, for nothing to move under the pointer
        .body_style(|s| s.h(px(20.0 + 6.0 * ROW)).mt(px(4.0)))
        .row_style(|s| s.flex_row())
        .item_class(ITEM)
        .render_item(drawn)
}

/// The looks of what is in the calendar, by its state
const ITEM: &str = "rounded-[3px] text-[#16181d] dark:text-[#eceef1] \
                    selected:bg-[#2f8cff] selected:text-white dark:selected:text-white \
                    disabled:opacity-40 data-outside:opacity-40 \
                    focus-visible:border focus-visible:border-[#2f8cff]";

fn drawn(entry: &CalendarEntry) -> View {
    let said = |said: String| text(said).text_size(px(12.0));
    let named = |format: &str| {
        let month = Date::new(2000, entry.month.max(1) as i8, 1).unwrap_or_default();
        month.strftime(format).to_string()
    };
    let pressed = |width: f32, height: f32| {
        view()
            .w(px(width))
            .h(px(height))
            .items_center()
            .justify_center()
            .rounded(px(RADIUS))
            .cursor_pointer()
            .hover(|s| s.bg(look::hover()))
    };
    let turned = |path| pressed(24.0, 24.0).child(icon(path).size(px(16.0)));
    let title = |said: String| {
        let said = text(said).font_weight(FontWeight::SEMIBOLD);
        pressed(0.0, 24.0).w(auto()).px(px(6.0)).child(said)
    };
    let row = 7.0 * CELL;
    match entry.kind {
        CalendarItemKind::Previous => turned(icons::LEFT),
        CalendarItemKind::Next => turned(icons::RIGHT),
        CalendarItemKind::MonthToggle => title(named("%B")),
        CalendarItemKind::YearToggle => title(entry.value.to_string()),
        CalendarItemKind::Weekday => view()
            .w(px(CELL))
            .h(px(20.0))
            .items_center()
            .justify_center()
            .child(small(DAYS[entry.value as usize % 7])),
        CalendarItemKind::Day => {
            let day = said(entry.value.to_string());
            pressed(CELL, ROW)
                .when(entry.today, |v| v.border_1().border_color(look::line()))
                .child(day)
        }
        CalendarItemKind::Month => {
            let month = Date::new(2000, entry.value as i8, 1).unwrap_or_default();
            pressed(row / 3.0, 40.0).child(said(month.strftime("%B").to_string()))
        }
        CalendarItemKind::Year => pressed(row / 5.0, 40.0).child(said(entry.value.to_string())),
    }
}

/// A day as the calendar has it
fn theirs(day: Date) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(day.year().into(), day.month() as u32, day.day() as u32)
}

fn ours(day: NaiveDate) -> Option<Date> {
    Date::new(day.year() as i16, day.month() as i8, day.day() as i8).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_typed_is_read_in_the_time_here() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let now: Timestamp = "2024-04-13T15:00:00Z".parse().unwrap();
        let read = |text: &str| read(text, &zone, now);
        let at = |text: &str| Some(text.to_owned());
        assert_eq!(read("2024-04-13 16:03"), at("2024-04-13T16:03:00+02:00"));
        assert_eq!(read("2024-04-13"), at("2024-04-13T00:00:00+02:00"));
        for wrong in ["2024-04-13 17:30", "2024-04-31", "yesterday", "13/04/2024"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_day_picked_leaves_the_time() {
        let day = Date::constant(2024, 4, 13);
        assert_eq!(with_day("2023-01-02 16:03", day), "2024-04-13 16:03");
        assert_eq!(with_day("", day), "2024-04-13 ");
        assert_eq!(day_of("2024-04-13 1"), Some(day));
        assert_eq!(day_of("2024-04"), None);
    }
}
