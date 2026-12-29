//! The flight being played, as the views read it, and the frames they are drawn in.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_model::Flight;
use dronerefly_session::Session;
use nsh_core::prelude::*;
use web_time::Instant;

/// The longest step of the clock, so that nothing jumps after a wait
const LONGEST_STEP: f64 = 0.1;

/// Draws a view in a frame, `dt` seconds after the last one: whether it still moves by itself
type Draw = Box<dyn Fn(f64) -> bool>;

/// One session for all the views of the window, its state in signals
pub struct Player {
    pub flight: Arc<Flight>,
    pub playhead: Signal<f64>,
    pub playing: Signal<bool>,
    session: RefCell<Session>,
    views: RefCell<Vec<Draw>>,
    asked: Cell<bool>,
    last: Cell<Option<Instant>>,
}

impl Player {
    pub fn new(flight: Arc<Flight>) -> Rc<Player> {
        let mut session = Session::new();
        session.set_flight(flight.clone());
        Rc::new(Player {
            flight,
            playhead: signal(0.0),
            playing: signal(false),
            session: RefCell::new(session),
            views: RefCell::default(),
            asked: Cell::new(false),
            last: Cell::new(None),
        })
    }

    /// Has a view drawn in every frame
    pub fn draw(&self, view: impl Fn(f64) -> bool + 'static) {
        self.views.borrow_mut().push(Box::new(view));
    }

    /// Asks for a frame at the next one of the display, one however many ask
    pub fn request_frame(self: &Rc<Self>) {
        if !self.asked.replace(true) {
            let player = self.clone();
            request_animation_frame(move |_| player.frame());
        }
    }

    pub fn toggle(self: &Rc<Self>) {
        self.change(|session| match session.is_playing() {
            true => session.pause(),
            false => session.play(),
        });
    }

    /// Changes the session, then says to the views what changed
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Session)) {
        change(&mut self.session.borrow_mut());
        self.tell();
        self.request_frame();
    }

    fn tell(&self) {
        let (changes, playhead, playing) = {
            let mut session = self.session.borrow_mut();
            (session.changes(), session.playhead(), session.is_playing())
        };
        if changes.playhead {
            self.playhead.set(playhead);
        }
        if changes.playing {
            self.playing.set(playing);
        }
    }

    fn frame(self: &Rc<Self>) {
        self.asked.set(false);
        let now = Instant::now();
        let dt = self
            .last
            .replace(Some(now))
            .map_or(0.0, |last| (now - last).as_secs_f64().min(LONGEST_STEP));
        self.session.borrow_mut().tick(dt);
        self.tell();
        let mut again = self.session.borrow().is_playing();
        for view in self.views.borrow().iter() {
            again |= view(dt);
        }
        if again {
            self.request_frame();
        } else {
            // The time until the next frame asked for is no part of the playback
            self.last.set(None);
        }
    }
}
