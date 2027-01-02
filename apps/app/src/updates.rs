//! Newer versions of the app on the desktop: NSH finds, downloads and installs them, and a button in
//! the bar tells there is one. On the web, loading the page again is enough.

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use nsh_core::prelude::*;
use nsh_core::runtime::{
    UpdatePrompt, UpdatePromptOptions, prompt_for_update, set_update_presenter,
};

use crate::controls::{button, done, switch};
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, ON_ACCENT, RADIUS, ring, small};
use crate::menu::Dialogs;
use crate::settings::settings;

type Doing = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// A newer version, and what can be done with it
trait Update {
    fn version(&self) -> String;
    /// The one that runs
    fn current(&self) -> String;
    /// What changed, as in our changelogs
    fn notes(&self) -> Option<String>;
    /// Else the user does it, from its page
    fn can_install(&self) -> bool;
    /// Whether the next ones are installed without asking
    fn is_automatic(&self) -> bool;
    fn set_automatic(&self, automatic: bool);
    fn skip(&self);
    /// Tells the bytes received, and how many there are when it is known
    fn download(&self, told: Box<dyn Fn(u64, Option<u64>)>) -> Doing;
    fn restart(&self) -> Doing;
    fn install_on_quit(&self) -> Doing;
    fn open_page(&self);
}

/// The very same one
impl PartialEq for dyn Update {
    fn eq(&self, other: &dyn Update) -> bool {
        std::ptr::addr_eq(self, other)
    }
}

impl Update for UpdatePrompt {
    fn version(&self) -> String {
        self.version.clone()
    }

    fn current(&self) -> String {
        self.current_version.clone()
    }

    fn notes(&self) -> Option<String> {
        self.notes.clone().filter(|notes| !notes.trim().is_empty())
    }

    fn can_install(&self) -> bool {
        self.can_install
    }

    fn is_automatic(&self) -> bool {
        self.automatic
    }

    fn set_automatic(&self, automatic: bool) {
        UpdatePrompt::set_automatic(self, automatic);
    }

    fn skip(&self) {
        UpdatePrompt::skip(self);
    }

    fn download(&self, told: Box<dyn Fn(u64, Option<u64>)>) -> Doing {
        Box::pin(UpdatePrompt::download(self, told))
    }

    fn restart(&self) -> Doing {
        Box::pin(self.install_and_restart())
    }

    fn install_on_quit(&self) -> Doing {
        Box::pin(UpdatePrompt::install_on_quit(self))
    }

    fn open_page(&self) {
        drop(spawn(self.open_url()));
    }
}

#[derive(Clone, PartialEq)]
enum Stage {
    Found,
    Downloading(u64, Option<u64>),
    Ready,
    Installing,
    Failed(String),
}

/// The newer version, and how far it is
pub struct Updates {
    found: Signal<Option<Rc<dyn Update>>>,
    stage: Signal<Stage>,
    /// The user asked: what is found is shown at once
    asked: Cell<bool>,
    dialogs: Dialogs,
    /// Of the window: a download goes on once its dialog is closed
    owner: Owner,
}

/// Whether the app knows where its newer versions are: `nsh.json` tells it, once they are published.
/// Without it a check would say that the app is up to date, whether it is or not.
pub fn has() -> bool {
    cfg!(test) || names_a_source(include_str!("../nsh.json"))
}

fn names_a_source(package: &str) -> bool {
    let package: serde_json::Value = serde_json::from_str(package).unwrap_or_default();
    package.get("updater").is_some()
}

impl Updates {
    pub fn new(dialogs: Dialogs) -> Rc<Updates> {
        Rc::new(Updates {
            found: signal(None),
            stage: signal(Stage::Found),
            asked: Cell::new(false),
            dialogs,
            owner: Owner::current(),
        })
    }

