//! What the app tells in a corner of the window for a while, and what each offers to do.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use nsh_base::{
    Anchor, ToastManager, ToastMotion, ToastOptions, ToastStackState, ToastTransitionStatus, toast,
    toast_stack,
};
use nsh_core::prelude::*;
use nsh_core::time::now;

use crate::icons::{self, icon};
use crate::look::{self, ACCENT, Clicked, ON_ACCENT, icon_button};
use crate::menu::{Dialogs, floating};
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

#[derive(Clone)]
struct Notice {
    says: Says,
    more: More,
}

/// A notice in the window, by its number, and whether it comes, stays or goes
#[derive(Clone)]
struct Shown {
    id: usize,
    status: ToastTransitionStatus,
    notice: Notice,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.status) == (other.id, other.status)
    }
}

#[derive(Clone)]
pub struct Notices {
    kept: Rc<RefCell<ToastManager<usize, Notice>>>,
    shown: Signal<Vec<Shown>>,
    told: Rc<Cell<usize>>,
}

impl Notices {
    pub fn new() -> Notices {
        let motion = ToastMotion::sonner();
        Notices {
            kept: Rc::new(RefCell::new(ToastManager::new(motion))),
            shown: signal(Vec::new()),
            told: Rc::default(),
        }
    }

    pub fn say(&self, says: Says, more: More) {
        sounds::play(match (says.tone, &more) {
            // Some of it was not
            (Tone::Done, More::Reasons(..)) => Tone::Warning,
            (tone, _) => tone,
        });
        let id = self.told.replace(self.told.get() + 1);
        let stays = ToastOptions::timeout(Some(STAYS));
        let notice = Notice { says, more };
        self.kept.borrow_mut().push(id, notice, stays, now());
        self.show();
    }

    fn dismiss(&self, id: usize) {
        self.kept.borrow_mut().dismiss(&id, now());
        self.show();
    }

    fn show(&self) {
        let shown = {
            let kept = self.kept.borrow();
            let shown = kept.visible(MOST).map(|(id, notice, status)| Shown {
                id: *id,
                status,
                notice: notice.clone(),
            });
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
                    let is_read = untracked(|| state.is_expanded());
                    let went = counted.kept.borrow_mut().advance(now(), is_read);
                    if went.changed {
                        counted.show();
                    }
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
            .w(px(WIDTH))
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

fn card<U: Fn() -> bool + 'static>(
    notices: &Notices,
    dialogs: Dialogs,
    shown: ReadSignal<Shown>,
    is_under: U,
) -> impl IntoElement + use<U> {
    let Shown { id, notice, .. } = shown.get_untracked();
    let Notice { says, more } = notice;
    let gone = {
        let notices = notices.clone();
        Rc::new(move || notices.dismiss(id))
    };
    let offer = match more {
        More::Nothing => None,
        More::Reasons(title, reasons) => {
            let show: Rc<dyn Fn()> = Rc::new(move || {
                let files = reasons.clone();
                dialogs.show(title, 460.0, move || why(&files));
            });
            Some(("Show", "Show why", show))
        }
        More::Act(name, act) => Some((name, name, act)),
    };
    let (swiped, pressed, closed) = (gone.clone(), gone.clone(), gone);
    let offer = offer.map(|(name, label, press)| {
        view()
            .flex_none()
            .h(px(28.0))
            .justify_center()
            .px(px(12.0))
            .rounded(px(6.0))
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
    let content = view()
        .flex_row()
        .items_center()
        .pl(px(16.0))
        .pr(px(10.0))
        .py(px(11.0))
        .gap(px(10.0))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(text(says.title.clone()).font_weight(FontWeight::SEMIBOLD))
                .children(says.detail.clone().map(|detail| {
                    // Three lines hold the path of a folder
                    text(detail).text_color(look::ink_2()).number_of_lines(3u32)
                })),
        )
        .children(offer)
        .child(icon_button(icons::CLOSE, "Dismiss", move || closed()))
        .transition_opacity()
        .duration(MOVES)
        .style_when(is_under, |s| s.opacity(0.0));
    toast()
        .transition_status(move || shown.get().status)
        .accessibility_label(Some(SharedString::from(says.whole())))
        .on_dismiss_request(move || swiped())
        .test_id("notice")
        .transition()
        .duration(MOVES)
        .starting_class("opacity-0 translate-y-4")
        .ending_class("opacity-0 scale-95")
        .swiping_class("transition-none")
        .child(floating(view()).rounded(px(12.0)).child(content))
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
