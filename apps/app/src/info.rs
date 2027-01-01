//! What the user writes about a flight: its color, its tags, its note and the names of what flew.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library::{Edit, EquipmentKind, Fields, FlightRow, Form, TagEdit, Was};
use nsh_base::{CommandEntry, CommandItem, command};
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::dates;
use crate::equipment;
use crate::export;
use crate::filter::Filters;
use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::in_place::in_place;
use crate::look::{self, ACCENT_INK, Clicked, FONT, INK, RADIUS, SUNKEN, line, rule, small};
use crate::menu::{check, check_some, floating, panel_of};
use crate::panels::details::titled;
use crate::phone::is_phone;
use crate::preferences::weight;
use crate::selection::Chosen;
use crate::settings::settings;
use crate::shelf::{Change, Shelf};

/// A note is kept once nothing was typed for that long, or when it is left
const PAUSE: Duration = Duration::from_millis(800);
/// A tag to choose
const ROW: &str = "flex-row items-center h-[28px] mx-[6px] px-[6px] rounded-[6px] cursor-pointer \
                   focus:bg-black/[0.07] dark:focus:bg-white/[0.1]";

/// The colors to tell flights apart
pub const COLORS: [(u32, &str); 5] = [
    (0xe5484d, "Red"),
    (0xf5a524, "Orange"),
    (0x30a46c, "Green"),
    (0x3e63dd, "Blue"),
    (0x8e4ec6, "Purple"),
];

/// The color of a flight as it is drawn
pub fn color_of(entry: &Entry) -> Option<u32> {
    let color = entry.row.color.as_deref()?.strip_prefix('#')?;
    u32::from_str_radix(color, 16).ok()
}

pub fn dot(color: u32) -> View {
    view()
        .size(px(8.0))
        .flex_none()
        .rounded(px(4.0))
        .bg(rgb(color))
}

/// The flight told about, as it is now, and whether it is one of the library
pub type Told = Memo<Option<(Rc<Entry>, bool)>>;

pub fn told(tabs: &Tabs, which: impl Fn() -> Option<usize> + 'static) -> Told {
    let (open, rows) = (tabs.open, tabs.shelf.rows);
    computed(move || {
        let id = which()?;
        if let Some(entry) = rows.with(|rows| rows.get(&id).cloned()) {
            return Some((entry, true));
        }
        // Of another library, still in its tab
        open.with(|open| {
            let tab = open.iter().find(|tab| tab.entry.id == id)?;
            Some((tab.entry.clone(), false))
        })
    })
}

/// The note of a flight, over the window
pub fn note_card(tabs: &Rc<Tabs>, told: Told, open: Signal<bool>) -> View {
    // Made again for another flight, not for each change of this one, which is typed here
    let which = computed(move || told.with(|told| Some(told.as_ref()?.0.id)));
    on_key("escape", move |_| open.set(false));
    let tabs = tabs.clone();
    view()
        .test_id("info")
        .w(px(300.0))
        .p(px(8.0))
        .child(dynamic(move || {
            which.get()?;
            let entry = entry_of(told)?;
            let left = move |_: String, escaped: bool| {
                if escaped {
                    open.set(false);
                }
            };
            Some(untracked(|| note(&tabs, &entry, told, left)))
        }))
}

/// What the library adds to the details of an open flight, each in the section it is about
pub enum Own {
    /// A section of its own, as the note
    Tags,
    Note,
    /// The name of an aircraft or a battery, by its serial, and the one the log has
    Name(EquipmentKind, Option<String>, Option<String>),
    File,
    /// When it was, if its log tells nothing
    Start,
}

pub type Written = Rc<dyn Fn(Own) -> View>;

