//! What the user writes about a flight: its color, its tags, its note and the names of what flew.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dronerefly_library::{Edit, Equipment, EquipmentKind, Fields, Form, TagEdit};
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::equipment;
use crate::export;
use crate::filter::Filters;
use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::in_place::in_place;
use crate::look::{self, Clicked, FONT, INK, RADIUS, SUNKEN, TAG, line, rule, small};
use crate::menu::{check, check_some, floating};
use crate::opening::More;
use crate::panels::details::titled;
use crate::preferences::weight;
use crate::selection::Chosen;
use crate::settings::{hides_serials, settings};
use crate::shelf::Change;

/// A note is kept once nothing was typed for that long, or when it is left
const PAUSE: Duration = Duration::from_millis(800);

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

/// What the user writes about a flight, over the window: its tags and its note, then the names of
/// what flew
pub fn card(tabs: &Rc<Tabs>, told: Told, open: Signal<bool>) -> View {
    // Made again for another flight, not for each change of this one, which may be typed here
    let which = computed(move || {
        told.with(|told| {
            let (entry, ours) = told.as_ref()?;
            Some((entry.id, *ours))
        })
    });
    on_key("escape", move |_| open.set(false));
    let tabs = tabs.clone();
    view()
        .test_id("info")
        .w(px(320.0))
        .max_h(px(460.0))
        .child(dynamic(move || {
            let (_, ours) = which.get()?;
            Some(untracked(|| about(&tabs, told, ours, open)).into_element())
        }))
}

fn about(tabs: &Rc<Tabs>, told: Told, ours: bool, open: Signal<bool>) -> View {
    let Some((entry, _)) = told.get_untracked() else {
        return view();
    };
    let edits = ours && tabs.shelf.edits.get();
    let (equipment, names) = (tabs.shelf.equipment, tabs.shelf.names);
    // Else it is the title
    let place = entry.row.place.clone().filter(|_| entry.row.name.is_some());
    let mut content = view()
        .p(px(12.0))
        .child(small(flown(&entry)))
        .children(place.map(small))
        .child(tags(tabs, told, edits).mt(px(10.0)));
    content = match edits {
        true => {
            let left = move |_: String, escaped: bool| {
                if escaped {
                    open.set(false);
                }
            };
            content.child(note(tabs, &entry, told, left).mt(px(10.0)))
        }
        false => {
            let notes = entry.row.notes.clone();
            content.children(notes.map(|notes| text(notes).mt(px(10.0))))
        }
    };
    // The same after another look at the library: a name may be typed
    let all = computed(move || equipment.get());
    let tabs = tabs.clone();
    content = content.child(dynamic(move || {
        facts(&tabs, &entry, &all.get(), ours && names.get())
    }));
    view()
        .flex_shrink_1()
        .child(scroll().flex_shrink_1().child(content))
}

/// What the library adds to the details of an open flight, each in the section it is about
pub enum Own {
    /// A section of its own, as the note
    Tags,
    Note,
    /// The name of an aircraft or a battery, by its serial, and the one the log has
    Name(EquipmentKind, Option<String>, Option<String>),
    File,
}

pub type Written = Rc<dyn Fn(Own) -> View>;

pub fn written(tabs: &Rc<Tabs>, id: usize) -> Written {
    let told = told(tabs, move || Some(id));
    let shelf_edits = tabs.shelf.edits;
    let is_ours = move || told.with(|told| told.as_ref().is_some_and(|(_, ours)| *ours));
    let edits = computed(move || is_ours() && shelf_edits.get());
    let shelf_names = tabs.shelf.names;
    let names = computed(move || is_ours() && shelf_names.get());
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
        }
    })
}

/// The file of the flight, its size, and the size of ours
fn file(tabs: &Rc<Tabs>, told: Told) -> View {
    // A library has it only of the flights added from it: else it is made to be weighed
    let made = signal(None::<u64>);
    let open = tabs.open;
    let no_images = settings().no_images;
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
        let lines = [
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
fn has(entry: &Entry, kind: EquipmentKind, serial: &String) -> bool {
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
                .then(|| text("Add a note").text_color(look::ink_3()));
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
                .label("Edit the note")
                .on_click(move || typing.set(true)),
            false => content,
        })
    }))
}

/// Beside what a press lets the user change
fn pencil() -> Svg {
    icon(icons::PENCIL)
        .size(px(13.0))
        .flex_none()
        .text_color(look::ACCENT)
}

/// A name that a press lets the user change where it is
fn renamable(label: &'static str, typing: Signal<bool>) -> View {
    view()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(RADIUS))
        .hover(|s| s.bg(look::hover()))
        .label(label)
        .on_click(move || typing.set(true))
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

