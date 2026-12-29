//! The window: the flights, those open as tabs, and the one shown.

use std::rc::Rc;
use std::sync::Arc;

use dronerefly_model::Flight;
use dronerefly_session::Direction;
use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::desktop::{title_bar, window as app_window};
use nsh_core::prelude::*;

use crate::flight::{Opened, flight};
use crate::flights::{self, Entry};
use crate::icons::{self, icon, logo};
use crate::list::{self, list, mark};
use crate::look::{self, CHROME, CONTENT, FONT, INK, icon_button, line};
use crate::menu::Dialogs;
use crate::opening::{self, Opening};
use crate::overview::overview;

const BAR: f32 = 40.0;

const INTER: &[u8] = crate::map::INTER;
const MONO: &[u8] =
    include_bytes!("../../../crates/dronerefly-flight-views/assets/fonts/GeistMono-Variable.ttf");

/// The flights, and those open
pub struct Tabs {
    pub flights: Signal<Vec<Rc<Entry>>>,
    open: Signal<Vec<Rc<Opened>>>,
    /// The flight shown; none for the overview
    pub shown: Signal<Option<usize>>,
    list: Signal<bool>,
    pub dialogs: Dialogs,
    pub opening: Opening,
    pub owner: Owner,
}

impl Tabs {
    /// Puts the flight of a log in the list, unless it is there: whether it is new
    pub fn add(&self, file: &str, flight: Arc<Flight>) -> (Rc<Entry>, bool) {
        let flights = self.flights.get_untracked();
        if let Some(known) = flights.iter().find(|entry| entry.is_of(&flight)) {
            return (known.clone(), false);
        }
        let id = flights.iter().map(|entry| entry.id + 1).max();
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        let name = if name.is_empty() { file } else { name };
        let entry = Rc::new(Entry::new(id.unwrap_or(0), name.to_owned(), flight));
        self.flights.update(|flights| {
            flights.push(entry.clone());
            flights::sort(flights);
        });
        (entry, true)
    }

    /// Shows a flight, in its tab when it has one
    pub fn open(&self, entry: &Rc<Entry>) {
        let known = |open: &Vec<Rc<Opened>>| open.iter().any(|tab| tab.entry.id == entry.id);
        if !self.open.with_untracked(known) {
            // What a tab keeps lives as long as the window, not as the row that opened it
            let tab = self.owner.run(|| Opened::new(entry));
            self.open.update(|open| open.push(tab));
        }
        self.show(Some(entry.id));
    }

    fn show(&self, id: Option<usize>) {
        if let Some(before) = self.current().filter(|tab| Some(tab.entry.id) != id) {
            before.player.pause();
        }
        self.shown.set(id);
    }

    fn close(&self, id: usize) {
        let Some(at) = self
            .open
            .with_untracked(|open| open.iter().position(|tab| tab.entry.id == id))
        else {
            return;
        };
        if self.shown.get_untracked() == Some(id) {
            // Its neighbor, the one before it if there is one
            let next = self.open.with_untracked(|open| {
                let beside = at.checked_sub(1).unwrap_or(at + 1);
                open.get(beside).map(|tab| tab.entry.id)
            });
            self.show(next);
        }
        self.open.update(|open| {
            open.remove(at);
        });
    }

    fn current(&self) -> Option<Rc<Opened>> {
        let id = self.shown.get_untracked()?;
        self.open
            .with_untracked(|open| open.iter().find(|tab| tab.entry.id == id).cloned())
    }
}

/// The root of the app
#[component]
pub fn App() -> impl IntoElement {
    for font in [INTER, MONO] {
        // Without it the texts take the system's
        drop(register_font(font));
    }
    let tabs = Rc::new(Tabs {
        flights: signal(flights::all()),
        open: signal(Vec::new()),
        shown: signal(None),
        list: signal(true),
        dialogs: Dialogs::new(),
        opening: Opening::new(),
        owner: Owner::current(),
    });
    if let Some(first) = tabs
        .flights
        .with_untracked(|flights| flights.first().cloned())
    {
        tabs.open(&first);
    }
    app_window()
        .id("main")
        .title("DroneRefly")
        .attributes(attributes())
        .content(move || content(&tabs))
}

/// The app draws the bar of its window, around the system's buttons
fn attributes() -> WindowAttributes {
    let mut bar = TitleBarOptions::default();
    bar.style = TitleBarStyle::Hidden;
    bar.height = Some(px(BAR));
    let mut attributes = WindowAttributes::default();
    attributes.title_bar = Some(bar);
    attributes
}

