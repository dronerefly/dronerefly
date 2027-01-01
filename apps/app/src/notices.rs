//! What the app tells in a corner of the window for a while, and what each offers to do.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use nsh_base::{
    Anchor, ToastManager, ToastMotion, ToastOptions, ToastStackState, ToastTransitionStatus, toast,
    toast_stack,
};
use nsh_core::prelude::*;
use nsh_core::time::now;

use crate::controls;
use crate::icons::{self, icon};
use crate::look::{self, ACCENT, Clicked, ON_ACCENT, icon_button};
use crate::menu::{Dialogs, floating};
use crate::settings::settings;
use crate::sounds::{self, Tone};

/// How long one stays, but for the time the pointer is over them
const STAYS: Duration = Duration::from_secs(8);
/// What their time is counted by
const TICK: Duration = Duration::from_millis(50);
/// How many there are at most, those before being gone
const MOST: usize = 5;
const WIDTH: f32 = 350.0;
/// Milliseconds one takes to come and to go
const MOVES: f32 = 200.0;

/// What a notice offers
#[derive(Clone)]
pub enum More {
    Nothing,
    /// Shows what failed and why, under a title
    Reasons(&'static str, Vec<String>),
    Act(&'static str, Rc<dyn Fn()>),
}

/// What is told, in a few words, and what it is about or what there is to know of it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Says {
    pub title: String,
    pub detail: Option<String>,
    pub tone: Tone,
}

impl Says {
    pub fn tone(self, tone: Tone) -> Says {
        Says { tone, ..self }
    }

    /// All of it in one text
    pub fn whole(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}. {detail}", self.title),
            None => self.title.clone(),
        }
    }
}

impl From<String> for Says {
    fn from(title: String) -> Says {
        Says {
            title,
            detail: None,
            tone: Tone::Done,
        }
    }
}

impl From<&str> for Says {
    fn from(title: &str) -> Says {
        title.to_owned().into()
    }
}

impl<T: Into<String>, D: Into<String>> From<(T, D)> for Says {
    fn from((title, detail): (T, D)) -> Says {
        Says {
            title: title.into(),
            detail: Some(detail.into()),
            tone: Tone::Done,
        }
    }
}

/// Work that goes on: how much is done, from 0 to 1, and what stops it
#[derive(Clone)]
struct Work {
    part: f32,
    stop: Rc<dyn Fn()>,
}

#[derive(Clone)]
struct Notice {
    says: Says,
    more: More,
    work: Option<Work>,
}

/// Whether they say the same
impl PartialEq for Notice {
    fn eq(&self, other: &Self) -> bool {
        let part = |notice: &Notice| notice.work.as_ref().map(|work| work.part);
        self.says == other.says && part(self) == part(other)
    }
}

/// A notice in the window, by its number, and whether it comes, stays or goes
#[derive(Clone, PartialEq)]
struct Shown {
    id: usize,
    status: ToastTransitionStatus,
}

#[derive(Clone)]
pub struct Notices {
    kept: Rc<RefCell<ToastManager<usize, ()>>>,
    shown: Signal<Vec<Shown>>,
    /// What each says now: that of a work changes where it is
    says: Signal<HashMap<usize, Notice>>,
    /// The time left to those whose work ended, which had none before
    left: Rc<RefCell<HashMap<usize, Duration>>>,
    told: Rc<Cell<usize>>,
}

impl Notices {
    pub fn new() -> Notices {
        let motion = ToastMotion::sonner();
        Notices {
            kept: Rc::new(RefCell::new(ToastManager::new(motion))),
            shown: signal(Vec::new()),
            says: signal(HashMap::new()),
            left: Rc::default(),
            told: Rc::default(),
        }
    }

    pub fn say(&self, says: Says, more: More) {
        sound(&says, &more);
        if is_left_out(&says, &more) {
            return announce_for_accessibility(says.whole());
        }
        let work = None;
        self.push(Notice { says, more, work }, Some(STAYS));
    }

    /// One that stays as long as the work it tells of, by its number
    pub fn work(&self, says: Says, part: f32, stop: Rc<dyn Fn()>) -> usize {
        let work = Some(Work { part, stop });
        let more = More::Nothing;
        self.push(Notice { says, more, work }, None)
    }

