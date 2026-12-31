//! The window of the settings: its pages at the left. Each setting acts at once.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dronerefly_flight_display::sticks::{StickMode, name as axis};
use dronerefly_flight_display::{Length, Speed};
use nsh_base::{RadioGroupElement, radio_group};
use nsh_core::element::input;
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::button;
use crate::controls::{link, option, switch};
use crate::current::Current;
#[cfg(not(target_arch = "wasm32"))]
use crate::folders;
#[cfg(not(target_arch = "wasm32"))]
use crate::held::{About, told};
use crate::icons::{self, icon};
use crate::libraries::{self, Libraries, Place};
use crate::list::count;
use crate::look::{self, CHROME, CONTENT, Clicked, icon_button, line, small};
use crate::mapbox::{self, Mapbox};
use crate::settings::{Theme, settings};
#[cfg(not(target_arch = "wasm32"))]
use crate::shelf::State;
use crate::sounds::{self, Tone};
#[cfg(not(target_arch = "wasm32"))]
use crate::upkeep::{self, Kind};
use crate::{server_pages, servers};

const HEIGHT: f32 = 660.0;
const NAV: f32 = 212.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    General,
    Map,
    Dji,
    /// By its folder
    Library(PathBuf),
    /// One that offers no library yet, by its address
    Server(String),
}

pub fn open(tabs: &Rc<Tabs>, page: Page) {
    let of = tabs.clone();
    tabs.dialogs.show_bare("Settings", false, 860.0, move || {
        window(&of, signal(page.clone()))
    });
}