fn content(tabs: &Rc<Tabs>) -> View {
    keys(tabs);
    let open = tabs.open;
    let (shown, listed, dialogs) = (tabs.shown, tabs.list, tabs.dialogs);
    opening::receive(view(), tabs)
        .flex_1()
        .bg(CONTENT)
        .font_family(FONT)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(INK)
        .child(bar(tabs))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .flex_row()
                .child(list(tabs).style_when(move || !listed.get(), |s| s.hidden()))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.0))
                                .style_when(move || shown.get().is_some(), |s| s.hidden())
                                .child(overview(tabs)),
                        )
                        // Each stays as it was while another one shows
                        .child(each(
                            move || open.get(),
                            |tab| tab.entry.id,
                            move |tab, _| {
                                let tab = tab.get_untracked();
                                let id = tab.entry.id;
                                flight(&tab, dialogs)
                                    .style_when(move || shown.get() != Some(id), |s| s.hidden())
                            },
                        )),
                ),
        )
        .child(opening::layer(tabs))
        .child(dialogs.layer())
}

fn keys(tabs: &Rc<Tabs>) {
    let on = |key: &str, act: fn(&Tabs)| {
        let tabs = tabs.clone();
        on_key(key, move |_| {
            // Not to the flight under it
            if !tabs.dialogs.is_open() {
                act(&tabs);
            }
        });
    };
    let opened = tabs.clone();
    on_key("mod+o", move |_| opening::pick(&opened));
    fn with(tabs: &Tabs, act: impl Fn(&Rc<Opened>)) {
        if let Some(tab) = tabs.current() {
            act(&tab);
        }
    }
    on("space", |tabs| with(tabs, |tab| tab.player.toggle()));
    on("left", |tabs| with(tabs, |tab| tab.player.skip(-10.0)));
    on("right", |tabs| with(tabs, |tab| tab.player.skip(10.0)));
    on("shift+left", |tabs| {
        with(tabs, |tab| tab.player.step(Direction::Previous));
    });
    on("shift+right", |tabs| {
        with(tabs, |tab| tab.player.step(Direction::Next));
    });
    on("t", |tabs| {
        with(tabs, |tab| tab.short.update(|short| *short = !*short));
    });
    on("0", |tabs| tabs.show(None));
    on("mod+b", |tabs| tabs.list.update(|shown| *shown = !*shown));
    on("w", |tabs| {
        if let Some(id) = tabs.shown.get_untracked() {
            tabs.close(id);
        }
    });
    for index in 0..9 {
        let tabs = tabs.clone();
        on_key(&(index + 1).to_string(), move |_| {
            if !tabs.dialogs.is_open() {
                with(&tabs, |tab| tab.show(index));
            }
        });
    }
    let dialogs = tabs.dialogs;
    on_key("escape", move |_| dialogs.close());
}

fn bar(tabs: &Rc<Tabs>) -> View {
    let (listed, shown, open) = (tabs.list, tabs.shown, tabs.open);
    let adding = tabs.clone();
    let library = view()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(8.0))
        .pl(move || px(title_bar().left.0.max(14.0)))
        .pr(px(8.0))
        .style_when(move || listed.get(), |s| s.w(px(list::WIDTH)))
        .child(logo().size(px(20.0)))
        .child(
            text("This session")
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1u32),
        )
        .child(view().flex_1())
        .child(icon_button(icons::PLUS, "Add logs", move || {
            opening::pick(&adding);
        }))
        .child(icon_button(icons::SIDE, "Show the list", move || {
            listed.update(|shown| *shown = !*shown);
        }));
    let all = tabs.clone();
    let overview = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .h_full()
        .px(px(13.0))
        .window_drag(false)
        .style_when(move || shown.get().is_none(), |s| s.bg(CONTENT))
        .hover(|s| s.bg(look::hover()))
        .on_press(move || all.show(None))
        .child(
            icon(icons::OVERVIEW)
                .size(px(16.0))
                .text_color(look::ink_2()),
        )
        .child(text("Overview").text_color(look::ink_2()));
    let progress = opening::progress(tabs);
    let tabs = tabs.clone();
    view()
        .flex_row()
        .items_center()
        .h(px(BAR))
        .flex_none()
        .bg(CHROME)
        .pr(move || px(title_bar().right.0))
        .window_drag(true)
        .child(library)
        .child(overview)
        .child(view().w(px(1.0)).h(px(16.0)).bg(line()))
        .child(each(
            move || open.get(),
            |tab| tab.entry.id,
            move |opened, _| tab(&tabs, &opened.get_untracked().entry),
        ))
        .child(view().flex_1())
        .child(progress)
}