    /// How far the work is now
    pub fn goes_on(&self, id: usize, says: Says, part: f32) {
        self.says.update(|all| {
            let Some(notice) = all.get_mut(&id) else {
                return;
            };
            if let Some(work) = &mut notice.work {
                work.part = part;
                notice.says = says;
            }
        });
    }

    /// The work ended: its notice tells what came of it, in its place if it is still there
    pub fn ends(&self, id: usize, says: Says, more: More) {
        let is_there = self.kept.borrow().iter().any(|(kept, _, status)| {
            *kept == id && !matches!(status, ToastTransitionStatus::Ending)
        });
        if !is_there {
            return self.say(says, more);
        }
        sound(&says, &more);
        announce_for_accessibility(says.title.clone());
        if is_left_out(&says, &more) {
            return self.dismiss(id);
        }
        let work = None;
        self.left.borrow_mut().insert(id, STAYS);
        self.says.update(|all| {
            all.insert(id, Notice { says, more, work });
        });
    }

    fn push(&self, notice: Notice, stays: Option<Duration>) -> usize {
        let id = self.told.replace(self.told.get() + 1);
        self.says.update(|all| {
            all.insert(id, notice);
        });
        let stays = ToastOptions::timeout(stays);
        self.kept.borrow_mut().push(id, (), stays, now());
        self.show();
        id
    }

    pub fn dismiss(&self, id: usize) {
        self.kept.borrow_mut().dismiss(&id, now());
        self.show();
    }

    /// A while went by, or not for those being read
    fn advance(&self, is_read: bool) {
        if !is_read {
            let mut over = Vec::new();
            self.left.borrow_mut().retain(|id, left| {
                *left = left.saturating_sub(TICK);
                if left.is_zero() {
                    over.push(*id);
                }
                !left.is_zero()
            });
            for id in over {
                self.dismiss(id);
            }
        }
        let went = self.kept.borrow_mut().advance(now(), is_read);
        if went.changed {
            self.show();
        }
        if !went.removed.is_empty() {
            self.says.update(|all| {
                for (id, ()) in &went.removed {
                    all.remove(id);
                    self.left.borrow_mut().remove(id);
                }
            });
        }
    }

    fn show(&self) {
        let shown = {
            let kept = self.kept.borrow();
            let shown = kept
                .visible(MOST)
                .map(|(id, _, status)| Shown { id: *id, status });
            shown.collect()
        };
        self.shown.set(shown);
    }

    /// One over the other, the last one first, and all of them under the pointer
    pub fn stack(&self, dialogs: Dialogs) -> View {
        let (of, shown) = (self.clone(), self.shown);
        let state = ToastStackState::new();
        let counted = self.clone();
        // Only while there is one: the app has nothing to do otherwise
        let counts = when(
            move || !shown.with(Vec::is_empty),
            move || {
                let counted = counted.clone();
                set_interval(TICK, move || {
                    counted.advance(untracked(|| state.is_expanded()));
                });
                view().hidden()
            },
        );
        let stack = toast_stack()
            .placement(Anchor::BottomRight)
            .state(state)
            // The key is for what is open under them
            .close_on_escape(false)
            .test_id("notices")
            .w(|| px(WIDTH.min(window().width.0 - 24.0)))
            .child(each(
                move || shown.get(),
                |shown| shown.id,
                move |now, _| {
                    let id = now.with_untracked(|now| now.id);
                    // Only the edge of one under another shows
                    let is_under = move || {
                        let is_last =
                            |all: &Vec<Shown>| all.last().is_some_and(|last| last.id == id);
                        !state.is_expanded() && !shown.with(is_last)
                    };
                    card(&of, dialogs, now, is_under)
                },
            ));
        view().child(stack).child(counts)
    }
}

/// Whether the user turned it off: what only confirms
fn is_left_out(says: &Says, more: &More) -> bool {
    settings().quiet.get_untracked() && confirms(says.tone, more)
}

/// Whether it only confirms what the user asked for. What failed, or can be undone, does more.
fn confirms(tone: Tone, more: &More) -> bool {
    match (tone, more) {
        (_, More::Reasons(..)) => false,
        (Tone::Done, _) | (Tone::Gone, More::Nothing) => true,
        _ => false,
    }
}

/// What it sounds like, but for a work that begins, which is silent
fn sound(says: &Says, more: &More) {
    sounds::play(tone_of(says, more));
}

