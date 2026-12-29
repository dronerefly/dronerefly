//! The panel at the right: the flight picked in the list, or the one of the tab, and what the user
//! writes about it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dronerefly_flight_display::format::clock;
use dronerefly_library::{Edit, Equipment, EquipmentKind, Fields, FlightState, TagEdit};
use dronerefly_model::Quantity;
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::equipment;
use crate::export;
use crate::filter::Filters;
use crate::flights::{Entry, distance, measure, waiting};
use crate::icons::{self, icon};
use crate::in_place::in_place;
use crate::list::mark;
use crate::look::{self, Clicked, FONT, INK, RADIUS, SUNKEN, WARNING, line, mono, small};
use crate::menu::{button, check, floating};
use crate::opening::More;
use crate::settings::{hides_serials, units};
use crate::shelf::Change;
use crate::slide::{Edge, width};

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
type Told = Memo<Option<(Rc<Entry>, bool)>>;

pub fn told(tabs: &Tabs) -> Told {
    let (picked, open, rows) = (tabs.picked, tabs.open, tabs.shelf.rows);
    computed(move || {
        let id = picked.get()?;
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

pub fn info(tabs: &Rc<Tabs>) -> View {
    let told = told(tabs);
    // Made again for another flight, not for each change of this one, which may be typed here
    let which = computed(move || {
        told.with(|told| {
            let (entry, ours) = told.as_ref()?;
            Some((entry.id, *ours, entry.row.state))
        })
    });
    let tabs = tabs.clone();
    view()
        .test_id("info")
        .flex_1()
        .min_h(px(0.0))
        .border_l_1()
        .border_color(line())
        .child(dynamic(move || match which.get() {
            Some((_, ours, _)) => untracked(|| about(&tabs, told, ours)),
            None => view()
                .flex_1()
                .items_center()
                .justify_center()
                .child(text("Select a flight to see its details.").text_color(look::ink_2())),
        }))
}

fn about(tabs: &Rc<Tabs>, told: Told, ours: bool) -> View {
    let Some((entry, _)) = told.get_untracked() else {
        return view();
    };
    let of = move |of: fn(&Entry) -> String| {
        told.with(|told| told.as_ref().map(|(entry, _)| of(entry)))
            .unwrap_or_default()
    };
    let edits = ours && tabs.shelf.edits.get();
    let (equipment, names) = (tabs.shelf.equipment, tabs.shelf.names);
    let title = move || {
        text(move || SharedString::from(of(|entry| entry.title.to_string())))
            .text_size(px(15.0))
            .line_height(px(20.0))
            .font_weight(FontWeight::SEMIBOLD)
    };
    let name = match edits {
        false => title().into_element(),
        true => {
            let (tabs, typing) = (tabs.clone(), signal(false));
            dynamic(move || {
                if !typing.get() {
                    return renamable("Rename this flight", typing)
                        .mx(px(-6.0))
                        .child(title())
                        .into_element();
                }
                let tabs = tabs.clone();
                let now = untracked(|| of(|entry| entry.title.to_string()));
                in_place(&now, move |name| {
                    if let (Some(name), Some(entry)) = (name, entry_of(told)) {
                        tabs.name(&entry, name);
                    }
                    typing.set(false);
                })
                .mx(px(-6.0))
                .h(px(24.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .into_element()
            })
            .into_element()
        }
    };
    let when = move || of(flown);
    let place = move || {
        of(|entry| {
            // Else it is the title
            let place = entry.row.place.clone().filter(|_| entry.row.name.is_some());
            place.unwrap_or_default()
        })
    };
    let mut content = view()
        .p(px(14.0))
        .child(name)
        .child(small(move || SharedString::from(when())))
        .child(when_some(place));
    if edits {
        let painted = tabs.clone();
        let paint = Rc::new(move |color: Option<u32>| paint(&painted, &entry_of(told), color));
        content = content.child(
            colors(move || told.with(|told| color_of(&told.as_ref()?.0)), paint)
                .mt(px(10.0))
                .ml(px(-4.0)),
        );
    }
    content = content.child(tags(tabs, told, edits));
    content = match edits {
        true => content.child(note(tabs, &entry, told)),
        false => content.children(
            entry
                .row
                .notes
                .clone()
                .map(|notes| text(notes).mt(px(10.0)).text_color(look::ink_2())),
        ),
    };
    let entry = entry.clone();
    let of = entry.clone();
    content = content
        .child(match entry.row.state {
            FlightState::Ready => {
                let columns = computed(|| if width(Edge::Right) < 250.0 { 2 } else { 3 });
                dynamic(move || figures(&of, columns.get())).into_element()
            }
            state => dynamic(move || {
                let says = match state {
                    FlightState::Waiting => format!("Encrypted by DJI. {}.", waiting().0),
                    _ => "It can't be read yet. Its log is kept for later.".to_owned(),
                };
                text(says).mt(px(12.0)).text_color(WARNING)
            })
            .into_element(),
        })
        .child(dynamic({
            let (tabs, entry) = (tabs.clone(), entry.clone());
            // The same after another look at the library: a name may be typed
            let all = computed(move || equipment.get());
            move || facts(&tabs, &entry, &all.get(), ours && names.get())
        }));
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(picture(&entry))
        .child(scroll().flex_1().child(content))
        .child(foot(tabs, told))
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

fn when_some(says: impl Fn() -> String + Clone + 'static) -> impl IntoElement {
    dynamic(move || Some(says()).filter(|says| !says.is_empty()).map(small))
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

/// Its track, or why there is none
fn picture(entry: &Rc<Entry>) -> View {
    let drawn = match entry.row.state {
        FlightState::Ready if entry.row.track.is_some() => mark(entry, 190.0),
        FlightState::Ready => sign(icons::AIRCRAFT).text_color_of(look::ink_3()),
        FlightState::Waiting => sign(icons::KEY).text_color_of(WARNING),
        FlightState::Failed => sign(icons::WARNING).text_color_of(WARNING),
    };
    view()
        .h(px(188.0))
        .flex_none()
        .items_center()
        .justify_center()
        .bg(SUNKEN)
        .border_b_1()
        .border_color(line())
        .child(drawn)
}

struct Sign(&'static str);

fn sign(path: &'static str) -> Sign {
    Sign(path)
}

impl Sign {
    fn text_color_of(self, ink: AdaptiveColor) -> View {
        view().child(icon(self.0).size(px(34.0)).text_color(ink))
    }
}

/// The colors to choose from, and none
pub fn colors(
    now: impl Fn() -> Option<u32> + Clone + 'static,
    pick: Rc<dyn Fn(Option<u32>)>,
) -> View {
    let all = COLORS.map(|(color, name)| (Some(color), name));
    let all = all.into_iter().chain([(None, "No color")]);
    let buttons = all.map(|(color, name)| {
        let (now, pick) = (now.clone(), pick.clone());
        let ring = view().size(px(14.0)).rounded(px(7.0));
        view()
            .size(px(24.0))
            .items_center()
            .justify_center()
            .rounded(px(12.0))
            .border_1()
            .border_color(rgb(0x000000).to_hsla().opacity(0.0))
            .hover(|s| s.bg(look::on()))
            .style_when(move || now() == color, |s| s.border_color(INK))
            .label(name)
            .on_click(move || pick(color))
            .child(match color {
                Some(color) => ring.bg(rgb(color)),
                None => ring.border_1().border_color(look::ink_4()),
            })
    });
    view()
        .flex_row()
        .gap(px(4.0))
        .children(buttons.collect::<Vec<_>>())
}

/// Gives a flight a color, or takes it off
pub fn paint(tabs: &Rc<Tabs>, entry: &Option<Rc<Entry>>, color: Option<u32>) {
    let color = color.map_or(String::new(), |color| format!("#{color:06x}"));
    let set = Fields {
        color: Some(color),
        ..Fields::default()
    };
    if let Some(entry) = entry {
        edit(tabs, entry, set, TagEdit::default());
    }
}

fn edit(tabs: &Rc<Tabs>, entry: &Entry, set: Fields, tags: TagEdit) {
    let edit = Edit {
        set,
        tags,
        ..Edit::default()
    };
    tabs.change(entry, Change::Edit(edit));
}

fn tag(tabs: &Rc<Tabs>, told: Told, tag: String, on: bool) {
    let mut tags = TagEdit::default();
    match on {
        true => tags.add.push(tag),
        false => tags.remove.push(tag),
    }
    if let Some(entry) = entry_of(told) {
        edit(tabs, &entry, Fields::default(), tags);
    }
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
            let mut pill = pill().bg(look::on()).child(
                view()
                    .label(format!("Show the flights with {name}"))
                    .on_click(move || shelf.filter(Filters::tagged(only.clone())))
                    .child(small(name.clone()).text_color(INK)),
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
                        .on_click(move || tag(&tabs, told, gone.clone(), false))
                        .child(icon(icons::CLOSE).size(px(11.0)).text_color(look::ink_2())),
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
        .mt(px(10.0))
        .child(list);
    if !edits {
        return row.style_when(move || given.with(Vec::is_empty), |s| s.hidden());
    }
    let tabs = tabs.clone();
    row.child(add).child(when(adding, move || {
        overlay()
            .anchor(&under)
            .placement(Placement::Bottom)
            .align(Align::Start)
            .offset(px(4.0))
            .on_press_outside(move |_: &Point<Points>| adding.set(false))
            .child(finder(&tabs, told, given, adding))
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

/// One field finds a tag or creates it
fn finder(tabs: &Rc<Tabs>, told: Told, given: Memo<Vec<String>>, adding: Signal<bool>) -> View {
    on_key("escape", move |_| adding.set(false));
    let typed = signal(String::new());
    let all = tabs.shelf.tags;
    let known = computed(move || {
        let mut known = all.with(|all| all.iter().map(|tag| tag.tag.clone()).collect::<Vec<_>>());
        // One just given may not be counted yet
        known.extend(given.get());
        known.sort_by_key(|tag| tag.to_lowercase());
        known.dedup();
        known
    });
    let fit = computed(move || known.with(|known| fitting(&typed.get(), known)));
    let of = tabs.clone();
    let toggle = Rc::new(move |name: String| {
        let on = given.with_untracked(|given| given.contains(&name));
        tag(&of, told, name, !on);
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
                tag(&entered, told, name, true);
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
            let on = given.contains(&tag);
            (tag.clone(), tag, on)
        });
        let new = new.map(|tag| (format!("Create {tag}"), tag, false));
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
                .child(check(on))
        });
        rows.collect::<Vec<_>>()
    });
    floating(view())
        .w(px(230.0))
        .max_h(px(320.0))
        .child(field)
        .child(
            scroll()
                .flex_shrink_1()
                .child(view().pb(px(5.0)).child(rows)),
        )
}

/// What the user writes about it, kept as it is typed
fn note(tabs: &Rc<Tabs>, entry: &Rc<Entry>, told: Told) -> Input {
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
    let (tabs, entry, now) = (tabs.clone(), entry.clone(), last.clone());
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
        edit(&tabs, &entry, set, TagEdit::default());
    });
    let (paused, left, gone) = (keep.clone(), keep.clone(), keep);
    cleanup(move || gone());
    let strokes = Rc::new(Cell::new(0u32));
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
        .on_blur(move || left())
        .placeholder("Add a note")
        .placeholder_color(move || color(look::ink_3()))
        .test_id("note")
        .mt(px(12.0))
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

fn figures(entry: &Entry, columns: usize) -> View {
    let (row, units) = (&entry.row, units());
    let far = |meters: Option<f64>| meters.map(|meters| distance(meters, units));
    let measured = |value: Option<f64>, of, precision| Some(measure(value?, of, precision, units));
    let counted = |count: Option<u32>| count.filter(|count| *count > 0).map(|n| n.to_string());
    let figures = [
        ("In the air", entry.air_time().map(clock)),
        ("Distance", far(row.distance)),
        ("Farthest", far(row.max_distance)),
        ("Highest", measured(row.max_height, Quantity::Length, 0)),
        ("Fastest", measured(row.max_speed, Quantity::Speed, 1)),
        ("Photos", counted(row.photos)),
        ("Videos", counted(row.videos)),
    ];
    let cells = figures.into_iter().filter_map(move |(name, value)| {
        let value = mono(value?)
            .text_size(px(14.0))
            .line_height(px(20.0))
            .font_weight(FontWeight::MEDIUM);
        Some(
            view()
                .flex_1()
                .min_w(px(0.0))
                .pb(px(10.0))
                .child(value)
                .child(small(name)),
        )
    });
    let mut cells = cells.peekable();
    let mut rows = Vec::new();
    // Rows of as many cells, which share the width to the point: none goes to the next line as
    // the panel is pulled
    while cells.peek().is_some() {
        let mut row: Vec<View> = cells.by_ref().take(columns).collect();
        row.resize_with(columns, || view().flex_1());
        rows.push(view().flex_row().gap(px(8.0)).children(row));
    }
    section().children(rows)
}

/// A line of the panel: what it is about, then what is known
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
                nameable(tabs, entry, kind, serial, shown, own.unwrap_or_default())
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
    shown: String,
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
                .child(text(shown.clone()).text_right().number_of_lines(1u32))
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

/// What can be done to it
fn foot(tabs: &Rc<Tabs>, told: Told) -> View {
    let (shown, picked) = (tabs.shown, tabs.picked);
    let opened = tabs.clone();
    let open = button("Open", true, move || {
        if let Some(entry) = entry_of(told) {
            opened.open(&entry);
        }
    })
    .flex_1()
    .style_when(move || shown.get() == picked.get(), |s| s.hidden());
    let foot = view()
        .flex_row()
        .justify_end()
        .flex_none()
        .gap(px(8.0))
        .px(px(14.0))
        .py(px(10.0))
        .border_t_1()
        .border_color(line())
        .child(open);
    let exported = tabs.clone();
    let export = button("Export", false, move || {
        if let Some(entry) = entry_of(told) {
            export::ask(&exported, vec![entry]);
        }
    })
    .style_when(move || shown.get() == picked.get(), |s| s.flex_1());
    foot.child(export)
}

#[cfg(test)]
mod tests {
    use super::*;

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
