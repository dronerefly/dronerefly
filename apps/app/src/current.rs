//! What is under the one shown among tabs: it slides to the next one instead of jumping.

use std::cell::RefCell;
use std::rc::Rc;

use nsh_core::element::{LayoutTransition, after_render};
use nsh_core::prelude::*;

/// Milliseconds it takes, and how little it goes past its end
const TIME: f32 = 280.0;
const DAMPING: f32 = 0.85;

struct Tab {
    at: ElementRef,
    key: u64,
    is_shown: Rc<dyn Fn() -> bool>,
}

/// The tabs of a row or of a column, whose first child is the mark: the others are drawn over it
#[derive(Clone)]
pub struct Current {
    tabs: Rc<RefCell<Vec<Tab>>>,
    /// How many came and went, which also tells them apart
    changes: Signal<u64>,
}

impl Current {
    pub fn new() -> Current {
        Current {
            tabs: Rc::default(),
            changes: signal(0),
        }
    }

    pub fn tab(&self, tab: View, is_shown: impl Fn() -> bool + 'static) -> View {
        let at = element_ref();
        let (tabs, changes) = (self.tabs.clone(), self.changes);
        let key = {
            let mut tabs = tabs.borrow_mut();
            let key = tabs.iter().map(|tab| tab.key + 1).max().unwrap_or(0);
            tabs.push(Tab {
                at,
                key,
                is_shown: Rc::new(is_shown),
            });
            key
        };
        // Once it is made: what is being drawn can't be told of it
        effect(move || untracked(|| changes.update(|count| *count += 1)));
        cleanup(move || {
            tabs.borrow_mut().retain(|tab| tab.key != key);
            // All of them may be going
            if let Some(count) = changes.try_get() {
                changes.try_set(count + 1);
            }
        });
        tab.element_ref(&at)
    }

    /// Scrolls to the tab shown whenever it is another one, out of sight or not
    pub fn reveals(&self) {
        let shown = self.shown();
        effect(move || {
            if let Some(shown) = shown.get() {
                // Not before its tab is drawn: nothing moves otherwise
                after_render(move || shown.reveal(RevealOptions::default()));
            }
        });
    }

    fn shown(&self) -> Memo<Option<ElementRef>> {
        let (tabs, changes) = (self.tabs.clone(), self.changes);
        computed(move || {
            changes.get();
            let tabs = tabs.borrow();
            let shown = tabs.iter().find(|tab| (tab.is_shown)());
            shown.map(|tab| tab.at)
        })
    }

    /// What slides, as wide as the tab in a row, as high in a column: the rest is the caller's
    pub fn mark(&self) -> View {
        let shown = self.shown();
        let slides = LayoutTransition::spring(Spring::new(TIME).damping_ratio(DAMPING));
        view()
            .absolute()
            .pointer_events(PointerEvents::None)
            .accessibility_elements_hidden(true)
            .test_id("current")
            .follow(move || shown.get())
            .follow_transition(move || (!reduce_motion()).then_some(slides))
            .style_when(move || shown.get().is_none(), |s| s.hidden())
    }
}