fn window(tabs: &Rc<Tabs>, page: Signal<Page>) -> View {
    let shelf = &tabs.shelf;
    let (library, waiting) = (shelf.name, shelf.waiting);
    let pages = Current::new();
    let current = pages.mark().left(px(10.0)).right(px(10.0));
    let item = move |to: Page, path: &'static str, name: Rc<dyn Fn() -> String>| {
        let label = name.clone();
        let of = to.clone();
        let on = move || page.with(|page| *page == of);
        let item = view()
            .flex_row()
            .items_center()
            .flex_none()
            .h(px(32.0))
            .px(px(8.0))
            .gap(px(10.0))
            .rounded(px(6.0))
            .hover(|s| s.bg(look::hover_unless(on.clone())))
            .label(move || SharedString::from(label()))
            .on_click(move || page.set(to.clone()))
            .child(icon(path).size(px(16.0)).text_color(look::ink_2()))
            .child(
                text(move || SharedString::from(name()))
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1u32),
            );
        pages.tab(look::as_tab(item, on.clone()), on)
    };
    let fixed = |name: &'static str| Rc::new(move || name.to_owned()) as Rc<dyn Fn() -> String>;
    let mut nav = view()
        .role(AccessibilityRole::Tablist)
        .label("Pages")
        .w(px(NAV))
        .flex_none()
        .px(px(10.0))
        .pb(px(12.0))
        .gap(px(2.0))
        .bg(CHROME)
        .border_r_1()
        .border_color(line())
        .child(current.rounded(px(6.0)).bg(look::on()))
        .child(
            text("Settings")
                .px(px(8.0))
                .line_height(px(52.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(item(Page::General, icons::SETTINGS, fixed("General")))
        .child(item(Page::Map, icons::MAP, fixed("Map")));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let waits =
            move || waiting.get() > 0 && (!crate::key::is_set() || crate::key::trouble().is_some());
        let dot = view()
            .size(px(7.0))
            .rounded(px(3.5))
            .bg(look::WARNING)
            .style_when(move || !waits(), |s| s.hidden());
        nav = nav.child(item(Page::Dji, icons::KEY, fixed("DJI key")).child(dot));
    }
    let _ = waiting;
    let heading = |name: String| {
        small(name)
            .px(px(8.0))
            .mt(px(16.0))
            .mb(px(4.0))
            .font_weight(FontWeight::MEDIUM)
            .number_of_lines(1u32)
    };
    nav = nav.child(heading("Libraries".to_owned()));
    let names = {
        let Libraries {
            places,
            current,
            servers,
            served,
        } = tabs.libraries;
        let name = move |path: &Path| {
            if current.with(|current| current == path) {
                return library.get();
            }
            let place = |places: &Vec<Place>| {
                let place = places.iter().find(|place| place.path == path)?;
                Some(place.name.clone())
            };
            places.with(place).unwrap_or_else(|| library.get())
        };
        let of = tabs.clone();
        nav = nav.child(dynamic(move || {
            let all = places.get();
            let (there, here): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|place| place.on.is_some());
            let named = |place: &Place| {
                let path = place.path.clone();
                item(
                    Page::Library(place.path.clone()),
                    libraries::icon_of(place, false),
                    Rc::new(move || name(&path)),
                )
            };
            let mut items: Vec<_> = here.iter().map(named).collect();
            // Those in memory
            if items.is_empty() && !served {
                let path = PathBuf::new();
                let only = Rc::new(move || name(Path::new("")));
                items.push(item(Page::Library(path), icons::HERE, only));
            }
            let mut nav = view().gap(px(2.0)).children(items);
            for server in servers.get() {
                let is_there = |place: &&Place| {
                    let on = place.on.as_ref();
                    on.is_some_and(|on| on.server == server.address)
                };
                let mut theirs: Vec<_> = there.iter().filter(is_there).map(named).collect();
                if theirs.is_empty() {
                    let none = Rc::new(|| "No library yet".to_owned());
                    let page = Page::Server(server.address.clone());
                    theirs.push(item(page, icons::CLOUD, none));
                }
                nav = nav
                    .child(heading(of.libraries.called(&server.address)))
                    .children(theirs);
            }
            if served {
                return nav;
            }
            let of = of.clone();
            nav.child(view().mt(px(14.0)).px(px(8.0)).items_start().child(button(
                "Connect to a server",
                false,
                move || servers::ask(&of),
            )))
        }));
        name
    };
    let libraries = tabs.libraries;
    let title = move || match page.get() {
        Page::General => "General".to_owned(),
        Page::Map => "Map".to_owned(),
        Page::Dji => "DJI key".to_owned(),
        Page::Library(path) => names(&path),
        Page::Server(address) => libraries.called(&address),
    };
    let (of, dialogs) = (tabs.clone(), tabs.dialogs);
    let shown = dynamic(move || {
        let shown = page.get();
        untracked(|| match shown {
            Page::General => general(),
            Page::Map => map(),
            #[cfg(not(target_arch = "wasm32"))]
            Page::Dji => dji(&of),
            #[cfg(target_arch = "wasm32")]
            Page::Dji => view(),
            Page::Library(path) => a_library(&of, &path, page),
            Page::Server(address) => server_pages::empty(&of, &address, page),
        })
    });
    let bar = view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(52.0))
        .pl(px(24.0))
        .pr(px(12.0))
        .child(
            text(move || SharedString::from(title()))
                .flex_1()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(icon_button(icons::CLOSE, "Close the settings", move || {
            dialogs.close();
        }));
    view()
        .flex_row()
        .h(px(HEIGHT))
        .flex_shrink_1()
        .child(nav)
        .child(
            view().flex_1().min_w(px(0.0)).child(bar).child(
                scroll().fading_edge_length(look::fade).flex_1().child(
                    view()
                        .px(px(24.0))
                        .pt(px(4.0))
                        .pb(px(28.0))
                        .gap(px(22.0))
                        .child(shown),
                ),
            ),
        )
}

/// The groups of a page, one under the other
pub fn page(groups: impl IntoIterator<Item = View>) -> View {
    view()
        .gap(px(22.0))
        .children(groups.into_iter().collect::<Vec<_>>())
}

pub fn group(name: &'static str, rows: impl IntoIterator<Item = View>) -> View {
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| row.when(index > 0, |row| row.border_t_1().border_color(line())));
    view()
        .gap(px(7.0))
        .when(!name.is_empty(), |v| {
            v.child(small(name).ml(px(2.0)).font_weight(FontWeight::MEDIUM))
        })
        .child(
            view()
                .rounded(px(7.0))
                .border_1()
                .border_color(line())
                .bg(CONTENT)
                .children(rows.collect::<Vec<_>>()),
        )
}

/// What is set, what it does, and its control at the right
pub fn row(name: impl IntoReactive<SharedString>, says: impl Fn() -> String + 'static) -> View {
    row_of(name, says, || None)
}

