//! Where to go and what to do, found by typing: the flights, the views of the one shown, and the
//! actions.

use std::cmp::Reverse;
use std::rc::Rc;

use nsh_base::{CommandEntry, CommandItem, command};
use nsh_core::prelude::*;

use crate::about;
use crate::app::Tabs;
use crate::export;
use crate::flights::Entry;
use crate::icons::{self, icon};
use crate::list::mark;
use crate::look::{self, Clicked, FONT, INK, SUNKEN, line, small};
use crate::menu::check;
use crate::opening;
use crate::overview;
use crate::player::SPEEDS;
use crate::preferences::{self, Page};
use crate::selection::Chosen;
use crate::settings::{Theme, settings};
use crate::shortcuts;
use crate::timebar::speed_text;

pub const NAME: &str = "Go to";
const WIDTH: f32 = 580.0;
/// How many flights are told before anything is typed
const RECENT: usize = 5;

const ROW: &str = "flex-row items-center gap-[10px] h-[34px] mx-[6px] px-[8px] rounded-[6px] \
                   cursor-pointer focus:bg-black/[0.07] dark:focus:bg-white/[0.1]";

type Act = Rc<dyn Fn(&Rc<Tabs>)>;

/// Something to choose
struct Choice {
    item: CommandItem,
    sign: Sign,
    act: Act,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.act, &other.act)
    }
}