pub fn written(tabs: &Rc<Tabs>, id: usize) -> Written {
    let told = told(tabs, move || Some(id));
    let is_ours = move || told.with(|told| told.as_ref().is_some_and(|(_, ours)| *ours));
    let may = |may: fn(&Shelf, &FlightRow) -> bool| {
        let shelf = tabs.shelf.clone();
        computed(move || {
            told.with(|told| {
                let ours = told.as_ref().filter(|(_, ours)| *ours);
                // A phone only reads
                !is_phone() && ours.is_some_and(|(entry, _)| may(&shelf, &entry.row))
            })
        })
    };
    let (edits, dates) = (may(Shelf::edits), may(Shelf::dates));
    let shelf = tabs.shelf.clone();
    let names = computed(move || !is_phone() && is_ours() && shelf.names());
    let equipment = tabs.shelf.equipment;
    // The same after another look at the library: a name may be typed
    let all = computed(move || equipment.get());
    let tabs = tabs.clone();
    Rc::new(move |own| {
        let tabs = tabs.clone();
        match own {
            Own::Tags => {
                let given = move || told.with(|told| Some(told.as_ref()?.0.row.tags.is_empty()));
                let shown = computed(move || edits.get() || given() == Some(false));
                view().child(when(shown, move || {
                    let tags = tags(&tabs, told, edits.get()).pt(px(4.0));
                    titled(icons::TAG, "Tags", None).child(tags)
                }))
            }
            Own::Note => noted(&tabs, told, edits),
            Own::Name(kind, serial, logged) => view().child(dynamic(move || {
                let entry = entry_of(told)?;
                let serial = serial.as_ref().filter(|serial| has(&entry, kind, serial));
                let own = all.with(|all| equipment::find(all, kind, serial?)?.name.clone());
                let shown = own.clone().or(logged.clone());
                let value = match serial.filter(|_| names.get()) {
                    Some(serial) => {
                        nameable(&tabs, &entry, kind, serial, shown, own.unwrap_or_default())
                    }
                    None => known(shown?).into_element(),
                };
                let line = fact("Name", value).py(px(3.0)).min_h(px(28.0));
                Some(view().child(line).child(rule()))
            })),
            Own::File => file(&tabs, told),
            Own::Start => view().child(dynamic(move || {
                let entry = told.with(|told| Some(told.as_ref()?.0.clone()))?;
                let start = entry.start(dates::FORMAT);
                if !dates::is_open(&entry) || (start.is_none() && !dates.get()) {
                    return None;
                }
                let value = match dates.get() {
                    true => {
                        let (acts, id) = (tabs.acts, entry.id);
                        changeable("Set the date", start, "Add date")
                            .on_click(move |press: &PressEvent| acts.date(id, press.page_position))
                            .into_element()
                    }
                    false => known(start?).into_element(),
                };
                let line = fact("Start", value).py(px(3.0)).min_h(px(28.0));
                Some(view().child(line).child(rule()))
            })),
        }
    })
}

/// The file of the flight, its size, and the size of ours
fn file(tabs: &Rc<Tabs>, told: Told) -> View {
    // A library has it only of the flights added from it: else it is made to be weighed
    let made = signal(None::<u64>);
    let open = tabs.open;
    let no_images = settings().no_images;
    let people = tabs.shelf.people;
    effect(move || {
        no_images.get();
        let Some(entry) = entry_of(told).filter(|entry| size_of(entry, Form::Refly).is_none())
        else {
            return;
        };
        let flight = open.with_untracked(|open| {
            let tab = open.iter().find(|tab| tab.entry.id == entry.id)?;
            Some(tab.player.flight.clone())
        });
        spawn(async move {
            if let Some(flight) = flight {
                made.set(export::refly_size(&entry, flight).await);
            }
        });
    });
    view().child(dynamic(move || {
        let entry = told.with(|told| Some(told.as_ref()?.0.clone()))?;
        let name = entry.row.files.first().and_then(|file| file.name.clone());
        let original = size_of(&entry, Form::Log);
        let refly = size_of(&entry, Form::Refly).or(made.get());
        let gain = refly.zip(original);
        let gain = gain.and_then(|(refly, original)| self::gain(refly, original));
        // Where several people add flights
        let by = entry.row.added_by.clone();
        let by = by.filter(|_| people.with(|people| !people.is_empty()));
        let lines = [
            ("Added by", by),
            ("File", name),
            ("Original size", original.map(weight)),
            ("Refly size", refly.map(weight)),
            ("Refly gain", gain.map(|gain| format!("{gain}%"))),
        ];
        let lines = lines.into_iter();
        let lines = lines.filter_map(|(name, value)| Some((name, value?)));
        Some(view().children(lines.map(|(name, value)| {
            let line = fact(name, known(value)).py(px(3.0)).min_h(px(28.0));
            view().child(rule()).child(line)
        })))
    }))
}

/// What our file saves of the original, in percent, when it does
fn gain(refly: u64, original: u64) -> Option<u64> {
    let saved = original.checked_sub(refly)? * 100;
    saved.checked_div(original).filter(|gain| *gain > 0)
}

fn size_of(entry: &Entry, form: Form) -> Option<u64> {
    let mut files = entry.row.files.iter();
    files.find(|file| file.form == form)?.size
}