fn tone_of(says: &Says, more: &More) -> Tone {
    match (says.tone, more) {
        // Some of it was not
        (Tone::Done, More::Reasons(..)) => Tone::Warning,
        (tone, _) => tone,
    }
}

fn card<U: Fn() -> bool + 'static>(
    notices: &Notices,
    dialogs: Dialogs,
    shown: ReadSignal<Shown>,
    is_under: U,
) -> impl IntoElement + use<U> {
    let (id, says) = (shown.with_untracked(|shown| shown.id), notices.says);
    let works =
        computed(move || says.with(|all| all.get(&id).is_some_and(|notice| notice.work.is_some())));
    let (swiped, of) = (notices.clone(), notices.clone());
    let content = view()
        .child(when(works, move || working(says, id)))
        .child(when(move || !works.get(), move || told(&of, dialogs, id)))
        .transition_opacity()
        .duration(MOVES)
        .style_when(is_under, |s| s.opacity(0.0));
    let whole = move || {
        let whole = says.with(|all| all.get(&id).map(|notice| notice.says.whole()));
        Some(SharedString::from(whole.unwrap_or_default()))
    };
    toast()
        .transition_status(move || shown.get().status)
        .accessibility_label(whole)
        .on_dismiss_request(move || {
            swiped.dismiss(id);
            stop(swiped.says, id);
        })
        .test_id("notice")
        .transition()
        .duration(MOVES)
        .starting_class("opacity-0 translate-y-4")
        .ending_class("opacity-0 scale-95")
        .swiping_class("transition-none")
        .child(floating(view()).child(content))
}

/// Stops the work told of, if it still goes on
fn stop(says: Signal<HashMap<usize, Notice>>, id: usize) {
    let work = says.with_untracked(|all| all.get(&id).and_then(|notice| notice.work.clone()));
    if let Some(work) = work {
        (work.stop)();
    }
}

fn row() -> View {
    view()
        .flex_row()
        .items_center()
        .pl(px(16.0))
        .pr(px(10.0))
        .py(px(11.0))
        .gap(px(10.0))
}

/// A work that goes on: how far it is, and the way to stop it
fn working(all: Signal<HashMap<usize, Notice>>, id: usize) -> View {
    let title = move || {
        let title = all.with(|all| all.get(&id).map(|notice| notice.says.title.clone()));
        SharedString::from(title.unwrap_or_default())
    };
    let detail = move || {
        let detail = all.with(|all| all.get(&id).and_then(|notice| notice.says.detail.clone()));
        SharedString::from(detail.unwrap_or_default())
    };
    let part = move || {
        let part = |notice: &Notice| Some(notice.work.as_ref()?.part);
        all.with(|all| all.get(&id).and_then(part)).unwrap_or(1.0)
    };
    row()
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(title).font_weight(FontWeight::SEMIBOLD))
                .child(text(detail).text_color(look::ink_2()).number_of_lines(1u32))
                .child(
                    view()
                        .pt(px(8.0))
                        .pb(px(3.0))
                        .child(controls::done(part).accessibility_label("Progress")),
                ),
        )
        .child(icon_button(icons::CLOSE, "Stop", move || stop(all, id)))
}

/// Whether it went well, by an icon
fn mark(tone: Tone) -> Svg {
    let (path, color) = match tone {
        Tone::Done => (icons::DONE, look::SUCCESS),
        Tone::Gone => (icons::INFO, look::ACCENT_INK),
        Tone::Warning => (icons::WARNING, look::WARNING),
        Tone::Failed => (icons::FAILED, look::ERROR),
    };
    icon(path).size(px(20.0)).flex_none().text_color(color)
}