    /// Looks for one as the app starts
    pub fn start(self: &Rc<Self>) {
        if !has() {
            return;
        }
        // In place of NSH's window, which comes over the app
        let updates = self.clone();
        set_update_presenter(move |update| {
            updates.take(Rc::new(update.clone()));
            true
        });
        if !settings().no_updates.get_untracked() {
            spawn(prompt_for_update(
                UpdatePromptOptions::default().quiet(true),
            ));
        }
    }

    /// The user asks, and is told what was found. NSH tells them when there is none.
    pub fn ask(self: &Rc<Self>) {
        if self.found.with_untracked(Option::is_some) {
            return self.show();
        }
        self.asked.set(true);
        let updates = self.clone();
        self.owner.run(|| {
            spawn(async move {
                prompt_for_update(UpdatePromptOptions::default()).await;
                updates.asked.set(false);
            })
        });
    }

    fn take(self: &Rc<Self>, update: Rc<dyn Update>) {
        // One that is on its way isn't lost for another
        let is_new = self
            .stage
            .with_untracked(|stage| matches!(stage, Stage::Found | Stage::Failed(_)));
        if is_new {
            self.stage.set(Stage::Found);
            self.found.set(Some(update));
        }
        if self.asked.take() {
            self.show();
        }
    }

    /// Does something with it that may fail, then goes to `next`: none when nothing is left to do
    fn run(self: &Rc<Self>, doing: Doing, next: Option<Stage>) {
        let updates = self.clone();
        self.owner.run(|| {
            spawn(async move {
                match (doing.await, next) {
                    (Err(why), _) => updates.stage.set(Stage::Failed(why)),
                    (Ok(()), Some(next)) => updates.stage.set(next),
                    (Ok(()), None) => updates.leave(),
                }
            })
        });
    }

    /// Nothing more to tell of it
    fn leave(&self) {
        if self.dialogs.is_named(TITLE) {
            self.dialogs.close();
        }
        self.found.set(None);
    }

    fn download(self: &Rc<Self>, update: &Rc<dyn Update>) {
        let stage = self.stage;
        stage.set(Stage::Downloading(0, None));
        let told = move |received, total| stage.set(Stage::Downloading(received, total));
        self.run(update.download(Box::new(told)), Some(Stage::Ready));
    }

    fn show(self: &Rc<Self>) {
        let Some(update) = self.found.get_untracked() else {
            return;
        };
        let updates = self.clone();
        self.dialogs
            .show(TITLE, 480.0, move || content(&updates, &update));
    }
}

const TITLE: &str = "Update available";

/// In the bar of the window, while there is a newer version
pub fn mark(updates: &Rc<Updates>) -> AnyElement {
    let (found, stage) = (updates.found, updates.stage);
    let updates = updates.clone();
    when(
        move || found.with(Option::is_some),
        move || {
            let updates = updates.clone();
            let says = move || {
                SharedString::from(match stage.get() {
                    Stage::Downloading(received, Some(total)) if total > 0 => {
                        format!("{}%", received * 100 / total)
                    }
                    Stage::Downloading(..) => "Downloading…".to_owned(),
                    Stage::Ready | Stage::Installing => "Restart".to_owned(),
                    Stage::Found | Stage::Failed(_) => "Update".to_owned(),
                })
            };
            let drawn = icon(icons::UPDATE).size(px(14.0)).text_color(ON_ACCENT);
            let button = nsh_base::button()
                .accessibility_label(TITLE)
                .on_press(move || updates.show())
                .cursor_pointer()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(px(5.0))
                .h(px(24.0))
                .pl(px(7.0))
                .pr(px(10.0))
                .rounded(px(RADIUS))
                .bg(ACCENT)
                .focus_visible(|s| {
                    let inside = px(-3.0);
                    ring(s).outline_color(ON_ACCENT).outline_offset(inside)
                })
                .child(drawn)
                .child(
                    text(says)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(ON_ACCENT),
                );
            view().mr(px(6.0)).window_drag(false).child(button)
        },
    )
    .into_element()
}