/// Whether the library knows this flight by this serial, which it names for all its flights
pub fn has(entry: &Entry, kind: EquipmentKind, serial: &String) -> bool {
    match kind {
        EquipmentKind::Aircraft => entry.row.aircraft.serial.as_ref() == Some(serial),
        EquipmentKind::Battery => {
            let mut batteries = entry.row.batteries.iter();
            batteries.any(|battery| battery.serial.as_ref() == Some(serial))
        }
    }
}

/// The note as it is read, which a press lets the user change
fn noted(tabs: &Rc<Tabs>, told: Told, edits: Memo<bool>) -> View {
    let typing = signal(false);
    let kept = computed(move || told.with(|told| told.as_ref()?.0.row.notes.clone()));
    // What was just typed, until it is kept
    let latest = signal(None::<String>);
    effect(move || {
        kept.get();
        latest.set(None);
    });
    let says = computed(move || {
        let says = latest.get().or(kept.get());
        says.filter(|says| !says.trim().is_empty())
    });
    let tabs = tabs.clone();
    view().child(dynamic(move || {
        let edits = edits.get();
        if edits && typing.get() {
            let entry = untracked(|| entry_of(told))?;
            let left = move |now: String, _: bool| {
                latest.set(Some(now));
                typing.set(false);
            };
            let field = untracked(|| note(&tabs, &entry, told, left));
            return Some(titled(icons::NOTE, "Note", None).child(field.mt(px(4.0))));
        }
        let says = says.get();
        if !edits && says.is_none() {
            return None;
        }
        let aside = edits.then(|| {
            let add = says
                .is_none()
                .then(|| text("Add note").text_color(look::ink_3()));
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(add)
                .child(pencil())
        });
        let content = titled(icons::NOTE, "Note", aside)
            .children(says.map(|says| text(says).line_height(px(18.0)).pt(px(2.0))));
        Some(match edits {
            true => content
                .hover(|s| s.bg(look::hover()))
                .label("Edit note")
                .on_click(move || typing.set(true)),
            false => content,
        })
    }))
}

/// Beside what a press lets the user change
pub fn pencil() -> Svg {
    icon(icons::PENCIL)
        .size(px(13.0))
        .flex_none()
        .text_color(ACCENT_INK)
}

/// The value of a line that a press lets the user change, or what it asks for without one
fn changeable(label: &'static str, shown: Option<String>, asks: &'static str) -> View {
    view()
        .flex_1()
        .min_w(px(0.0))
        .mr(px(-6.0))
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label(label)
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .child(match shown {
            Some(shown) => text(shown).flex_shrink_1().number_of_lines(1u32),
            None => text(asks).text_color(look::ink_3()),
        })
        .child(pencil())
}

fn entry_of(told: Told) -> Option<Rc<Entry>> {
    told.get_untracked().map(|(entry, _)| entry)
}

fn entries_of(told: Told) -> Vec<Rc<Entry>> {
    entry_of(told).into_iter().collect()
}

/// The color they all have, if they do
pub fn color_in_common(of: &[Rc<Entry>]) -> Option<u32> {
    let first = color_of(of.first()?)?;
    of.iter()
        .all(|entry| color_of(entry) == Some(first))
        .then_some(first)
}

/// The colors to choose from. The one they have now has a cross, and a press on it takes it off.
pub fn colors(
    now: impl Fn() -> Option<u32> + Clone + 'static,
    pick: Rc<dyn Fn(Option<u32>)>,
) -> View {
    // One given elsewhere is taken off here too
    let other = untracked(&now).filter(|now| COLORS.iter().all(|(color, _)| color != now));
    let all = COLORS
        .into_iter()
        .chain(other.map(|color| (color, "Color")));
    let buttons = all.map(|(color, name)| {
        let (pick, now) = (pick.clone(), now.clone());
        let given = computed(move || now() == Some(color));
        view()
            .size(px(24.0))
            .items_center()
            .justify_center()
            .rounded(px(12.0))
            .hover(|s| s.bg(look::on()))
            .label(move || match given.get() {
                true => SharedString::from(format!("Remove {name}")),
                false => SharedString::from(name),
            })
            .on_click(move || pick((!given.get_untracked()).then_some(color)))
            .child(
                view()
                    .size(px(14.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0))
                    .bg(rgb(color))
                    .style_when(move || given.get(), |s| s.size(px(20.0)))
                    .child(
                        icon(icons::CLOSE)
                            .size(px(14.0))
                            .text_color(look::ON_ACCENT)
                            .style_when(move || !given.get(), |s| s.hidden()),
                    ),
            )
    });
    view()
        .flex_row()
        .gap(px(4.0))
        .children(buttons.collect::<Vec<_>>())
}

