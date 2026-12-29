//! Long calculations, off the engine's thread where there are threads.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nsh_core::prelude::*;

/// A result as it is shared: another one is never equal
pub struct Shared<T>(pub Rc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What was worked out last, and for what: one calculation at a time, the last one asked for after
/// it
pub struct Desk<K: 'static, T: 'static> {
    pub result: Signal<Option<Shared<T>>>,
    known: RefCell<Option<K>>,
    asked: RefCell<Option<K>>,
    busy: Cell<bool>,
    owner: Owner,
}

/// Frees the desk, even when its task ends before the calculation
struct Busy<K: 'static, T: 'static>(Rc<Desk<K, T>>);

impl<K, T> Drop for Busy<K, T> {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

impl<K: Clone + PartialEq + 'static, T: Send + 'static> Desk<K, T> {
    pub fn new() -> Rc<Self> {
        Rc::new(Desk {
            result: signal(None),
            known: RefCell::default(),
            asked: RefCell::default(),
            busy: Cell::new(false),
            owner: Owner::current(),
        })
    }

    /// Asks for the result of `key`, which `work` makes the calculation of
    pub fn ask<W>(self: &Rc<Self>, key: K, work: impl Fn(&K) -> W + 'static)
    where
        W: FnOnce() -> T + Send + 'static,
    {
        *self.asked.borrow_mut() = Some(key);
        if self.busy.get() {
            return;
        }
        let desk = self.clone();
        // Not of the panel that asks, which may go before the end
        self.owner
            .run(|| spawn(async move { desk.catch_up(work).await }));
    }

    async fn catch_up<W>(self: Rc<Self>, work: impl Fn(&K) -> W)
    where
        W: FnOnce() -> T + Send + 'static,
    {
        if self.busy.replace(true) {
            return;
        }
        let _busy = Busy(self.clone());
        loop {
            let asked = self.asked.borrow().clone();
            let Some(key) = asked.filter(|key| self.known.borrow().as_ref() != Some(key)) else {
                return;
            };
            let Some(result) = off_thread(work(&key)).await else {
                return;
            };
            *self.known.borrow_mut() = Some(key);
            self.result.set(Some(Shared(Rc::new(result))));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    nsh_core::element::blocking(work).await.ok()
}

/// The browser has one thread for us: the page is drawn before it is taken
#[cfg(target_arch = "wasm32")]
pub async fn off_thread<T: 'static>(work: impl FnOnce() -> T) -> Option<T> {
    timer(std::time::Duration::from_millis(30)).await;
    Some(work())
}