/// The same, what it says in a color when something is wrong
fn row_of(
    name: impl IntoReactive<SharedString>,
    says: impl Fn() -> String + 'static,
    ink: impl Fn() -> Option<AdaptiveColor> + Clone + 'static,
) -> View {
    let says = computed(says);
    view()
        .flex_row()
        .items_center()
        .min_h(px(48.0))
        .pl(px(14.0))
        .pr(px(12.0))
        .py(px(9.0))
        .gap(px(20.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(name).font_weight(FontWeight::MEDIUM))
                .child(when(
                    move || says.with(|says| !says.is_empty()),
                    move || {
                        let (warns, fails) = (ink.clone(), ink.clone());
                        note(move || SharedString::from(says.get()))
                            .style_when(
                                move || warns() == Some(look::WARNING),
                                |s| s.text_color(look::WARNING),
                            )
                            .style_when(
                                move || fails() == Some(look::ERROR),
                                |s| s.text_color(look::ERROR),
                            )
                    },
                )),
        )
}

/// A row with a green mark before it, while all is well
fn checked(row: View, is_well: impl Fn() -> bool + 'static) -> View {
    let mark = when(is_well, || {
        let mark = icon(icons::CHECK).size(px(12.0)).text_color(rgb(0xffffff));
        view()
            .ml(px(14.0))
            .size(px(18.0))
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(look::SUCCESS)
            .child(mark)
    });
    marked(mark, row)
}

fn marked(mark: impl IntoElement, row: View) -> View {
    view()
        .flex_row()
        .items_center()
        .child(mark)
        .child(row.flex_1().min_w(px(0.0)))
}

fn note(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .mt(px(1.0))
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(look::ink_2())
}

pub fn plain() -> String {
    String::new()
}

/// One of a few
fn choice<T: Copy + PartialEq + 'static>(
    says: &'static str,
    now: impl Fn() -> T + Clone + 'static,
    of: impl IntoIterator<Item = (T, &'static str)>,
    pick: impl Fn(T) + Clone + 'static,
) -> RadioGroupElement {
    let tabs = Current::new();
    let options = of.into_iter().map(|(value, name)| {
        let (now, pick) = (now.clone(), pick.clone());
        let on = move || now() == value;
        let option = option(name, on.clone(), move || pick(value))
            .h(px(24.0))
            .min_w(px(30.0))
            .px(px(10.0));
        tabs.tab(view().child(option), on)
    });
    let options: Vec<View> = options.collect();
    let current = tabs.mark().top(px(2.0)).bottom(px(2.0));
    radio_group()
        .axis(Axis::Horizontal)
        .accessibility_label(says)
        .flex_row()
        .flex_none()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(5.0))
        .bg(look::CONTROL)
        .child(
            current
                .rounded(px(look::RADIUS))
                .bg(look::RAISED)
                .shadow_sm(),
        )
        .children(options)
}

fn general() -> View {
    let (theme, units) = (settings().theme, settings().units);
    let (sticks, serials) = (settings().sticks, settings().hide_serials);
    let (no_images, silent) = (settings().no_images, settings().silent);
    let themes = [
        (Theme::Light, "Light"),
        (Theme::Dark, "Dark"),
        (Theme::System, "System"),
    ];
    let speeds = [
        (Speed::MetersPerSecond, "m/s"),
        (Speed::KilometersPerHour, "km/h"),
        (Speed::MilesPerHour, "mph"),
    ];
    let lengths = [(Length::Meters, "Metres"), (Length::Feet, "Feet")];
    let modes = StickMode::ALL.into_iter().zip(["1", "2", "3", "4"]);
    let says = move || {
        let [left, right] = sticks
            .get()
            .axes()
            .map(|[x, y]| format!("{} and {}", axis(y), axis(x)).to_lowercase());
        format!("Left stick: {left}. Right stick: {right}.")
    };
    page([
        group(
            "Appearance",
            [row("Theme", plain).child(choice(
                "Theme",
                move || theme.get(),
                themes,
                move |to| theme.set(to),
            ))],
        ),
        group(
            "Units",
            [
                row("Speed", plain).child(choice(
                    "Speed",
                    move || units.get().speed,
                    speeds,
                    move |speed| units.update(|units| units.speed = speed),
                )),
                row("Height and distance", plain).child(choice(
                    "Height and distance",
                    move || units.get().length,
                    lengths,
                    move |length| units.update(|units| units.length = length),
                )),
            ],
        ),
        group(
            "Remote",
            [row("Stick mode", says).child(choice(
                "Stick mode",
                move || sticks.get(),
                modes,
                move |mode| sticks.set(mode),
            ))],
        ),
        group(
            "Sound",
            [row("Notices", || {
                "A short sound when something is done, or fails.".to_owned()
            })
            .child(switch(
                "Sound of the notices",
                move || !silent.get(),
                move || {
                    silent.update(|silent| *silent = !*silent);
                    // What was just asked for
                    sounds::play(Tone::Done);
                },
            ))],
        ),
        group(
            "Privacy",
            [
                row("Hide serial numbers", || {
                    "Only their ends show, and exports leave them out, but for the original log."
                        .to_owned()
                })
                .child(switch(
                    "Hide serial numbers",
                    move || serials.get(),
                    move || serials.update(|hide| *hide = !*hide),
                )),
                row("Leave images out of exports", || {
                    "Some logs hold pictures, which may show people. The original log keeps them."
                        .to_owned()
                })
                .child(switch(
                    "Leave images out of exports",
                    move || no_images.get(),
                    move || no_images.update(|out| *out = !*out),
                )),
            ],
        ),
    ])
}