fn tab(tabs: &Rc<Tabs>, entry: &Rc<Entry>) -> View {
    let id = entry.id;
    let (shown, picked, closed) = (tabs.shown, tabs.clone(), tabs.clone());
    view()
        .flex_row()
        .items_center()
        .h_full()
        .max_w(px(178.0))
        .flex_shrink_1()
        .pl(px(13.0))
        .pr(px(8.0))
        .gap(px(8.0))
        .window_drag(false)
        .hover(|s| s.bg(look::hover()))
        .style_when(move || shown.get() == Some(id), |s| s.bg(CONTENT))
        .on_press(move || picked.show(Some(id)))
        .child(mark(entry, 22.0))
        .child(
            text(entry.title.clone())
                .flex_shrink_1()
                .number_of_lines(1u32)
                .style_when(
                    move || shown.get() != Some(id),
                    |s| s.text_color(look::ink_2()),
                ),
        )
        .child(
            icon_button(icons::CLOSE, "Close", move || closed.close(id))
                .size(px(20.0))
                .test_id("close"),
        )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::time::Duration;

    use nsh_engine::{EngineConfig, Root};
    use nsh_testing::Headless;

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    fn open() -> Headless {
        let mut config = EngineConfig::new(Root::of::<App>());
        config.viewport = size(px(1440.0), px(900.0));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Overview").unwrap();
        app
    }

    #[test]
    fn the_flight_plays_then_pauses() {
        let mut app = open();
        app.press("label:Play").unwrap();
        app.wait_for("label:Pause").unwrap();
        app.press("label:Pause").unwrap();
        app.wait_for("label:Play").unwrap();
    }

    #[test]
    fn a_view_shows_its_panels_and_hides_the_others() {
        let mut app = open();
        app.wait_for("Flight states").unwrap();
        app.press("Path").unwrap();
        app.wait_for("label:Distance").unwrap();
        app.wait_for_gone("Flight states", WAIT).unwrap();
    }

    #[test]
    fn a_flight_opens_in_a_tab_of_its_own_and_closes() {
        let mut app = open();
        app.press("Tip over").unwrap();
        // In the list, and on its tab
        app.wait_for("text:Tip over >> nth=1").unwrap();
        app.press("id:close >> nth=1").unwrap();
        app.wait_for_gone("text:Tip over >> nth=1", WAIT).unwrap();
        app.wait_for("Flight states").unwrap();
    }

    #[test]
    fn a_title_pressed_folds_its_panel() {
        let mut app = open();
        app.wait_for("Video started").unwrap();
        app.press("Events").unwrap();
        app.wait_for_gone("Video started", WAIT).unwrap();
    }

    #[test]
    fn a_panel_is_added_to_a_view_and_removed() {
        let mut app = open();
        app.press("label:Path").unwrap();
        app.wait_for("label:Distance").unwrap();
        app.press("label:Add a panel").unwrap();
        app.press("label:Voltage").unwrap();
        app.wait_for("Path *").unwrap();
        app.wait_for("id:voltage").unwrap();
        app.press("label:View").unwrap();
        app.press("label:Reset to the original").unwrap();
        app.wait_for_gone("id:voltage", WAIT).unwrap();
    }

    #[test]
    fn a_view_of_ones_own_is_made_named_and_deleted() {
        let mut app = open();
        app.press("label:New view").unwrap();
        app.press("label:Sticks").unwrap();
        app.wait_for("id:remote").unwrap();
        app.press("label:View").unwrap();
        app.press("label:Rename").unwrap();
        app.type_text("id:view-name", " two").unwrap();
        app.press("label:Rename").unwrap();
        app.wait_for("New view two").unwrap();
        app.press("label:View").unwrap();
        app.press("label:Delete").unwrap();
        app.wait_for_gone("New view two", WAIT).unwrap();
    }

    #[test]
    fn the_table_shows_the_records() {
        let mut app = open();
        app.press("label:Data").unwrap();
        app.wait_for("id:frames").unwrap();
        app.wait_for("Time").unwrap();
        app.press("label:Rows").unwrap();
        app.press("label:1 Hz").unwrap();
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        std::path::Path::new(folder).join(name)
    }

    #[test]
    fn a_log_opens_in_its_tab_once() {
        let mut app = open();
        app.on_open_dialog(vec![fixture("v11_spark.txt")]).unwrap();
        app.press("label:Add logs").unwrap();
        // In the list, and on its tab
        app.wait_for("text:v11_spark >> nth=1").unwrap();
        app.wait_for("8 flights").unwrap();
        app.press("label:Add logs").unwrap();
        app.wait_for("8 flights").unwrap();
        app.wait_for_gone("text:v11_spark >> nth=2", WAIT).unwrap();
    }

    #[test]
    fn several_logs_join_the_list_and_say_what_failed() {
        let mut app = open();
        let files = ["v8_phantom3.txt", "README.md", "v11_mavic2.txt"];
        app.on_open_dialog(files.map(fixture).to_vec()).unwrap();
        app.press("label:Add logs").unwrap();
        app.wait_for("2 flights added, 1 of 3 files not opened")
            .unwrap();
        app.press("label:Show the files not opened").unwrap();
        app.wait_for("README.md is not a flight log DroneRefly reads.")
            .unwrap();
        app.wait_for("9 flights").unwrap();
    }

    #[test]
    fn a_search_narrows_the_list() {
        let mut app = open();
        app.wait_for("Tip over").unwrap();
        app.type_text("id:search", "rocky").unwrap();
        app.wait_for("1 flight").unwrap();
        app.wait_for_gone("Tip over", WAIT).unwrap();
    }
}