/// Gives flights a color, or takes it off
pub fn paint(tabs: &Rc<Tabs>, entries: &[Rc<Entry>], color: Option<u32>) {
    let color = color.map_or(String::new(), |color| format!("#{color:06x}"));
    let set = Fields {
        color: Some(color),
        ..Fields::default()
    };
    edit(tabs, entries, set, TagEdit::default());
}

fn edit(tabs: &Rc<Tabs>, entries: &[Rc<Entry>], set: Fields, tags: TagEdit) {
    let edit = Edit {
        set,
        tags,
        ..Edit::default()
    };
    tabs.change(entries, Change::Edit(edit));
}

fn tag(tabs: &Rc<Tabs>, entries: &[Rc<Entry>], tag: String, on: bool) {
    let mut tags = TagEdit::default();
    match on {
        true => tags.add.push(tag),
        false => tags.remove.push(tag),
    }
    edit(tabs, entries, Fields::default(), tags);
}

fn tags(tabs: &Rc<Tabs>, told: Told, edits: bool) -> View {
    let given = computed(move || {
        told.with(|told| told.as_ref().map(|(entry, _)| entry.row.tags.clone()))
            .unwrap_or_default()
    });
    let (of, adding) = (tabs.clone(), signal(false));
    // Under all of them, as the last one may be at the edge of the window
    let under = element_ref();
    let add = look::chip()
        .pl(px(6.0))
        .border_1()
        .border_color(line())
        .hover(|s| s.bg(look::hover()))
        .label("Add tag")
        .child(icon(icons::PLUS).size(px(12.0)).text_color(look::ink_2()))
        .child(small("Tag"));
    let list = each(
        move || given.get(),
        String::clone,
        move |tag_, _| {
            let name = tag_.get_untracked();
            let (shelf, tabs) = (of.shelf.clone(), of.clone());
            let (only, gone) = (name.clone(), name.clone());
            let mut pill = look::chip().bg(look::tag()).child(
                view()
                    .label(format!("Show the flights with {name}"))
                    .on_click(move || shelf.filter(Filters::tagged(only.clone())))
                    .child(small(name.clone()).text_color(ACCENT_INK)),
            );
            if edits {
                pill = pill.pr(px(4.0)).child(
                    view()
                        .size(px(16.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS))
                        .hover(|s| s.bg(look::on()))
                        .label(format!("Remove {name}"))
                        .on_click(move || tag(&tabs, &entries_of(told), gone.clone(), false))
                        .child(icon(icons::CLOSE).size(px(11.0)).text_color(ACCENT_INK)),
                );
            }
            pill
        },
    );
    let row = view()
        .element_ref(&under)
        .flex_row()
        .flex_wrap()
        .gap(px(5.0))
        .child(list);
    if !edits {
        return row.style_when(move || given.with(Vec::is_empty), |s| s.hidden());
    }
    let tabs = tabs.clone();
    let of = computed(move || {
        let of = told.with(|told| told.as_ref().map(|(entry, _)| entry.clone()));
        of.into_iter().collect()
    });
    let place = (Placement::Bottom, Align::Start, 4.0);
    let find = move || floating(finder(&tabs, of, adding));
    row.child(
        panel_of(
            add.cursor_pointer().focus_visible(look::ring),
            adding,
            place,
            find,
        )
        .anchor(under),
    )
}

/// The tags that fit what is typed, and whether it is one to create
fn fitting(typed: &str, known: &[String]) -> (Vec<String>, Option<String>) {
    let typed = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = typed.to_lowercase();
    let fits = |tag: &&String| tag.to_lowercase().contains(&low);
    let mut fit: Vec<String> = known.iter().filter(fits).cloned().collect();
    // What return chooses
    let exact = fit.iter().position(|tag| tag.to_lowercase() == low);
    if let Some(exact) = exact {
        let tag = fit.remove(exact);
        fit.insert(0, tag);
    }
    let new = (!typed.is_empty() && exact.is_none()).then_some(typed);
    (fit, new)
}