fn map() -> View {
    let look = settings().map;
    let globes = [(true, "Globe"), (false, "Flat")];
    page([
        group(
            "World",
            [row("Projection", plain).child(choice(
                "Projection",
                move || look.get().globe,
                globes,
                move |globe| look.update(|look| look.globe = globe),
            ))],
        ),
        group(
            "Buildings in 3D",
            [
                row("Windows", || "Some of them lit at night.".to_owned()).child(switch(
                    "Windows",
                    move || look.get().windows,
                    move || look.update(|look| look.windows = !look.windows),
                )),
                row("Shadows", || "Turn them off if the map is slow.".to_owned()).child(switch(
                    "Shadows",
                    move || look.get().shadows,
                    move || look.update(|look| look.shadows = !look.shadows),
                )),
            ],
        ),
        own_mapbox(),
    ])
}

/// The user's Mapbox account: its token, then what the maps take from there
fn own_mapbox() -> View {
    let mapbox = settings().mapbox;
    let about = row("Your own Mapbox account", || {
        "Sharper pictures, finer buildings, and trees. Without it, the map uses open sources."
            .to_owned()
    })
    .child(link("Get a token", || {
        drop(open_url(mapbox::TOKENS));
    }));
    let is_set = computed(move || mapbox.with(|mapbox| mapbox.token.is_some()));
    let set = dynamic(move || {
        if !is_set.get() {
            return new_token();
        }
        let place = match cfg!(target_arch = "wasm32") {
            true => "Kept in this browser.",
            false => "Kept on this computer.",
        };
        let remove = button("Remove", false, || {
            settings().mapbox.update(|mapbox| mapbox.token = None);
        });
        let saved = row("Token saved", move || place.to_owned()).child(remove);
        let saved = checked(saved, || true);
        let part = |name: &'static str, says: &'static str, of: fn(&mut Mapbox) -> &mut bool| {
            let on = move || mapbox.with(|mapbox| *of(&mut mapbox.clone()));
            let turn = move || {
                mapbox.update(|mapbox| {
                    let on = of(mapbox);
                    *on = !*on;
                });
            };
            row(name, move || says.to_owned())
                .border_t_1()
                .border_color(line())
                .child(switch(name, on, turn))
        };
        view()
            .child(saved)
            .child(part("Satellite pictures", "", |mapbox| {
                &mut mapbox.satellite
            }))
            .child(part("Map and buildings", "", |mapbox| &mut mapbox.map))
            .child(part(
                "Trees",
                "In 3D, in the woods and the streets. They may slow the map.",
                |mapbox| &mut mapbox.trees,
            ))
    });
    group("Mapbox", [about, view().child(set)])
}

/// Where a token is pasted: kept once Mapbox took it
fn new_token() -> View {
    let typed = signal(String::new());
    let (asking, refused) = (signal(false), signal(None::<String>));
    let save = Rc::new(move || {
        if asking.get_untracked() {
            return;
        }
        asking.set(true);
        refused.set(None);
        let token = typed.get_untracked();
        spawn(async move {
            let checked = mapbox::check(&token).await;
            asking.set(false);
            match checked {
                Ok(token) => settings()
                    .mapbox
                    .update(|mapbox| mapbox.token = Some(token)),
                Err(why) => refused.set(Some(why)),
            }
        });
    });
    let entered = save.clone();
    view()
        .px(px(14.0))
        .py(px(12.0))
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(
                    field(typed, "mapbox-token")
                        .placeholder("pk.…")
                        .placeholder_color(move || color(look::ink_3()))
                        .on_submit(move |_: &str| entered())
                        .flex_1(),
                )
                .child(button("Save", true, move || save()).disabled(move || asking.get())),
        )
        .child(dynamic(move || {
            if asking.get() {
                let says = note("Asking Mapbox…").text_color(look::ink_2());
                return Some(says.into_element());
            }
            let why = refused.get()?;
            Some(note(why).text_color(look::ERROR).into_element())
        }))
}

