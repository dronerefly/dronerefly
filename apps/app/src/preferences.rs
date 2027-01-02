//! The window of the settings: its pages at the left. Each setting acts at once.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dronerefly_flight_display::sticks::{StickMode, name as axis};
use dronerefly_flight_display::{Length, Speed};
use nsh_base::{RadioGroupElement, radio_group, tab};
use nsh_core::geometry::Axis;
use nsh_core::prelude::*;

use crate::app::Tabs;
use crate::controls::{self, button};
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
use crate::menu;
use crate::settings::{Theme, settings};
#[cfg(not(target_arch = "wasm32"))]
use crate::shelf::State;
use crate::sounds::{self, Tone};
#[cfg(not(target_arch = "wasm32"))]
use crate::upkeep::{self, Kind};
use crate::{server_pages, servers};

const HEIGHT: f32 = 660.0;
const NAV: f32 = 212.0;
/// How high a button is in the bar of a page
const IN_BAR: f32 = 24.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    General,
    Map,
    Dji,
    /// All of them, by where they are
    Libraries,
    /// One of them, by its folder
    Library(PathBuf),
}

pub fn open(tabs: &Rc<Tabs>, page: Page) {
    let of = tabs.clone();
    tabs.dialogs.show_bare("Settings", false, 860.0, move || {
        window(&of, signal(page.clone()))
    });
}

