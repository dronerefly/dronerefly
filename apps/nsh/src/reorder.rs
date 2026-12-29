//! Tabs of a row, or rows of a list, dragged to another place in it: a line shows where they go.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use nsh_core::prelude::*;

use crate::look::ACCENT;

/// A press moves a little: a drag starts past it
pub const DRAG: f32 = nsh_core::input::PRESS_SLOP.0;

type Order<K> = Rc<dyn Fn() -> Vec<K>>;
type Move<K> = Rc<dyn Fn(K, Option<K>)>;

#[derive(Clone)]
pub struct Reorder<K: 'static> {
    /// The tabs are one under the other
    down: bool,
    /// Where each tab starts in the row, and how wide it is
    spans: Rc<RefCell<HashMap<K, (f32, f32)>>>,
    line: Signal<Option<f32>>,
    order: Order<K>,
    /// Takes a tab before another one, or to the end
    go: Move<K>,
}

impl<K: Copy + Eq + Hash + 'static> Reorder<K> {
    pub fn new(order: impl Fn() -> Vec<K> + 'static, go: impl Fn(K, Option<K>) + 'static) -> Self {
        Self {
            down: false,
            spans: Rc::default(),
            line: signal(None),
            order: Rc::new(order),
            go: Rc::new(go),
        }
    }

    /// Of a list
    pub fn down(order: impl Fn() -> Vec<K> + 'static, go: impl Fn(K, Option<K>) + 'static) -> Self {
        Self {
            down: true,
            ..Self::new(order, go)
        }
    }

    /// The tab a dragged one goes before, and where the line is
    fn aim(&self, which: K, x: f32) -> (Option<K>, Option<f32>) {
        let spans = self.spans.borrow();
        let others: Vec<_> = (self.order)()
            .into_iter()
            .filter(|key| *key != which)
            .filter_map(|key| Some((key, *spans.get(&key)?)))
            .collect();
        match others.iter().find(|(_, (at, w))| x < at + w / 2.0) {
            Some((key, (at, _))) => (Some(*key), Some(*at)),
            None => (None, others.last().map(|(_, (at, w))| at + w)),
        }
    }

    /// Lets a tab, a direct child of the row, be dragged along it
    pub fn tab(&self, which: K, tab: View) -> View {
        let (laid, aimed, let_go) = (self.clone(), self.clone(), self.clone());
        let (line, down) = (self.line, self.down);
        let target = Rc::new(Cell::new(None::<Option<K>>));
        let (aims, lost) = (target.clone(), target.clone());
        tab.on_layout(move |at: &Bounds<Points>| {
            let span = match down {
                true => (at.origin.y.0, at.size.height.0),
                false => (at.origin.x.0, at.size.width.0),
            };
            laid.spans.borrow_mut().insert(which, span);
        })
        .style_when(move || line.get().is_some(), |s| s.cursor(Cursor::Grabbing))
        .claim_touches(TouchClaim::on_move().ask(move |request: &ClaimRequest| {
            let by = request.event.gesture.delta;
            if (if down { by.y } else { by.x }).0.abs() > DRAG {
                request.claim();
            }
        }))
        .on_responder_move(move |event: &ResponderEvent| {
            let Some((start, _)) = aimed.spans.borrow().get(&which).copied() else {
                return;
            };
            let (before, at) = aimed.aim(
                which,
                start
                    + if down {
                        event.location.y
                    } else {
                        event.location.x
                    }
                    .0,
            );
            aims.set(at.map(|_| before));
            line.set(at);
        })
        .on_responder_release(move |_: &ResponderEvent| {
            line.set(None);
            if let Some(before) = target.take() {
                (let_go.go)(which, before);
            }
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            line.set(None);
            lost.set(None);
        })
    }

    /// Where the tab dragged goes, to put in the row
    pub fn mark(&self) -> View {
        let line = self.line;
        let at = move || px((line.get().unwrap_or(0.0) - 1.0).max(0.0));
        let mark = view().absolute();
        let mark = match self.down {
            true => mark.left_0().right_0().h(px(2.0)).top(at),
            false => mark.top(px(6.0)).bottom(px(6.0)).w(px(2.0)).left(at),
        };
        mark.bg(ACCENT)
            .pointer_events(PointerEvents::None)
            .style_when(move || line.get().is_none(), |s| s.hidden())
    }
}

/// Moves an item before another one, or to the end
pub fn take<T, K: PartialEq>(
    items: &mut Vec<T>,
    key: impl Fn(&T) -> K,
    which: &K,
    before: Option<&K>,
) {
    let Some(from) = items.iter().position(|item| key(item) == *which) else {
        return;
    };
    let item = items.remove(from);
    let to = before.and_then(|before| items.iter().position(|item| key(item) == *before));
    items.insert(to.unwrap_or(items.len()), item);
}

#[cfg(test)]
mod tests {
    use super::take;

    #[test]
    fn an_item_goes_before_another_or_to_the_end() {
        let moved = |which, before: Option<char>| {
            let mut items = vec!['a', 'b', 'c'];
            take(&mut items, |item| *item, &which, before.as_ref());
            items.into_iter().collect::<String>()
        };
        assert_eq!(moved('c', Some('a')), "cab");
        assert_eq!(moved('a', Some('c')), "bac");
        assert_eq!(moved('a', None), "bca");
        assert_eq!(moved('b', Some('c')), "abc");
        assert_eq!(moved('x', Some('a')), "abc");
    }
}