/// A field to type in, with what is typed
fn field(typed: Signal<String>, name: &'static str) -> Input {
    input()
        .value(move || typed.get())
        .on_change(move |text: &str| typed.set(text.to_owned()))
        .test_id(name)
        .h(px(30.0))
        .px(px(10.0))
        .rounded(px(look::RADIUS))
        .bg(look::SUNKEN)
        .font_family(look::FONT)
        .text_size(px(13.0))
        .text_color(look::INK)
}

#[cfg(not(target_arch = "wasm32"))]
const DEVELOPER: &str = "https://developer.dji.com/user";

#[cfg(not(target_arch = "wasm32"))]
fn dji(tabs: &Rc<Tabs>) -> View {
    use crate::key::{self, Held, Place, Trouble, Unread};

    let (held, unread) = (global::<Held>(), global::<Unread>());
    let shelf = tabs.shelf.clone();
    let (waiting, reading, refused) = (shelf.waiting, shelf.reading, shelf.refused);
    let about = row("DJI encrypts its recent logs", || {
        "A free App Key from DJI opens them. Each log is asked for once, then opens without a \
         network."
            .to_owned()
    });
    let waits = move || {
        let n = waiting.get();
        let wait = if n == 1 { "waits" } else { "wait" };
        SharedString::from(format!("{} {wait} for a key", count(n)))
    };
    let again = shelf.clone();
    let says = move || match (reading.get(), refused.get()) {
        (Some((at, of)), _) => format!("Opening {at} of {of}"),
        (None, _) if key::trouble() == Some(Trouble::Refused) => {
            "Another key is needed.".to_owned()
        }
        (None, _) if key::trouble().is_some() => {
            let trouble = key::trouble().map(|trouble| trouble.to_string());
            format!("{}. Try again later.", trouble.unwrap_or_default())
        }
        (None, Some(why)) => why,
        (None, None) if key::is_set() => "Asks DJI for the keys.".to_owned(),
        (None, None) if waiting.get() == 1 => "It opens once an App Key is saved.".to_owned(),
        (None, None) => "They open once an App Key is saved.".to_owned(),
    };
    let ink = move || {
        let wrong = match key::trouble() {
            // Told above, beside the key
            Some(Trouble::Refused) => false,
            Some(_) => true,
            None => refused.with(Option::is_some),
        };
        (wrong && reading.get().is_none()).then_some(look::WARNING)
    };
    let progress = row_of(waits, says, ink).child(when(
        move || key::is_set() && reading.get().is_none(),
        move || {
            let again = again.clone();
            button("Open", false, move || again.read_again())
        },
    ));
    let of = shelf.clone();
    let entry = dynamic(move || match held.get().0 {
        Some(key) => {
            let place = match key.place {
                Place::Keychain => "Kept in the keychain of this computer.",
                Place::Environment => "From the variable DJI_API_KEY.",
                Place::DebugFile => "Kept in a file, as this is a debug build.",
            };
            let ours = key.place != Place::Environment;
            let failed = signal(String::new());
            let told = move || match (failed.get(), key::trouble()) {
                (why, _) if !why.is_empty() => why,
                (_, Some(Trouble::Refused)) if ours => {
                    "DJI refuses this key. Remove it, then save another.".to_owned()
                }
                (_, Some(Trouble::Refused)) => {
                    "DJI refuses this key, from the variable DJI_API_KEY.".to_owned()
                }
                _ => place.to_owned(),
            };
            let is_refused = || key::trouble() == Some(Trouble::Refused);
            let ink =
                move || (is_refused() || !failed.with(String::is_empty)).then_some(look::ERROR);
            let row = row_of("App Key saved", told, ink);
            let row = match key.place {
                Place::Environment => row,
                _ => row.child(button("Remove", false, move || {
                    drop(spawn(async move {
                        if let Err(why) = key::remove().await {
                            failed.set(why);
                        }
                    }));
                })),
            };
            checked(row, move || !is_refused())
        }
        None => new_key(&of),
    });
    let again = shelf.clone();
    let lost = dynamic(move || {
        let why = unread.get().0?;
        let again = again.clone();
        let row = row_of(
            "The App Key can't be read",
            move || why.clone(),
            || Some(look::WARNING),
        )
        .child(button("Try again", false, move || again.load_key()));
        let mark = icon(icons::WARNING)
            .ml(px(14.0))
            .size(px(18.0))
            .text_color(look::WARNING);
        let row = marked(mark, row).border_b_1().border_color(line());
        Some(row.into_element())
    });
    page([
        group("", [about, view().child(lost).child(entry)]),
        group("", [progress]).style_when(
            move || waiting.get() == 0 && reading.get().is_none(),
            |s| s.hidden(),
        ),
    ])
}