fn content(updates: &Rc<Updates>, update: &Rc<dyn Update>) -> View {
    let says = format!(
        "DroneRefly {} is available. You have {}.",
        update.version(),
        update.current()
    );
    let notes = update.notes().map(|notes| {
        scroll()
            .max_h(px(280.0))
            .border_1()
            .border_color(look::line())
            .rounded(px(RADIUS))
            .child(
                view()
                    .px(px(14.0))
                    .py(px(12.0))
                    .gap(px(6.0))
                    .children(written(&notes)),
            )
    });
    let automatic = signal(update.is_automatic());
    let set = update.clone();
    let automatic = update.can_install().then(|| {
        let name = "Install updates automatically";
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(text(name))
            .child(switch(
                name,
                move || automatic.get(),
                move || {
                    automatic.update(|on| *on = !*on);
                    set.set_automatic(automatic.get_untracked());
                },
            ))
    });
    let (stage, updates, update) = (updates.stage, updates.clone(), update.clone());
    view()
        .px(px(20.0))
        .pb(px(18.0))
        .gap(px(14.0))
        .child(text(says).text_color(look::ink_2()))
        .children(notes)
        .children(automatic)
        .child(dynamic(move || actions(&updates, &update, stage.get())))
}

/// The headings, lists and paragraphs of our changelogs. NSH has a view for such documents, but it
/// would be built in the web app too, with the formulas and the code it can show: NSH looks for its
/// name in the sources, whatever they are built for.
fn written(notes: &str) -> Vec<View> {
    let lines = notes.lines().map(str::trim).filter(|line| !line.is_empty());
    let lines = lines.map(|line| {
        let plain = |line: &str| line.replace(['`', '*'], "");
        let item = line.strip_prefix("- ").or(line.strip_prefix("* "));
        match item {
            Some(item) => view()
                .flex_row()
                .gap(px(8.0))
                .child(text("•").text_color(look::ink_3()))
                .child(text(plain(item)).flex_1().min_w(px(0.0))),
            None if line.starts_with('#') => {
                let heading = plain(line.trim_start_matches('#').trim());
                view().child(text(heading).font_weight(FontWeight::SEMIBOLD))
            }
            None => view().child(text(plain(line))),
        }
    });
    lines.collect()
}

/// What can be done now, at the bottom of the dialog
fn actions(updates: &Rc<Updates>, update: &Rc<dyn Update>, stage: Stage) -> View {
    let dialogs = updates.dialogs;
    let row = || view().flex_row().items_center().gap(px(8.0));
    let says = |says: String| text(says).flex_1().min_w(px(0.0)).text_color(look::ink_2());
    let (updates, update) = (updates.clone(), update.clone());
    match stage {
        Stage::Found if !update.can_install() => row()
            .justify_end()
            .child(button("Later", false, move || dialogs.close()))
            .child(button("Download", true, move || {
                update.open_page();
                dialogs.close();
            })),
        Stage::Found => {
            let skipped = (updates.clone(), update.clone());
            row()
                .child(button("Skip this version", false, move || {
                    let (updates, update) = &skipped;
                    update.skip();
                    updates.leave();
                }))
                .child(view().flex_1())
                .child(button("Later", false, move || dialogs.close()))
                .child(button("Update", true, move || updates.download(&update)))
        }
        Stage::Downloading(received, total) => {
            let part = match total {
                Some(total) if total > 0 => received as f32 / total as f32,
                _ => 0.0,
            };
            view().gap(px(10.0)).child(done(move || part)).child(
                row()
                    .child(small(progress(received, total)).flex_1().tabular_nums())
                    // It goes on
                    .child(button("Hide", false, move || dialogs.close())),
            )
        }
        Stage::Ready => {
            let later = (updates.clone(), update.clone());
            row()
                .child(says("Ready to install.".to_owned()))
                .child(button("Install on quit", false, move || {
                    let (updates, update) = &later;
                    updates.stage.set(Stage::Installing);
                    updates.run(update.install_on_quit(), None);
                }))
                .child(button("Restart now", true, move || {
                    updates.stage.set(Stage::Installing);
                    updates.run(update.restart(), Some(Stage::Installing));
                }))
        }
        Stage::Installing => row().child(says("Installing…".to_owned())),
        Stage::Failed(why) => row()
            .child(says(format!("Update failed: {why}")))
            .child(button("Try again", true, move || updates.download(&update))),
    }
}