/// What is told once and for all
fn told(notices: &Notices, dialogs: Dialogs, id: usize) -> View {
    let notice = notices.says.with_untracked(|all| all.get(&id).cloned());
    let Some(Notice { says, more, .. }) = notice else {
        return view();
    };
    let gone = {
        let notices = notices.clone();
        Rc::new(move || notices.dismiss(id))
    };
    let tone = tone_of(&says, &more);
    let offer = match more {
        More::Nothing => None,
        More::Reasons(title, reasons) => {
            let show: Rc<dyn Fn()> = Rc::new(move || {
                let files = reasons.clone();
                dialogs.show(title, 460.0, move || why(&files));
            });
            Some(("Show", "Show details", show))
        }
        More::Act(name, act) => Some((name, name, act)),
    };
    let (pressed, closed) = (gone.clone(), gone);
    let offer = offer.map(|(name, label, press)| {
        view()
            .flex_none()
            .h(px(28.0))
            .justify_center()
            .px(px(12.0))
            .rounded(px(look::RADIUS))
            .bg(ACCENT)
            .label(label)
            .on_click(move || {
                pressed();
                press();
            })
            .child(
                text(name)
                    .text_color(ON_ACCENT)
                    .font_weight(FontWeight::MEDIUM),
            )
    });
    row()
        .child(mark(tone))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(says.title).font_weight(FontWeight::SEMIBOLD))
                .children(says.detail.map(|detail| {
                    // Three lines hold the path of a folder
                    text(detail).text_color(look::ink_2()).number_of_lines(3u32)
                })),
        )
        .children(offer)
        .child(icon_button(icons::CLOSE, "Dismiss", move || closed()))
}

fn why(files: &[String]) -> View {
    let rows = files.iter().map(|why| {
        view()
            .flex_row()
            .gap(px(10.0))
            .py(px(7.0))
            .child(
                icon(icons::WARNING)
                    .size(px(16.0))
                    .text_color(look::WARNING),
            )
            .child(text(why.clone()).flex_1())
    });
    view().px(px(20.0)).pb(px(16.0)).child(
        scroll()
            .max_h(px(420.0))
            .child(view().children(rows.collect::<Vec<_>>())),
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    use super::*;

    #[component]
    fn Working() -> impl IntoElement {
        let notices = Notices::new();
        let (told, stopped) = (Rc::new(Cell::new(0)), signal(false));
        let button = |name: &'static str, act: Rc<dyn Fn()>| {
            view().label(name).on_click(move || act()).child(text(name))
        };
        let (starts, goes, ends) = (notices.clone(), notices.clone(), notices.clone());
        let (first, second, last) = (told.clone(), told.clone(), told);
        let stop: Rc<dyn Fn()> = Rc::new(move || stopped.set(true));
        view()
            .size_full()
            .child(button(
                "Start",
                Rc::new(move || {
                    let says = ("Adding 4 files", "1 of 4, a.txt").into();
                    first.set(starts.work(says, 0.0, stop.clone()));
                }),
            ))
            .child(button(
                "Go on",
                Rc::new(move || {
                    let says = ("Adding 4 files", "3 of 4, c.txt").into();
                    goes.goes_on(second.get(), says, 0.5);
                }),
            ))
            .child(button(
                "End",
                Rc::new(move || ends.ends(last.get(), "4 flights added".into(), More::Nothing)),
            ))
            .child(text(move || format!("Stopped: {}", stopped.get())))
            .child(
                view()
                    .absolute()
                    .bottom(px(12.0))
                    .right(px(12.0))
                    .child(notices.stack(Dialogs::new())),
            )
    }

    fn start() -> Headless {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<Working>())).unwrap();
        app.wait_for("Start").unwrap();
        app.press("label:Start").unwrap();
        app.wait_for("1 of 4, a.txt").unwrap();
        app
    }

    #[test]
    fn a_work_tells_how_far_it_is_then_what_came_of_it() {
        let mut app = start();
        app.press("label:Go on").unwrap();
        app.wait_for("3 of 4, c.txt").unwrap();
        app.press("label:End").unwrap();
        app.wait_for("4 flights added").unwrap();
        assert!(!app.shows("Adding 4 files"));
        app.wait(STAYS + Duration::from_secs(1)).unwrap();
        assert!(!app.shows("4 flights added"));
    }

    #[test]
    fn what_failed_or_can_be_undone_does_more_than_confirm() {
        let act = || More::Act("Undo", Rc::new(|| {}));
        assert!(confirms(Tone::Done, &More::Nothing) && confirms(Tone::Done, &act()));
        assert!(confirms(Tone::Gone, &More::Nothing) && !confirms(Tone::Gone, &act()));
        assert!(!confirms(
            Tone::Done,
            &More::Reasons("Failed files", Vec::new())
        ));
        assert!(!confirms(Tone::Warning, &More::Nothing));
        assert!(!confirms(Tone::Failed, &More::Nothing));
    }

    #[test]
    fn a_work_is_stopped_from_its_notice() {
        let mut app = start();
        app.press("label:Stop").unwrap();
        app.wait_for("Stopped: true").unwrap();
    }
}