/// How to get a key, and where to paste it
#[cfg(not(target_arch = "wasm32"))]
fn new_key(shelf: &Rc<crate::shelf::Shelf>) -> View {
    use crate::key::Entry;

    let (typed, entry) = (signal(String::new()), global::<Entry>());
    if matches!(entry.get_untracked(), Entry::Refused(_)) {
        entry.set(Entry::Typed);
    }
    let shelf = shelf.clone();
    let save = Rc::new(move || {
        if entry.get_untracked() == Entry::Asking {
            return;
        }
        entry.set(Entry::Asking);
        let (keyed, typed) = (shelf.clone(), typed.get_untracked());
        // The app's, for the key to be kept though the window closes: nothing of the window after
        shelf.spawn(async move {
            match crate::key::save(typed).await {
                Ok(()) => {
                    entry.set(Entry::Typed);
                    keyed.read_again();
                }
                Err(why) => entry.set(Entry::Refused(why)),
            }
        });
    });
    let entered = save.clone();
    let steps = [
        "1. Sign in on DJI Developer.",
        "2. Create an app, of the type Open API.",
        "3. Copy its App Key and paste it here.",
    ];
    view()
        .px(px(14.0))
        .py(px(12.0))
        .gap(px(12.0))
        .child(
            view()
                .gap(px(3.0))
                .children(steps.map(|step| text(step).text_color(look::ink_2()))),
        )
        .child(view().flex_row().child(link("Open DJI Developer", || {
            drop(open_url(DEVELOPER));
        })))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(
                    field(typed, "app-key")
                        .placeholder("App Key")
                        .placeholder_color(move || color(look::ink_3()))
                        .on_submit(move |_: &str| entered())
                        .flex_1(),
                )
                .child(
                    button("Save", true, move || save())
                        .disabled(move || entry.get() == Entry::Asking),
                ),
        )
        .child(dynamic(move || {
            let (says, ink) = match entry.get() {
                Entry::Typed => return None,
                Entry::Asking => ("Asking DJI…".to_owned(), look::ink_2()),
                Entry::Refused(why) => (why, look::ERROR),
            };
            Some(note(says).text_color(ink).into_element())
        }))
}

/// The flights that go with the page
fn in_memory(tabs: &Rc<Tabs>) -> View {
    let stats = tabs.shelf.stats;
    let flights = move || SharedString::from(count(stats.with(|s| s.total.flights as usize)));
    page([group(
        "",
        [row(flights, || {
            "Nothing is saved. They go when you close or reload this page.".to_owned()
        })],
    )])
}

fn a_library(tabs: &Rc<Tabs>, path: &Path, page_shown: Signal<Page>) -> View {
    let Some(place) = tabs.libraries.place(path) else {
        return in_memory(tabs);
    };
    if let Some(on) = place.on.clone() {
        let (tabs, state, current) = (tabs.clone(), tabs.shelf.state, tabs.libraries.current);
        return view().child(dynamic(move || {
            state.get();
            current.get();
            untracked(|| server_pages::a_library(&tabs, &place, &on, page_shown))
        }));
    }
    #[cfg(target_arch = "wasm32")]
    return in_memory(tabs);
    #[cfg(not(target_arch = "wasm32"))]
    a_folder(tabs, place, page_shown)
}

