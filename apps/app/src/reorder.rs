//! Tabs of a row, or rows of a list, dragged to another place in it: a copy follows the pointer, and
//! the others make room where it goes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use nsh_core::prelude::*;

use crate::look::{ACCENT, RADIUS, RAISED, line};

/// A press moves a little: a drag starts past it
const DRAG: f32 = nsh_core::input::PRESS_SLOP.0;
/// Milliseconds the others take to make room
const TIME: f32 = 160.0;

type Order<K> = Rc<dyn Fn() -> Vec<K>>;
type Move<K> = Rc<dyn Fn(K, Option<K>)>;
type Copied = Rc<dyn Fn() -> View>;

/// Where a dragged one goes
#[derive(Debug, Clone, Copy, PartialEq)]
struct Aim {
    /// Its place in the order, and the one it has
    to: usize,
    from: usize,
    /// Where it would start, and its size
    at: f32,
    size: f32,
    /// What the others move by to make room
    step: f32,
}

impl Aim {
    /// Of the one of these spans that is dragged to where it starts at `now`: it takes the place of
    /// another past its middle
    fn of(spans: &[(f32, f32)], from: usize, now: f32) -> Aim {
        let (start, size) = spans[from];
        let step = match (spans.get(from + 1), from.checked_sub(1)) {
            (Some((next, _)), _) => next - start,
            (None, Some(before)) => size + start - (spans[before].0 + spans[before].1),
            (None, None) => size,
        };
        // As they are once it is taken off
        let others = spans.iter().enumerate().filter(|(index, _)| *index != from);
        let others = others.map(|(index, (at, size))| match index > from {
            true => (at - step, *size),
            false => (*at, *size),
        });
        let before: Vec<_> = others
            .take_while(|(at, size)| at + size / 2.0 <= now)
            .collect();
        let at = match before.last() {
            Some((at, last)) => at + last + step - size,
            None => spans[0].0,
        };
        Aim {
            to: before.len(),
            from,
            at,
            size,
            step,
        }
    }

    /// What the one at this place in the order moves by
    fn shift(&self, index: usize) -> f32 {
        if index > self.from && index <= self.to {
            -self.step
        } else if index < self.from && index >= self.to {
            self.step
        } else {
            0.0
        }
    }
}

#[derive(Clone, PartialEq)]
struct Held<K> {
    which: K,
    order: Vec<K>,
    aim: Aim,
}

#[derive(Clone)]
pub struct Reorder<K: 'static> {
    /// The tabs are one under the other
    down: bool,
    /// Where each tab starts in the row, and how wide it is
    spans: Rc<RefCell<HashMap<K, (f32, f32)>>>,
    held: Signal<Option<Held<K>>>,
    /// Where the copy is
    now: Signal<f32>,
    /// What draws it
    copied: Rc<RefCell<Option<Copied>>>,
    /// The drag was given up: it does nothing until the next one
    is_off: Rc<Cell<bool>>,
    order: Order<K>,
    /// Takes a tab before another one, or to the end
    go: Move<K>,
}