fn window(tabs: &Rc<Tabs>, page: Signal<Page>) -> View {
    let shelf = &tabs.shelf;
    let waiting = shelf.waiting;
    let item = move |to: Page, path: &'static str, name: &'static str| {
        let of = to.clone();
        let on = move || {
            page.with(|page| match page {
                // Out of the list
                Page::Library(_) => of == Page::Libraries,
                page => *page == of,
            })
        };
        tab()
            .selected(on.clone())
            .accessibility_label(name)
            .flex_row()
            .items_center()
            .flex_none()
            .h(px(32.0))
            .px(px(8.0))
            .gap(px(10.0))
            .rounded(px(look::RADIUS))
            .hover(|s| s.bg(look::hover_unless(on)))
            .focus_visible(look::ring)
            .on_press(move || page.set(to.clone()))
            .child(icon(path).size(px(16.0)).text_color(look::ink_2()))
            .child(
                text(name)
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1u32),
            )
    };
    let mut nav = nsh_base::tabs()
        .orientation(Some(Axis::Vertical))
        .accessibility_label("Pages")
        .indicator_class("left-[10px] right-[10px] rounded-[6px]")
        .indicator_style(|s| s.bg(look::on()))
        .w(px(NAV))
        .flex_none()
        .px(px(10.0))
        .pb(px(12.0))
        .gap(px(2.0))
        .bg(CHROME)
        .border_r_1()
        .border_color(line())
        .child(
            text("Settings")
                .px(px(8.0))
                .line_height(px(52.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(item(Page::General, icons::SETTINGS, "General"))
        .child(item(Page::Map, icons::MAP, "Map"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let waits =
            move || waiting.get() > 0 && (!crate::key::is_set() || crate::key::trouble().is_some());
        let dot = view()
            .size(px(7.0))
            .rounded(px(3.5))
            .bg(look::WARNING)
            .style_when(move || !waits(), |s| s.hidden());
        nav = nav.child(item(Page::Dji, icons::KEY, "DJI key").child(dot));
    }
    let _ = waiting;
    nav = nav.child(item(Page::Libraries, icons::LIBRARY, "Libraries"));
    let at = tabs.clone();
    let title = move || match page.get() {
        Page::General => "General".to_owned(),
        Page::Map => "Map".to_owned(),
        Page::Dji => "DJI key".to_owned(),
        Page::Libraries => "Libraries".to_owned(),
        Page::Library(path) => name_at(&at, &path),
    };
    let (of, added, dialogs) = (tabs.clone(), tabs.clone(), tabs.dialogs);
    let shown = dynamic(move || {
        let shown = page.get();
        untracked(|| match shown {
            Page::General => general(),
            Page::Map => map(),
            #[cfg(not(target_arch = "wasm32"))]
            Page::Dji => dji(&of),
            #[cfg(target_arch = "wasm32")]
            Page::Dji => view(),
            Page::Libraries => all_libraries(&of, page),
            Page::Library(path) => a_library(&of, &path, page),
        })
    });
    let bar = view()
        .flex_row()
        .items_center()
        .flex_none()
        .h(px(52.0))
        .pl(px(24.0))
        .pr(px(12.0))
        .child(when(
            move || page.with(|page| matches!(page, Page::Library(_))),
            move || {
                icon_button(icons::LEFT, "Back to libraries", move || {
                    page.set(Page::Libraries);
                })
                .ml(px(-10.0))
                .mr(px(4.0))
            },
        ))
        .child(
            text(move || SharedString::from(title()))
                .flex_1()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(when(
            move || page.with(|page| *page == Page::Libraries),
            move || adds(&added),
        ))
        .child(icon_button(icons::CLOSE, "Close settings", move || {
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

pub fn group(name: impl Into<SharedString>, rows: impl IntoIterator<Item = View>) -> View {
    let name = name.into();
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
                .rounded(px(look::FRAME))
                .border_1()
                .border_color(line())
                .bg(CONTENT)
                // The ground of a row pointed at, within the round corners
                .overflow_hidden()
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
        .rounded(px(look::RADIUS + 2.0))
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
    let quiet = settings().quiet;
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
    let lengths = [(Length::Meters, "Meters"), (Length::Feet, "Feet")];
    let modes = StickMode::ALL.into_iter().zip(["1", "2", "3", "4"]);
    let says = move || {
        let [left, right] = sticks
            .get()
            .axes()
            .map(|[x, y]| format!("{} and {}", axis(y), axis(x)).to_lowercase());
        format!("Left stick: {left}. Right stick: {right}.")
    };
    let groups = [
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
            "Notifications",
            [
                row("Show confirmations", || {
                    "Show a message when a task finishes. Errors always show.".to_owned()
                })
                .child(switch(
                    "Show confirmations",
                    move || !quiet.get(),
                    move || quiet.update(|quiet| *quiet = !*quiet),
                )),
                row("Play sounds", || {
                    "Play a sound when a task finishes or fails.".to_owned()
                })
                .child(switch(
                    "Notification sounds",
                    move || !silent.get(),
                    move || {
                        silent.update(|silent| *silent = !*silent);
                        // What was just asked for
                        sounds::play(Tone::Done);
                    },
                )),
            ],
        ),
        group(
            "Privacy",
            [
                row("Hide serial numbers", || {
                    "Shortened in the app and removed from exports. Original logs keep them."
                        .to_owned()
                })
                .child(switch(
                    "Hide serial numbers",
                    move || serials.get(),
                    move || serials.update(|hide| *hide = !*hide),
                )),
                row("Exclude images from exports", || {
                    "Some logs contain photos that may show people. Original logs keep them."
                        .to_owned()
                })
                .child(switch(
                    "Exclude images from exports",
                    move || no_images.get(),
                    move || no_images.update(|out| *out = !*out),
                )),
            ],
        ),
    ];
    #[cfg(not(target_arch = "wasm32"))]
    let groups = groups.into_iter().chain(updates());
    page(groups)
}

/// None while the app has nowhere to look
#[cfg(not(target_arch = "wasm32"))]
fn updates() -> Option<View> {
    let none = settings().no_updates;
    crate::updates::has().then(|| {
        group(
            "Updates",
            [row("Check for updates at startup", || {
                "No information about you or your flights is sent.".to_owned()
            })
            .child(switch(
                "Check for updates at startup",
                move || !none.get(),
                move || none.update(|none| *none = !*none),
            ))],
        )
    })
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
            "3D buildings",
            [
                row("Windows", || {
                    "Show windows on buildings, lit at night.".to_owned()
                })
                .child(switch(
                    "Windows",
                    move || look.get().windows,
                    move || look.update(|look| look.windows = !look.windows),
                )),
                row("Shadows", || "Turn off if the map is slow.".to_owned()).child(switch(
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
    let about = row("Mapbox account", || {
        "Sharper imagery, more detailed buildings, and trees. Without a token, the map uses open \
         data."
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
            true => "Stored in this browser.",
            false => "Stored on this computer.",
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
            .child(part("Satellite imagery", "", |mapbox| {
                &mut mapbox.satellite
            }))
            .child(part("Map and buildings", "", |mapbox| &mut mapbox.map))
            .child(part(
                "Trees",
                "3D trees in forests and streets. May slow down the map.",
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
                let says = note("Checking token…").text_color(look::ink_2());
                return Some(says.into_element());
            }
            let why = refused.get()?;
            Some(note(why).text_color(look::ERROR).into_element())
        }))
}

/// A field to type in, with what is typed
fn field(typed: Signal<String>, name: &'static str) -> Input {
    controls::field()
        .value(move || typed.get())
        .on_change(move |text: &str| typed.set(text.to_owned()))
        .test_id(name)
        .h(px(30.0))
}

#[cfg(not(target_arch = "wasm32"))]
const DEVELOPER: &str = "https://developer.dji.com/user";

#[cfg(not(target_arch = "wasm32"))]
fn dji(tabs: &Rc<Tabs>) -> View {
    use crate::key::{self, Held, Place, Trouble, Unread};

    let (held, unread) = (global::<Held>(), global::<Unread>());
    let shelf = tabs.shelf.clone();
    let (waiting, reading, refused) = (shelf.waiting, shelf.reading, shelf.refused);
    let about = row("Encrypted DJI logs", || {
        "Recent DJI logs are encrypted and need a free App Key from DJI. Each log needs a network \
         connection only the first time."
            .to_owned()
    });
    let waits = move || {
        let n = waiting.get();
        SharedString::from(format!("{} waiting for a key", count(n)))
    };
    let again = shelf.clone();
    let says = move || match (reading.get(), refused.get()) {
        (Some((at, of)), _) => format!("Opening {at} of {of}"),
        (None, _) if key::trouble() == Some(Trouble::Refused) => {
            "A different key is required.".to_owned()
        }
        (None, _) if key::trouble().is_some() => {
            let trouble = key::trouble().map(|trouble| trouble.to_string());
            format!("{}. Try again later.", trouble.unwrap_or_default())
        }
        (None, Some(why)) => why,
        (None, None) if key::is_set() => "Get the decryption keys from DJI.".to_owned(),
        (None, None) if waiting.get() == 1 => "Save an App Key to open it.".to_owned(),
        (None, None) => "Save an App Key to open them.".to_owned(),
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
                Place::Keychain => "Stored in the system keychain.",
                Place::Environment => "Set by the DJI_API_KEY environment variable.",
                Place::DebugFile => "Stored in a file (debug build).",
            };
            let ours = key.place != Place::Environment;
            let failed = signal(String::new());
            let told = move || match (failed.get(), key::trouble()) {
                (why, _) if !why.is_empty() => why,
                (_, Some(Trouble::Refused)) if ours => {
                    "DJI rejected this key. Remove it and enter another one.".to_owned()
                }
                (_, Some(Trouble::Refused)) => {
                    "DJI rejected the key set by the DJI_API_KEY environment variable.".to_owned()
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
            "Couldn't read the App Key",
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
        "2. Create an app with the Open API type.",
        "3. Copy the App Key and paste it here.",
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
                Entry::Asking => ("Checking key…".to_owned(), look::ink_2()),
                Entry::Refused(why) => (why, look::ERROR),
            };
            Some(note(says).text_color(ink).into_element())
        }))
}

/// Adds a library
fn adds(tabs: &Rc<Tabs>) -> View {
    let of = tabs.clone();
    let place = view().mr(px(6.0));
    if tabs.libraries.served {
        return place;
    }
    // The browser has no folders: there is one way only
    if cfg!(target_arch = "wasm32") {
        let connect = button("Connect to server", false, move || servers::ask(&of));
        return place.child(connect.h(px(IN_BAR)).px(px(10.0)));
    }
    let drawn = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(IN_BAR))
        .pl(px(8.0))
        .pr(px(6.0))
        .bg(look::CONTROL)
        .child(icon(icons::PLUS).size(px(14.0)))
        .child(text("Add"))
        .child(menu::drops());
    place.child(menu::menu_under(drawn, "Add library", false, move || {
        libraries::adding(&of)
    }))
}

/// The name of a library: the one shown may have just another
fn name_at(tabs: &Tabs, path: &Path) -> String {
    let Libraries {
        places, current, ..
    } = tabs.libraries;
    let known = || {
        places.with(|places| {
            let place = places.iter().find(|place| place.path == path)?;
            Some(place.name.clone())
        })
    };
    match current.with(|current| current == path) {
        true => tabs.shelf.name.get(),
        false => known().unwrap_or_else(|| tabs.shelf.name.get()),
    }
}

/// The libraries, those of this computer then those of each server
fn all_libraries(tabs: &Rc<Tabs>, shown: Signal<Page>) -> View {
    let tabs = tabs.clone();
    view().child(dynamic(move || {
        let Libraries {
            places,
            servers,
            served,
            ..
        } = tabs.libraries;
        let line = |place: &Place| a_line(&tabs, place, shown);
        let (there, here): (Vec<_>, Vec<_>) =
            (places.get().into_iter()).partition(|place| place.on.is_some());
        let mut groups = Vec::new();
        if !served {
            let mut lines: Vec<_> = here.iter().map(line).collect();
            // Those in memory
            if lines.is_empty() {
                let name = tabs.shelf.name.get();
                lines.push(line(&Place::new(name, PathBuf::new())));
            }
            groups.push(group(libraries::HERE, lines));
        }
        for server in servers.get() {
            let is_there = |place: &&Place| {
                let on = place.on.as_ref();
                on.is_some_and(|on| on.server == server.address)
            };
            let lines: Vec<_> = there.iter().filter(is_there).map(line).collect();
            groups.push(server_pages::a_server(&tabs, &server, lines));
        }
        page(groups)
    }))
}

/// A library of the list, which opens its page
fn a_line(tabs: &Rc<Tabs>, place: &Place, shown: Signal<Page>) -> View {
    let (of, named, spoken) = (tabs.clone(), tabs.clone(), tabs.clone());
    let paths = [(); 4].map(|()| place.path.clone());
    let [path, name, label, to] = paths;
    let current = tabs.libraries.current;
    let is_shown = computed(move || current.with(|current| *current == path));
    let folder = match place.on {
        Some(_) => String::new(),
        None => place.path.display().to_string(),
    };
    let stats = tabs.shelf.stats;
    let says = move || match (is_shown.get(), libraries::trouble(&of)) {
        (true, Some(trouble)) => trouble.to_owned(),
        (true, None) => {
            let flights = stats.with(|stats| stats.total.flights as usize);
            format!("{}, currently open", count(flights))
        }
        (false, _) => folder.clone(),
    };
    let mark = icon(libraries::icon_of(place, false))
        .ml(px(14.0))
        .size(px(16.0))
        .text_color(look::ink_2());
    let row = row(move || SharedString::from(name_at(&named, &name)), says);
    marked(mark, row)
        .label(move || SharedString::from(name_at(&spoken, &label)))
        .cursor_pointer()
        .hover(|s| s.bg(look::hover()))
        .on_click(move || shown.set(Page::Library(to.clone())))
        .child(
            icon(icons::RIGHT)
                .mr(px(12.0))
                .size(px(14.0))
                .text_color(look::ink_3()),
        )
}

/// The flights that go with the page
fn in_memory(tabs: &Rc<Tabs>) -> View {
    let stats = tabs.shelf.stats;
    let flights = move || SharedString::from(count(stats.with(|s| s.total.flights as usize)));
    page([group(
        "",
        [row(flights, || {
            "Flights aren't saved. They are lost when you close or reload this page.".to_owned()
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
            untracked(|| server_pages::a_library(&tabs, &place, &on))
        }));
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = page_shown;
        in_memory(tabs)
    }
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
                    let open = button("Open", false, move || libraries::switch(&of, &path));
                    let says = || "Not currently open.".to_owned();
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
            groups.push(group("Location", place_rows));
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
    "Show in folder"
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
        why if why.is_empty() => "Shown on every computer that opens this library.".to_owned(),
        why => why,
    };
    let kept = move || {
        let Some(About { size, backup }) = about.get() else {
            return String::new();
        };
        let last = backup.map(|day| format!(" Last backup on {}.", day.strftime("%-d %B %Y")));
        format!(
            "{}.{} Backed up daily, before the first change.",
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
        let says = || "Look for missing or damaged logs. Nothing is changed.".to_owned();
        view()
            .child(
                row("Check files", says).child(button("Check", false, move || upkeep::check(&of))),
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
            "Includes all flights, logs, names and notes.".to_owned()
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
                let says = || "Create or open another library first.".to_owned();
                return row("You can't remove your only library", says);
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
                        "The library is removed from the list. The folder stays on your disk and \
                         can be opened again."
                            .to_owned()
                    };
                    let yes = button("Unlink", true, move || {
                        folders::unlink(&of, &path);
                        shown.set(Page::Libraries);
                    });
                    row(format!("Unlink {name}?"), says).child(no).child(yes)
                }
                Some(Sure::Delete) => {
                    let what = folders::holds(&tabs.shelf);
                    let says = move || format!("{what} permanently deleted. This can't be undone.");
                    let yes = button("Delete permanently", true, move || {
                        of.dialogs.close();
                        folders::erase(&of, &path);
                    });
                    row(format!("Delete {name}?"), says)
                        .child(no)
                        .child(yes.bg(look::ERROR))
                }
                None => {
                    let unlink = row("Unlink", || {
                        "Remove the library from the list. The folder stays on your disk."
                            .to_owned()
                    })
                    .child(button("Unlink", false, move || {
                        sure.set(Some(Sure::Unlink))
                    }));
                    let delete = row("Delete", || {
                        "Permanently delete the library, with all flights and logs.".to_owned()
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