/// The library of a folder
#[cfg(not(target_arch = "wasm32"))]
fn a_folder(tabs: &Rc<Tabs>, place: Place, page_shown: Signal<Page>) -> View {
    let (tabs, current, state) = (tabs.clone(), tabs.libraries.current, tabs.shelf.state);
    let path = place.path.clone();
    // Drawn again once it is the one shown, or doesn't open
    let how = computed(move || {
        let on = current.with(|current| *current == path);
        on.then(|| {
            matches!(state.get(), State::Open)
                .then_some(())
                .ok_or(state.get())
        })
    });
    view().child(dynamic(move || {
        let how = how.get();
        untracked(|| {
            let about = match &how {
                Some(Ok(())) => open_library(&tabs),
                Some(Err(State::Closed(error))) => vec![group(
                    "Library",
                    [row(place.name.clone(), {
                        let says = told(error);
                        move || says.clone()
                    })],
                )],
                Some(Err(_)) => vec![group("Library", [row(place.name.clone(), plain)])],
                None => {
                    let (of, path) = (tabs.clone(), place.path.clone());
                    let open = button("Open it", false, move || libraries::switch(&of, &path));
                    let says = || "Another library is shown for now.".to_owned();
                    vec![group(
                        "Library",
                        [row(place.name.clone(), says).child(open)],
                    )]
                }
            };
            let shown = place.path.clone();
            let show = button(SHOW, false, move || drop(reveal_path(shown.clone())));
            let path = place.path.display().to_string();
            let mut groups = about;
            let mut place_rows = vec![row(path, plain).child(show)];
            if let Some(Ok(())) = how {
                place_rows.push(copying(&tabs, &place.path));
            }
            groups.push(group("Place", place_rows));
            groups.push(removal(
                &tabs,
                &place,
                page_shown,
                matches!(how, Some(Ok(()))),
            ));
            page(groups)
        })
    }))
}

#[cfg(not(target_arch = "wasm32"))]
const SHOW: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else {
    "Show the folder"
};

/// The name and what is kept of the library shown
#[cfg(not(target_arch = "wasm32"))]
fn open_library(tabs: &Rc<Tabs>) -> Vec<View> {
    let shelf = tabs.shelf.clone();
    let Some(held) = shelf.held() else {
        return Vec::new();
    };
    let stats = shelf.stats;
    let flights =
        move || SharedString::from(count(stats.with(|stats| stats.total.flights as usize)));
    let about: Signal<Option<About>> = signal(None);
    let asked = held.clone();
    drop(spawn(async move {
        if let Ok(told) = asked.about().await {
            about.set(Some(told));
        }
    }));
    let name = shelf.name.get_untracked();
    // Apart from the field, whose signal goes with the page
    let last = Rc::new(RefCell::new(name.clone()));
    let kept_name = RefCell::new(name.clone());
    let typed = signal(name);
    let (failed, of, typing) = (shelf.not_renamed, shelf.clone(), last.clone());
    let rename = Rc::new(move || {
        let name = last.borrow().trim().to_owned();
        // It needs one
        if !name.is_empty() && name != *kept_name.borrow() {
            kept_name.replace(name.clone());
            // This library, though another one may be shown by now
            of.rename(held.clone(), name);
        }
    });
    let (entered, left) = (rename.clone(), rename.clone());
    // The page goes before its field is left
    cleanup(move || left());
    let says = move || match failed.get() {
        why if why.is_empty() => "The same on every computer that opens it.".to_owned(),
        why => why,
    };
    let kept = move || {
        let Some(About { size, backup }) = about.get() else {
            return String::new();
        };
        let last = backup.map(|day| format!(" Last backup on {}.", day.strftime("%-d %B %Y")));
        format!(
            "{}.{} One is made before the first change of each day.",
            weight(size),
            last.unwrap_or(" No backup yet.".to_owned())
        )
    };
    let path = tabs.libraries.current.get_untracked();
    vec![group(
        "Library",
        [
            row("Name", says).child(
                field(typed, "library-name")
                    .on_change(move |text: &str| {
                        typed.set(text.to_owned());
                        text.clone_into(&mut typing.borrow_mut());
                    })
                    .on_submit(move |_: &str| entered())
                    .on_blur(move || rename())
                    .w(px(220.0)),
            ),
            row(flights, kept),
            checking(tabs, &path),
        ],
    )]
}