/// One field finds a tag or creates it, for all these flights
pub fn finder(tabs: &Rc<Tabs>, of: Chosen, adding: Signal<bool>) -> View {
    // Those that some have, with whether all do
    let given = computed(move || {
        of.with(|of| {
            let mut given: Vec<(String, bool)> = Vec::new();
            for tag in of.iter().flat_map(|entry| &entry.row.tags) {
                if !given.iter().any(|(name, _)| name == tag) {
                    let all = of.iter().all(|entry| entry.row.tags.contains(tag));
                    given.push((tag.clone(), all));
                }
            }
            given
        })
    });
    let typed = signal(SharedString::default());
    let all = tabs.shelf.tags;
    let known = computed(move || {
        let mut known = all.with(|all| all.iter().map(|tag| tag.tag.clone()).collect::<Vec<_>>());
        // One just given may not be counted yet
        known.extend(given.get().into_iter().map(|(tag, _)| tag));
        known.sort_by_key(|tag| tag.to_lowercase());
        known.dedup();
        known
    });
    let fit = computed(move || known.with(|known| fitting(&typed.get(), known)));
    let on = move |name: &str| {
        given.with(|given| {
            let of = given.iter().find(|(given, _)| given == name);
            of.map(|(_, all)| *all)
        })
    };
    let items = move || {
        let (fit, new) = fit.get();
        // First, as return after a name gives this very name
        let new = new.map(|tag| CommandItem::new(tag.clone(), format!("Create {tag}")));
        let old = fit.into_iter().map(|tag| {
            let is_on = on(&tag) == Some(true);
            CommandItem::new(tag.clone(), tag).checked(is_on)
        });
        new.into_iter().chain(old).collect::<Vec<_>>()
    };
    let tabs = tabs.clone();
    let found = command()
        .items(items)
        .filterable(false)
        .query(move || Some(typed.get()))
        .on_query_change(move |text: &SharedString| typed.set(text.clone()))
        .on_select(move |name: &SharedString| {
            // Typed again, it stays: only one chosen in the list is taken off
            let is_typed = typed.with_untracked(|typed| {
                let words = typed.split_whitespace().collect::<Vec<_>>().join(" ");
                words.to_lowercase() == name.to_lowercase()
            });
            let is_on = !is_typed && untracked(|| on(name)) == Some(true);
            tag(&tabs, &of.get_untracked(), name.to_string(), !is_on);
            // For the next one
            typed.set(SharedString::default());
        })
        .on_cancel(move || adding.set(false))
        .auto_focus(true)
        .placeholder("Find or create a tag")
        .accessibility_label("Tags")
        .search_accessibility_label("Find or create a tag")
        .search_bar_style(|s| {
            s.flex_row()
                .items_center()
                .m(px(6.0))
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(RADIUS))
                .bg(SUNKEN)
        })
        .search_style(|s| {
            s.flex_1()
                .font_family(FONT)
                .text_size(px(13.0))
                .text_color(INK)
        })
        .list_style(|s| s.max_h(px(270.0)).pb(px(5.0)))
        .item_class(ROW)
        .render_item(move |entry: &CommandEntry| {
            let name = entry.id.clone();
            let mark = dynamic(move || match on(&name) {
                Some(false) => check_some(),
                on => check(on.is_some()),
            });
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(mark)
                .child(
                    text(entry.label.clone())
                        .flex_shrink_1()
                        .number_of_lines(1u32),
                )
        });
    view().w(px(230.0)).test_id("tag").child(found)
}