impl<K: Copy + Eq + Hash + 'static> Reorder<K> {
    pub fn new(order: impl Fn() -> Vec<K> + 'static, go: impl Fn(K, Option<K>) + 'static) -> Self {
        Self {
            down: false,
            spans: Rc::default(),
            held: signal(None),
            now: signal(0.0),
            copied: Rc::default(),
            is_off: Rc::default(),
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

    /// Whether one is dragged
    pub fn is_held(&self) -> impl Fn() -> bool + Copy + 'static {
        let held = self.held;
        move || held.with(Option::is_some)
    }

    /// Follows the tab dragged by so much from its place
    fn drag(&self, which: K, by: f32) {
        let order = (self.order)();
        let spans: Option<Vec<_>> = {
            let spans = self.spans.borrow();
            order.iter().map(|key| spans.get(key).copied()).collect()
        };
        let from = order.iter().position(|key| *key == which);
        let (Some(spans), Some(from)) = (spans, from) else {
            return;
        };
        let (first, last) = (spans[0], spans[spans.len() - 1]);
        let (start, size) = spans[from];
        // It stays among them
        let now = (start + by).min(last.0 + last.1 - size).max(first.0);
        let held = Held {
            which,
            aim: Aim::of(&spans, from, now),
            order,
        };
        batch(|| {
            self.now.set(now);
            if self
                .held
                .with_untracked(|before| before.as_ref() != Some(&held))
            {
                self.held.set(Some(held));
            }
        });
    }

    /// Lets a tab, a direct child of the row, be dragged along it: `copy` draws it again
    pub fn tab(&self, which: K, tab: View, copy: impl Fn() -> View + 'static) -> View {
        let (laid, taken, dragged) = (self.clone(), self.clone(), self.clone());
        let (let_go, lost) = (self.clone(), self.clone());
        let (held, down) = (self.held, self.down);
        let copy: Copied = Rc::new(copy);
        let shift = computed(move || {
            held.with(|held| {
                let held = held.as_ref()?;
                let index = held.order.iter().position(|key| *key == which)?;
                Some(held.aim.shift(index))
            })
        });
        let shift = move || px(shift.get().unwrap_or(0.0));
        let is_which =
            move || held.with(|held| held.as_ref().is_some_and(|held| held.which == which));
        let is_held = self.is_held();
        let tab = match down {
            true => tab.translate_y(shift),
            false => tab.translate_x(shift),
        };
        tab.on_layout(move |at: &Bounds<Points>| {
            let span = match down {
                true => (at.origin.y.0, at.size.height.0),
                false => (at.origin.x.0, at.size.width.0),
            };
            laid.spans.borrow_mut().insert(which, span);
        })
        // Once dropped, each is at its place at once
        .style_when(is_held, |s| {
            s.cursor(Cursor::Grabbing)
                .transition_transform()
                .duration(TIME)
                .ease_out()
        })
        .style_when(is_which, |s| s.opacity(0.0))
        .claim_touches(TouchClaim::on_move().ask(move |request: &ClaimRequest| {
            let by = request.event.gesture.delta;
            if (if down { by.y } else { by.x }).0.abs() > DRAG {
                request.claim();
            }
        }))
        .on_responder_grant(move |_: &ResponderEvent| {
            taken.is_off.set(false);
            taken.copied.replace(Some(copy.clone()));
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = event.gesture.delta;
            if !dragged.is_off.get() {
                dragged.drag(which, if down { by.y } else { by.x }.0);
            }
        })
        .on_responder_release(move |_: &ResponderEvent| {
            let Some(held) = let_go.held.get_untracked() else {
                return;
            };
            batch(|| {
                let_go.end();
                if held.aim.to != held.aim.from {
                    let mut others = held.order.iter().filter(|key| **key != which);
                    (let_go.go)(which, others.nth(held.aim.to).copied());
                }
            });
        })
        .on_responder_terminate(move |_: &ResponderEvent| lost.end())
    }

    fn end(&self) {
        self.is_off.set(true);
        self.copied.replace(None);
        self.held.set(None);
    }

    /// The copy of the tab dragged and the place it goes to, to put last in the row
    pub fn mark(&self) -> View {
        let (of, held, now, down) = (self.clone(), self.held, self.now, self.down);
        let aim = computed(move || held.with(|held| held.as_ref().map(|held| held.aim)));
        let along = move |view: View, at: Rc<dyn Fn() -> f32>, inset: f32| {
            let start = move || px(at() + inset);
            let size = move || px(aim.get().map_or(0.0, |aim| aim.size - 2.0 * inset));
            match down {
                true => view.top(start).h(size).left_0().right_0(),
                false => view.left(start).w(size).top(px(inset)).bottom(px(inset)),
            }
            .absolute()
        };
        let drawn = when(self.is_held(), move || {
            let given_up = of.clone();
            on_key("escape", move |_| given_up.end());
            let copy = of.copied.borrow().clone();
            let place = view()
                .test_id("drop-place")
                .rounded(px(RADIUS))
                .border_2()
                .border_color(ACCENT)
                .bg(ACCENT.opacity(0.14));
            let place = along(
                place,
                Rc::new(move || aim.get().map_or(0.0, |aim| aim.at)),
                2.0,
            );
            let copy = view()
                .test_id("dragged")
                .rounded(px(RADIUS))
                .bg(RAISED)
                .shadow_lg()
                .children(copy.map(|copy| copy()))
                // Over it: in it, it would take some of its room
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .rounded(px(RADIUS))
                        .border_1()
                        .border_color(line()),
                );
            let copy = along(copy, Rc::new(move || now.get()), 0.0);
            view().absolute().inset_0().child(place).child(copy)
        });
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None)
            .child(drawn)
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
    use super::{Aim, take};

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

    #[test]
    fn a_dragged_one_takes_a_place_past_the_middle_of_its_tab() {
        // Two apart, the last one wider
        let spans = [(10.0, 100.0), (112.0, 100.0), (214.0, 150.0)];
        let to = |from, now| {
            let aim = Aim::of(&spans, from, now);
            (aim.to, aim.at)
        };
        assert_eq!(to(0, 10.0), (0, 10.0));
        assert_eq!(to(0, 59.0), (0, 10.0));
        assert_eq!(to(0, 61.0), (1, 112.0));
        assert_eq!(to(0, 264.0), (2, 264.0));
        assert_eq!(to(2, 214.0), (2, 214.0));
        assert_eq!(to(2, 161.0), (1, 112.0));
        assert_eq!(to(2, 10.0), (0, 10.0));
        // The others leave it their room
        let shifts = |from, now| [0, 1, 2].map(|index| Aim::of(&spans, from, now).shift(index));
        assert_eq!(shifts(0, 264.0), [0.0, -102.0, -102.0]);
        assert_eq!(shifts(2, 10.0), [152.0, 152.0, 0.0]);
        assert_eq!(shifts(1, 112.0), [0.0, 0.0, 0.0]);
    }
}