#[derive(Clone)]
enum Sign {
    Icon(&'static str),
    Flight(Rc<Entry>),
}

/// The flights and the actions, over the window, or away if they are there
pub fn turn(tabs: &Rc<Tabs>, chosen: Chosen) {
    if tabs.dialogs.is_named(NAME) {
        tabs.dialogs.close();
    } else if !tabs.dialogs.is_open() {
        let of = tabs.clone();
        tabs.dialogs
            .show_bare(NAME, true, WIDTH, move || palette(&of, chosen));
    }
}

/// What opens it, in the middle of the window's bar: the flight shown is named there
pub fn field(tabs: &Rc<Tabs>, chosen: Chosen) -> View {
    let (named, opened) = (tabs.clone(), tabs.clone());
    let name = move || {
        named
            .shown_now()
            .map_or("Search flights and actions".into(), |tab| tab.title.get())
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w(move || px((window().width.0 - 380.0).clamp(120.0, 420.0)))
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(look::RADIUS))
        .bg(look::CONTROL)
        .window_drag(false)
        .hover(|s| s.bg(look::on()))
        .label("Search flights and actions")
        .on_click(move || turn(&opened, chosen))
        .child(icon(icons::SEARCH).size(px(14.0)).text_color(look::ink_2()))
        .child(
            view()
                .test_id("title")
                .flex_1()
                .min_w(px(0.0))
                .child(text(name).number_of_lines(1u32).text_center()),
        )
        .child(small(key_label("mod+k")))
}

fn palette(tabs: &Rc<Tabs>, chosen: Chosen) -> View {
    let typed = signal(SharedString::default());
    let is_typed = computed(move || typed.with(|typed| !typed.trim().is_empty()));
    let of = tabs.clone();
    let choices = signal(Rc::new(Vec::<Choice>::new()));
    let found = choices;
    effect(move || found.set(Rc::new(all(&of, chosen, is_typed.get()))));
    let (tabs, dialogs) = (tabs.clone(), tabs.dialogs);
    let palette = command()
        .items(move || {
            choices.with(|choices| {
                let items = choices.iter();
                items.map(|choice| choice.item.clone()).collect::<Vec<_>>()
            })
        })
        .query(move || Some(typed.get()))
        .on_query_change(move |text: &SharedString| typed.set(text.clone()))
        .on_select(move |id: &SharedString| {
            let act = choices.with_untracked(|choices| {
                let choice = choices.iter().find(|choice| choice.item.id == *id);
                choice.map(|choice| choice.act.clone())
            });
            // What it does may open another one
            dialogs.close();
            if let Some(act) = act {
                act(&tabs);
            }
        })
        .on_cancel(move || dialogs.close())
        .auto_focus(true)
        .placeholder("Search flights and actions")
        .accessibility_label("Flights and actions")
        .search_accessibility_label("Find a flight or an action")
        .separator(false)
        .search_bar_style(|s| {
            s.flex_row()
                .items_center()
                .h(px(44.0))
                .px(px(14.0))
                .bg(SUNKEN)
                .border_b_1()
                .border_color(line())
        })
        .search_style(|s| {
            s.flex_1()
                .font_family(FONT)
                .text_size(px(14.0))
                .text_color(INK)
        })
        .list_style(|s| s.max_h(px(380.0)).py(px(6.0)))
        .item_class(ROW)
        .group_style(|s| {
            s.px(px(14.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .text_size(px(12.0))
                .text_color(look::ink_3())
        })
        .empty(
            text("No results")
                .px(px(14.0))
                .py(px(16.0))
                .text_color(look::ink_2()),
        )
        .render_item(move |entry: &CommandEntry| {
            let sign = choices.with_untracked(|choices| {
                let choice = choices.iter().find(|choice| choice.item.id == entry.id);
                choice.map(|choice| choice.sign.clone())
            });
            drawn(entry, sign)
        });
    view().child(palette)
}

fn drawn(entry: &CommandEntry, sign: Option<Sign>) -> View {
    let (sign, says) = match sign {
        Some(Sign::Flight(flight)) => {
            let says = flight.subtitle(true);
            (mark(&flight, 20.0).into_element(), Some(says))
        }
        Some(Sign::Icon(path)) => {
            let icon = icon(path).size(px(16.0)).text_color(look::ink_2());
            (icon.into_element(), None)
        }
        None => (view().into_element(), None),
    };
    let keys = entry.shortcut_label.clone();
    view()
        .flex_1()
        .min_w(px(0.0))
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(
            view()
                .w(px(22.0))
                .flex_none()
                .items_center()
                .justify_center()
                .child(sign),
        )
        .child(
            text(entry.label.clone())
                .flex_1()
                .number_of_lines(1u32)
                .text_color(INK),
        )
        .children(says.map(|says| small(says).flex_none()))
        .children(entry.checked.then(|| check(true)))
        .children(keys.map(|keys| small(keys).flex_none()))
}

/// All there is to choose; before anything is typed, only the last flights shown, then the last
/// flown
fn all(tabs: &Rc<Tabs>, chosen: Chosen, is_typed: bool) -> Vec<Choice> {
    let mut flights: Vec<_> = tabs.shelf.rows.with(|rows| {
        let rows = rows.values();
        rows.filter(|entry| entry.row.deleted_at.is_none())
            .cloned()
            .collect()
    });
    let recent = tabs.recent.get_untracked();
    let shown = tabs.shown.get_untracked();
    if is_typed {
        flights.sort_by_key(|entry| Reverse(entry.row.start));
    } else {
        flights.retain(|entry| Some(entry.id) != shown);
        flights.sort_by_key(|entry| {
            let seen = recent.iter().position(|id| *id == entry.id);
            (seen.unwrap_or(usize::MAX), Reverse(entry.row.start))
        });
        flights.truncate(RECENT);
    }
    let group = if is_typed {
        "Flights"
    } else {
        "Recent flights"
    };
    let flights = flights.into_iter().map(|entry| {
        let opened = entry.clone();
        let item = CommandItem::new(format!("flight:{}", entry.id), entry.title.clone());
        Choice {
            item: item.keywords([known_of(&entry)]).group(group),
            sign: Sign::Flight(entry),
            act: Rc::new(move |tabs| tabs.open(&opened, true)),
        }
    });
    let does = untracked(|| views(tabs).into_iter().chain(actions(tabs, chosen)));
    match is_typed {
        true => does.chain(flights).collect(),
        false => flights.chain(does).collect(),
    }
}

/// What a flight is found by, beside its name
fn known_of(entry: &Entry) -> String {
    let row = &entry.row;
    let known = [
        row.place.clone(),
        row.aircraft.serial.clone(),
        row.aircraft.model.clone(),
        entry.start("%-d %B %Y %Y-%m-%d"),
    ];
    let known = known.into_iter().flatten().chain(row.tags.iter().cloned());
    known.collect::<Vec<_>>().join(" ")
}

fn choice(
    group: &'static str,
    sign: &'static str,
    name: impl Into<SharedString>,
    act: impl Fn(&Rc<Tabs>) + 'static,
) -> Choice {
    let name = name.into();
    Choice {
        item: CommandItem::new(format!("{group}:{name}"), name).group(group),
        sign: Sign::Icon(sign),
        act: Rc::new(act),
    }
}

impl Choice {
    fn keys(mut self, keys: &'static str) -> Choice {
        self.item = self.item.shortcut(keys);
        self
    }

    fn words(mut self, words: &'static str) -> Choice {
        self.item = self.item.keywords([words]);
        self
    }

    fn checked(mut self, checked: bool) -> Choice {
        self.item = self.item.checked(checked);
        self
    }
}

fn views(tabs: &Rc<Tabs>) -> Vec<Choice> {
    const VIEWS: &str = "Views";
    let on_map = settings().overview.get().map;
    let is_map = |map: bool| tabs.shown.get().is_none() && on_map == map;
    let map = choice(VIEWS, icons::MAP, "Flight map", |tabs| {
        overview::show(tabs, true);
    })
    .words("overview world")
    .checked(is_map(true));
    let totals = choice(VIEWS, icons::STATUS, "Flight totals", |tabs| {
        overview::show(tabs, false);
    })
    .words("overview statistics")
    .checked(is_map(false));
    let Some(flight) = tabs.shown_now() else {
        return vec![totals, map];
    };
    let names = flight.names().into_iter().enumerate();
    let views = names.map(|(index, (name, on))| {
        let flight = flight.clone();
        choice(VIEWS, icons::VIEW, name, move |_| flight.show(index)).checked(on)
    });
    let overview = choice(VIEWS, icons::OVERVIEW, "Overview", |tabs| tabs.show(None)).keys("0");
    views.chain([overview, totals, map]).collect()
}

fn actions(tabs: &Rc<Tabs>, chosen: Chosen) -> Vec<Choice> {
    const ACTIONS: &str = "Actions";
    const PLAYBACK: &str = "Playback";
    const THEME: &str = "Theme";
    let mut all = vec![choice(ACTIONS, icons::ADD, "Add flights", opening::pick).keys("mod+o")];
    if !tabs.at_hand(chosen).is_empty() {
        let export = move |tabs: &Rc<Tabs>| export::ask(tabs, tabs.at_hand(chosen));
        all.push(choice(ACTIONS, icons::EXPORT, "Export", export).keys("mod+e"));
    }
    #[cfg(target_arch = "wasm32")]
    if !tabs.libraries.served {
        let open = choice(ACTIONS, icons::GLOBE, "Open from URL", crate::links::ask);
        all.push(open.words("link address web"));
    }
    if !tabs.libraries.served {
        all.push(
            choice(
                ACTIONS,
                icons::CLOUD,
                "Connect to server",
                crate::servers::ask,
            )
            .words("sign in account library"),
        );
    }
    all.extend([
        choice(ACTIONS, icons::SIDE, "Show or hide sidebar", |tabs| {
            tabs.turn_list();
        })
        .keys("mod+b"),
        choice(ACTIONS, icons::SETTINGS, "Settings", |tabs| {
            preferences::open(tabs, Page::General);
        })
        .words("preferences units")
        .keys("mod+,"),
        choice(
            ACTIONS,
            icons::KEYBOARD,
            "Keyboard shortcuts",
            shortcuts::show,
        )
        .words("keys help")
        .keys("mod+/"),
        choice(ACTIONS, icons::INFO, "About DroneRefly", about::show).words("version license"),
    ]);
    #[cfg(not(target_arch = "wasm32"))]
    if crate::updates::has() {
        let look = |tabs: &Rc<Tabs>| tabs.updates.ask();
        all.push(
            choice(ACTIONS, icons::UPDATE, "Check for updates", look).words("version upgrade"),
        );
    }
    if let Some(flight) = tabs.shown_now() {
        let player = flight.player.clone();
        let toggled = player.clone();
        all.push(
            choice(PLAYBACK, icons::PLAY, "Play or pause", move |_| {
                toggled.toggle();
            })
            .keys("space"),
        );
        let now = player.speed.get_untracked();
        all.extend(SPEEDS.map(|speed| {
            let player = player.clone();
            let name = format!("Speed {}", speed_text(speed));
            choice(PLAYBACK, icons::FORWARD, name, move |_| {
                player.set_speed(speed);
            })
            .checked(speed == now)
        }));
    }
    let theme = settings().theme;
    let themes = [
        ("Light", Theme::Light),
        ("Dark", Theme::Dark),
        ("System", Theme::System),
    ];
    all.extend(themes.map(|(name, to)| {
        choice(THEME, icons::VIEW, name, move |_| theme.set(to))
            .words("theme appearance")
            .checked(theme.get_untracked() == to)
    }));
    all
}