/// What the user writes about it, kept as it is typed. `done` is told what it is once left, and
/// whether by escape.
fn note(
    tabs: &Rc<Tabs>,
    entry: &Rc<Entry>,
    told: Told,
    done: impl Fn(String, bool) + 'static,
) -> Input {
    let written = entry.row.notes.clone().unwrap_or_default();
    let typed = signal(written.clone());
    // Apart from the field, whose signal goes with it
    let last = Rc::new(RefCell::new(written.clone()));
    let kept = Rc::new(RefCell::new(written));
    let touched = signal(false);
    // Left and picked again, its note may be kept only now. What is typed here is never replaced.
    let read = move || told.with(|told| told.as_ref()?.0.row.notes.clone());
    let shown = move || match touched.get() {
        true => typed.get(),
        false => read().unwrap_or_default(),
    };
    let (tabs, of, now) = (tabs.clone(), [entry.clone()], last.clone());
    let shelf = tabs.shelf.clone();
    let kept_too = kept.clone();
    // Once two notes are settled, the one of the library shows again
    let settled = shelf.settled;
    effect(move || {
        settled.get();
        touched.set(false);
    });
    let keep = Rc::new(move || {
        let now = now.borrow().trim_end().to_owned();
        if *kept_too.borrow() == now {
            return;
        }
        let was = kept_too.replace(now.clone());
        let set = Fields {
            notes: Some(now),
            ..Fields::default()
        };
        let edit = Edit {
            set,
            was: Some(Was { notes: was }),
            ..Edit::default()
        };
        tabs.change(&of, Change::Edit(edit));
    });
    let (paused, left, gone) = (keep.clone(), keep.clone(), keep);
    cleanup(move || gone());
    let strokes = Rc::new(Cell::new(0u32));
    let (done, now, written) = (Rc::new(done), last.clone(), last.clone());
    let escaped = done.clone();
    input()
        .multiline(true)
        .value(shown)
        .on_change(move |text: &str| {
            if !touched.get_untracked() {
                // Written over what is read, which others may have changed since
                kept.replace(untracked(read).unwrap_or_default());
            }
            typed.set(text.to_owned());
            touched.set(true);
            text.clone_into(&mut last.borrow_mut());
            strokes.set(strokes.get().wrapping_add(1));
            let (stroke, strokes, paused) = (strokes.get(), strokes.clone(), paused.clone());
            shelf.spawn(async move {
                timer(PAUSE).await;
                if strokes.get() == stroke {
                    paused();
                }
            });
        })
        .on_blur(move || {
            left();
            let now = now.borrow().clone();
            done(now, false);
        })
        // The field has the key for itself
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                let now = written.borrow().clone();
                escaped(now, true);
            }
        })
        .auto_focus(true)
        .placeholder("Add note")
        .placeholder_color(move || color(look::ink_3()))
        .test_id("note")
        .min_h(px(34.0))
        .max_h(px(220.0))
        .px(px(9.0))
        .py(px(8.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
}

/// A line of the details: what it is about, then what is known
fn fact(name: &'static str, value: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .min_h(px(22.0))
        .child(text(name).flex_none().text_color(look::ink_2()))
        .child(value)
}

fn known(value: String) -> Text {
    text(value)
        .selectable(true)
        .flex_1()
        .text_right()
        .number_of_lines(1u32)
}

/// An aircraft or a battery, whose name a press changes for all its flights
fn nameable(
    tabs: &Rc<Tabs>,
    entry: &Rc<Entry>,
    kind: EquipmentKind,
    serial: &str,
    shown: Option<String>,
    own: String,
) -> AnyElement {
    let (label, hint) = match kind {
        EquipmentKind::Aircraft => ("Name this aircraft", "Aircraft name"),
        EquipmentKind::Battery => ("Name this battery", "Battery name"),
    };
    let (tabs, entry, serial) = (tabs.clone(), entry.clone(), serial.to_owned());
    let typing = signal(false);
    dynamic(move || {
        if !typing.get() {
            return changeable(label, shown.clone(), "Add name")
                .on_click(move || typing.set(true))
                .into_element();
        }
        let (tabs, entry, serial) = (tabs.clone(), entry.clone(), serial.clone());
        in_place(&own, move |name| {
            typing.set(false);
            if let (Some(name), Some(home)) = (name, &entry.home) {
                let told = tabs.clone();
                let failed = move |why| told.opening.fail(why);
                tabs.shelf
                    .name_equipment(home, kind, serial.clone(), name, failed);
            }
        })
        .placeholder(hint)
        .placeholder_color(move || color(look::ink_3()))
        .flex_1()
        .min_w(px(0.0))
        .mr(px(-6.0))
        .h(px(22.0))
        .into_element()
    })
    .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_our_file_gains_is_told_when_it_does() {
        assert_eq!(gain(89_000, 495_411), Some(82));
        for original in [0, 80_000, 89_000, 89_100] {
            assert_eq!(gain(89_000, original), None);
        }
    }

    #[test]
    fn what_is_typed_finds_a_tag_or_creates_it() {
        let known = ["Sunset".to_owned(), "sun".to_owned(), "Work".to_owned()];
        let (fit, new) = fitting(" SUN ", &known);
        // The very one first
        assert_eq!(fit, ["sun", "Sunset"]);
        assert_eq!(new, None);
        assert_eq!(fitting("su", &known).1.as_deref(), Some("su"));
        assert_eq!(
            fitting("  at   sea ", &known),
            (vec![], Some("at sea".to_owned()))
        );
        assert_eq!(fitting("", &known).0.len(), 3);
    }
}