/// `18 December 2026 at 14:05, Phantom 4 Pro`
fn flown(entry: &Entry) -> String {
    let start = entry.start("%-d %B %Y at %H:%M");
    let start = start.unwrap_or("No date".to_owned());
    [Some(start), entry.row.aircraft.model.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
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

fn pill() -> View {
    view()
        .flex_row()
        .items_center()
        .h(px(22.0))
        .px(px(9.0))
        .gap(px(3.0))
        .rounded(px(11.0))
}

fn tags(tabs: &Rc<Tabs>, told: Told, edits: bool) -> View {
    let given = computed(move || {
        told.with(|told| told.as_ref().map(|(entry, _)| entry.row.tags.clone()))
            .unwrap_or_default()
    });
    let (of, adding) = (tabs.clone(), signal(false));
    // Under all of them, as the last one may be at the edge of the window
    let under = element_ref();
    let add = pill()
        .pl(px(6.0))
        .border_1()
        .border_color(line())
        .hover(|s| s.bg(look::hover()))
        .label("Add a tag")
        .on_click(move || adding.update(|adding| *adding = !*adding))
        .child(icon(icons::PLUS).size(px(12.0)).text_color(look::ink_2()))
        .child(small("Tag"));
    let list = each(
        move || given.get(),
        String::clone,
        move |tag_, _| {
            let name = tag_.get_untracked();
            let (shelf, tabs) = (of.shelf.clone(), of.clone());
            let (only, gone) = (name.clone(), name.clone());
            let mut pill = pill().bg(look::tag()).child(
                view()
                    .label(format!("Show the flights with {name}"))
                    .on_click(move || shelf.filter(Filters::tagged(only.clone())))
                    .child(small(name.clone()).text_color(TAG)),
            );
            if edits {
                pill = pill.pr(px(4.0)).child(
                    view()
                        .size(px(16.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(8.0))
                        .hover(|s| s.bg(look::on()))
                        .label(format!("Remove {name}"))
                        .on_click(move || tag(&tabs, &entries_of(told), gone.clone(), false))
                        .child(icon(icons::CLOSE).size(px(11.0)).text_color(TAG)),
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
    row.child(add).child(when(adding, move || {
        overlay()
            .anchor(&under)
            .placement(Placement::Bottom)
            .align(Align::Start)
            .offset(px(4.0))
            .on_press_outside(move |_: &Point<Points>| adding.set(false))
            .child(floating(finder(&tabs, of, adding)))
    }))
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
    on_key("escape", move |_| adding.set(false));
    let typed = signal(String::new());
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
    let tagged = tabs.clone();
    let toggle = Rc::new(move |name: String| {
        let on = given.with_untracked(|given| given.contains(&(name.clone(), true)));
        tag(&tagged, &of.get_untracked(), name, !on);
        typed.set(String::new());
    });
    let entered = tabs.clone();
    let field = input()
        .value(move || typed.get())
        .on_change(move |text: &str| typed.set(text.to_owned()))
        .on_submit(move |_: &str| {
            let (fit, new) = fit.get_untracked();
            let is_typed = typed.with_untracked(|typed| !typed.trim().is_empty());
            // Without a name, there is no other to give
            if !is_typed {
                return adding.set(false);
            }
            // An exact name, else the new one that is typed
            if let Some(name) = new.or_else(|| fit.into_iter().next()) {
                tag(&entered, &of.get_untracked(), name, true);
            }
            typed.set(String::new());
        })
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                adding.set(false);
            }
        })
        // For the next one
        .submit_behavior(SubmitBehavior::Submit)
        .auto_focus(true)
        .placeholder("Find or create a tag")
        .placeholder_color(move || color(look::ink_3()))
        .test_id("tag")
        .m(px(6.0))
        .h(px(30.0))
        .px(px(10.0))
        .rounded(px(RADIUS))
        .bg(SUNKEN)
        .font_family(FONT)
        .text_size(px(13.0))
        .text_color(INK);
    let rows = dynamic(move || {
        let (fit, new) = fit.get();
        let given = given.get();
        let old = fit.into_iter().map(|tag| {
            let on = given.iter().find(|(name, _)| *name == tag);
            (tag.clone(), tag, on.map(|(_, all)| *all))
        });
        let new = new.map(|tag| (format!("Create {tag}"), tag, None));
        let rows = old.chain(new).map(|(says, tag, on)| {
            let toggle = toggle.clone();
            view()
                .flex_row()
                .items_center()
                .h(px(28.0))
                .px(px(12.0))
                .gap(px(12.0))
                .hover(|s| s.bg(look::hover()))
                .label(says.clone())
                // The field keeps the keyboard, for the next one
                .focusable(false)
                .on_click(move || toggle(tag.clone()))
                .child(text(says).flex_1().number_of_lines(1u32))
                .child(match on {
                    Some(false) => check_some(),
                    on => check(on.is_some()),
                })
        });
        rows.collect::<Vec<_>>()
    });
    view().w(px(230.0)).max_h(px(320.0)).child(field).child(
        scroll()
            .flex_shrink_1()
            .child(view().pb(px(5.0)).child(rows)),
    )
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
    let kept = RefCell::new(written);
    let touched = signal(false);
    // Left and picked again, its note may be kept only now. What is typed here is never replaced.
    let read = move || told.with(|told| told.as_ref()?.0.row.notes.clone());
    let shown = move || match touched.get() {
        true => typed.get(),
        false => read().unwrap_or_default(),
    };
    let (tabs, of, now) = (tabs.clone(), [entry.clone()], last.clone());
    let shelf = tabs.shelf.clone();
    let keep = Rc::new(move || {
        let now = now.borrow().trim_end().to_owned();
        if *kept.borrow() == now {
            return;
        }
        kept.replace(now.clone());
        let set = Fields {
            notes: Some(now),
            ..Fields::default()
        };
        edit(&tabs, &of, set, TagEdit::default());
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
        .placeholder("Add a note")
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

fn section() -> View {
    view()
        .mt(px(14.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(line())
}

/// A line of the card: what it is about, then what is known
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
    text(value).flex_1().text_right().number_of_lines(1u32)
}

fn facts(tabs: &Rc<Tabs>, entry: &Rc<Entry>, all: &[Equipment], names: bool) -> View {
    let (row, hidden) = (&entry.row, hides_serials());
    let mut lines = Vec::new();
    let mut named = |what, kind, serial: Option<&String>, shown: Option<String>, more| {
        let Some(shown) = [shown, more]
            .into_iter()
            .flatten()
            .reduce(|name, more| format!("{name}, {more}"))
        else {
            return;
        };
        // Known by its serial, which some logs leave out
        let line = match serial.filter(|_| names) {
            Some(serial) => {
                let own = equipment::find(all, kind, serial).and_then(|one| one.name.clone());
                nameable(
                    tabs,
                    entry,
                    kind,
                    serial,
                    Some(shown),
                    own.unwrap_or_default(),
                )
            }
            None => known(shown).into_element(),
        };
        lines.push(fact(what, line));
    };
    let (kind, model) = (EquipmentKind::Aircraft, row.aircraft.model.as_deref());
    let serial = row.aircraft.serial.as_ref();
    let name = equipment::called(all, kind, serial.map(String::as_str), model, hidden);
    // Beside the name the user gave, the model
    let more = model.filter(|model| name.as_ref().is_some_and(|name| !name.starts_with(model)));
    let more = more.map(str::to_owned);
    named("Aircraft", kind, serial, name, more);
    for battery in &row.batteries {
        let (kind, serial) = (EquipmentKind::Battery, battery.serial.as_ref());
        let name = equipment::called(all, kind, serial.map(String::as_str), None, hidden);
        let cycles = battery.cycles.map(|cycles| match cycles {
            1 => "1 cycle".to_owned(),
            cycles => format!("{cycles} cycles"),
        });
        named("Battery", kind, serial, name, cycles);
    }
    let warnings = row.warnings.filter(|count| *count > 0);
    let others = [
        ("Alerts", warnings.map(|count| count.to_string())),
        ("File", row.files.first().and_then(|file| file.name.clone())),
    ];
    let others = others.into_iter();
    lines.extend(others.filter_map(|(name, value)| Some(fact(name, known(value?)))));
    match lines.is_empty() {
        true => view(),
        false => section().mt(px(4.0)).children(lines),
    }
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
            return renamable(label, typing)
                .flex_1()
                .min_w(px(0.0))
                .mr(px(-6.0))
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(6.0))
                .child(match &shown {
                    Some(shown) => text(shown.clone()).flex_shrink_1().number_of_lines(1u32),
                    None => text("Add a name").text_color(look::ink_3()),
                })
                .child(pencil())
                .into_element();
        }
        let (tabs, entry, serial) = (tabs.clone(), entry.clone(), serial.clone());
        in_place(&own, move |name| {
            typing.set(false);
            if let (Some(name), Some(home)) = (name, &entry.home) {
                let told = tabs.clone();
                let failed = move |why| told.opening.say(why, More::Nothing);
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