fn progress(received: u64, total: Option<u64>) -> String {
    let size = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1e6);
    match total {
        Some(total) => format!("{} of {}", size(received), size(total)),
        None => size(received),
    }
}

#[cfg(test)]
mod tests {
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;

    /// One whose download fails the first time
    #[derive(Default)]
    struct Fake {
        tried: Cell<bool>,
    }

    impl Update for Fake {
        fn version(&self) -> String {
            "0.2.0".into()
        }

        fn current(&self) -> String {
            "0.1.0".into()
        }

        fn notes(&self) -> Option<String> {
            Some("### Added\n\n- Filter flights by **aircraft**".into())
        }

        fn can_install(&self) -> bool {
            true
        }

        fn is_automatic(&self) -> bool {
            false
        }

        fn set_automatic(&self, _: bool) {}

        fn skip(&self) {}

        fn download(&self, told: Box<dyn Fn(u64, Option<u64>)>) -> Doing {
            let fails = !self.tried.replace(true);
            Box::pin(async move {
                told(1_000_000, Some(4_000_000));
                match fails {
                    true => Err("no network".into()),
                    false => Ok(()),
                }
            })
        }

        fn restart(&self) -> Doing {
            Box::pin(async { Ok(()) })
        }

        fn install_on_quit(&self) -> Doing {
            Box::pin(async { Ok(()) })
        }

        fn open_page(&self) {}
    }

    #[component]
    fn Shown() -> impl IntoElement {
        let dialogs = Dialogs::new();
        let updates = Updates::new(dialogs);
        updates.take(Rc::new(Fake::default()));
        view().child(mark(&updates)).child(dialogs.layer(view))
    }

    fn start() -> Headless {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<Shown>())).unwrap();
        // Nothing comes over the app until the user wants it
        app.wait_for("text:Update").unwrap();
        assert!(!app.shows("DroneRefly 0.2.0 is available. You have 0.1.0."));
        app.press("label:Update available").unwrap();
        app.wait_for("DroneRefly 0.2.0 is available. You have 0.1.0.")
            .unwrap();
        app.wait_for("text:Added").unwrap();
        app.wait_for("text:Filter flights by aircraft").unwrap();
        app
    }

    #[test]
    fn a_newer_version_is_downloaded_then_installed() {
        let mut app = start();
        app.press("label:Update").unwrap();
        app.wait_for("Update failed: no network").unwrap();
        app.press("label:Try again").unwrap();
        app.wait_for("Ready to install.").unwrap();
        app.wait_for("text:Restart").unwrap();
        app.press("label:Install on quit").unwrap();
        // Nothing is left to do
        let wait = std::time::Duration::from_secs(5);
        app.wait_for_gone("label:Update available", wait).unwrap();
        assert!(!app.shows("Ready to install."));
    }

    #[test]
    fn a_version_is_skipped() {
        let mut app = start();
        app.press("label:Skip this version").unwrap();
        let wait = std::time::Duration::from_secs(5);
        app.wait_for_gone("label:Update available", wait).unwrap();
    }

    #[test]
    fn what_is_downloaded_is_told() {
        assert_eq!(progress(3_200_000, Some(18_400_000)), "3.2 MB of 18.4 MB");
        assert_eq!(progress(512_000, None), "0.5 MB");
    }

    #[test]
    fn the_package_tells_whether_it_has_updates() {
        assert!(!names_a_source(r#"{ "version": "0.1.0" }"#));
        let with = r#"{ "updater": { "url": "https://example.com/latest.json" } }"#;
        assert!(names_a_source(with));
        // Ours can be read
        serde_json::from_str::<serde_json::Value>(include_str!("../nsh.json")).unwrap();
    }
}