#[cfg(not(target_arch = "wasm32"))]
fn checking(tabs: &Rc<Tabs>, path: &Path) -> View {
    let (tabs, path) = (tabs.clone(), path.to_owned());
    let on = computed(upkeep::on(&tabs, &path, &[Kind::Check, Kind::Adopt]));
    view().child(dynamic(move || {
        if on.get() {
            return upkeep::bar(&tabs);
        }
        let of = tabs.clone();
        let says = || {
            "Reads every log, and tells which are missing or damaged. Changes nothing.".to_owned()
        };
        view()
            .child(
                row("Check the files", says)
                    .child(button("Check", false, move || upkeep::check(&of))),
            )
            .child(upkeep::found(&tabs, &path))
    }))
}

#[cfg(not(target_arch = "wasm32"))]
fn copying(tabs: &Rc<Tabs>, path: &Path) -> View {
    let tabs = tabs.clone();
    let on = computed(upkeep::on(&tabs, path, &[Kind::Copy]));
    view().child(dynamic(move || {
        if on.get() {
            return upkeep::bar(&tabs);
        }
        let (copied, moved) = (tabs.clone(), tabs.clone());
        row("Copy or move", || {
            "All of it: flights, logs, names and notes.".to_owned()
        })
        .child(button("Save a copy", false, move || {
            upkeep::ask_copy(&copied);
        }))
        .child(button("Move", false, move || upkeep::ask_move(&moved)))
    }))
}

/// Off the list, or off the disk: each is confirmed in its place
#[cfg(not(target_arch = "wasm32"))]
fn removal(tabs: &Rc<Tabs>, place: &Place, shown: Signal<Page>, is_open: bool) -> View {
    #[derive(Clone, Copy, PartialEq)]
    enum Sure {
        Unlink,
        Delete,
    }

    let sure: Signal<Option<Sure>> = signal(None);
    let (tabs, place) = (tabs.clone(), place.clone());
    group(
        "Remove",
        [view().child(dynamic(move || {
            if !tabs.libraries.can_remove() {
                let says = || "Another one has to be made or opened first.".to_owned();
                return row("The only library can't be removed", says);
            }
            let (of, path) = (tabs.clone(), place.path.clone());
            let name = match is_open {
                true => tabs.shelf.name.get(),
                false => place.name.clone(),
            };
            let no = button("Cancel", false, move || sure.set(None));
            match sure.get() {
                Some(Sure::Unlink) => {
                    let says = || {
                        "It leaves the list. Its folder stays where it is, and can be opened again."
                            .to_owned()
                    };
                    let yes = button("Unlink", true, move || {
                        folders::unlink(&of, &path);
                        shown.set(Page::Library(of.libraries.current.get_untracked()));
                    });
                    row(format!("Unlink {name}?"), says).child(no).child(yes)
                }
                Some(Sure::Delete) => {
                    let what = folders::holds(&tabs.shelf);
                    let says =
                        move || format!("{what} erased from the disk. This can't be undone.");
                    let yes = button("Delete for good", true, move || {
                        of.dialogs.close();
                        folders::erase(&of, &path);
                    });
                    row(format!("Delete {name}?"), says)
                        .child(no)
                        .child(yes.bg(look::ERROR))
                }
                None => {
                    let unlink = row("Unlink", || {
                        "Leaves the list, the folder stays on the disk.".to_owned()
                    })
                    .child(button("Unlink", false, move || {
                        sure.set(Some(Sure::Unlink))
                    }));
                    let delete = row("Delete", || {
                        "Erases its flights and all its logs.".to_owned()
                    })
                    .border_t_1()
                    .border_color(line())
                    .child(button("Delete", false, move || {
                        sure.set(Some(Sure::Delete))
                    }));
                    // Only what is seen can be erased
                    view().child(unlink).children(is_open.then_some(delete))
                }
            }
        }))],
    )
}

/// `2.4 GB`
pub fn weight(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mega if mega >= 1000.0 => format!("{:.1} GB", mega / 1000.0),
        mega if mega >= 10.0 => format!("{mega:.0} MB"),
        mega if mega >= 1.0 => format!("{mega:.1} MB"),
        mega => format!("{:.0} kB", (mega * 1000.0).ceil()),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::weight;

    #[test]
    fn a_weight_is_read_at_a_glance() {
        assert_eq!(weight(2_400_000_000), "2.4 GB");
        assert_eq!(weight(184_300_000), "184 MB");
        assert_eq!(weight(1_250_000), "1.2 MB");
        assert_eq!(weight(495_411), "496 kB");
        assert_eq!(weight(0), "0 kB");
    }
}
