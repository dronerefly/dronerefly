//! The flight being played, as the views read it, and the frames they are drawn in.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::Curves;
use dronerefly_flight_display::window::following;
use dronerefly_flight_drawing::chart::Read;
use dronerefly_flight_drawing::hands::Act;
use dronerefly_flight_drawing::time::{shown, zoomed};
use dronerefly_model::Flight;
use dronerefly_session::{Channels, Direction, Session, Stop};
use nsh_core::prelude::*;
use nsh_core::time::Instant;

use crate::settings::units;

/// The longest step of the clock, so that nothing jumps after a wait
const LONGEST_STEP: f64 = 0.1;

pub const SPEEDS: [f64; 6] = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0];

/// Draws a view in a frame, `dt` seconds after the last one: whether it still moves by itself
type Draw = Box<dyn Fn(f64) -> bool>;

/// One session for all the views of a flight, its state in signals
pub struct Player {
    pub flight: Arc<Flight>,
    curves: Curves,
    /// The channels of the ground under it, which come later, and the curves with them
    ground: OnceCell<(Arc<Flight>, Curves)>,
    /// Whether they came, for what shows them to be made again
    pub grounded: Signal<bool>,
    pub playhead: Signal<f64>,
    pub playing: Signal<bool>,
    pub speed: Signal<f64>,
    /// The time the charts show, from one second to another
    pub range: Signal<(f64, f64)>,
    /// The time under the pointer in a chart, which all of them show
    pub pointed: Signal<Option<f64>>,
    session: RefCell<Session>,
    views: RefCell<Vec<Draw>>,
    asked: Cell<bool>,
    /// Of the frames asked for: one asked for by an effect would be lost when it runs again, and
    /// none would follow
    owner: Owner,
    last: Cell<Option<Instant>>,
}

impl Player {
    pub fn new(flight: Arc<Flight>) -> Rc<Player> {
        let mut session = Session::new();
        session.set_flight(flight.clone());
        let mut curves = Curves::default();
        curves.prepare(&flight, None);
        Rc::new(Player {
            curves,
            ground: OnceCell::new(),
            grounded: signal(false),
            playhead: signal(0.0),
            playing: signal(false),
            speed: signal(1.0),
            range: signal((0.0, flight.end())),
            pointed: signal(None),
            session: RefCell::new(session),
            views: RefCell::default(),
            asked: Cell::new(false),
            owner: Owner::current(),
            last: Cell::new(None),
            flight,
        })
    }

    pub fn channels(&self) -> Channels<'_> {
        Channels {
            flight: &self.flight,
            ground: self.ground().map(|ground| &**ground),
        }
    }

    pub fn ground(&self) -> Option<&Arc<Flight>> {
        self.ground.get().map(|(ground, _)| ground)
    }

    pub fn curves(&self) -> &Curves {
        self.ground.get().map_or(&self.curves, |(_, curves)| curves)
    }

    /// Takes the channels of the ground, once
    pub fn set_ground(&self, ground: Arc<Flight>) {
        let mut curves = self.curves.clone();
        curves.prepare(&self.flight, Some(&ground));
        if self.ground.set((ground, curves)).is_ok() {
            self.grounded.set(true);
        }
    }

    /// The time whose values are written: under the pointer, or else the playhead
    pub fn read_at(&self) -> f64 {
        self.pointed.get().unwrap_or_else(|| self.playhead.get())
    }

    /// The flight and the time shown, followed
    pub fn read(&self) -> Read<'_> {
        Read {
            channels: self.channels(),
            curves: self.curves(),
            range: self.range.get(),
            units: units(),
        }
    }

    /// Has a view drawn in every frame
    pub fn draw(&self, view: impl Fn(f64) -> bool + 'static) {
        self.views.borrow_mut().push(Box::new(view));
    }

    /// Lets go of the views drawn, which hold it as it holds them
    pub fn let_go(&self) {
        self.views.take();
    }

    /// Asks for a frame at the next one of the display, one however many ask
    pub fn request_frame(self: &Rc<Self>) {
        if !self.asked.replace(true) {
            let player = self.clone();
            self.owner
                .run(|| request_animation_frame(move |now| player.frame(now)));
        }
    }

    pub fn toggle(self: &Rc<Self>) {
        self.change(|session| match session.is_playing() {
            true => session.pause(),
            false => session.play(),
        });
    }

    pub fn pause(self: &Rc<Self>) {
        if self.playing.get_untracked() {
            self.toggle();
        }
    }

    pub fn set_speed(self: &Rc<Self>, speed: f64) {
        self.change(|session| {
            session.set_speed(speed);
        });
    }

    /// Goes to a time, the charts staying where they are
    pub fn seek(self: &Rc<Self>, t: f64) {
        self.pointed.set(None);
        self.change(|session| {
            session.seek(t);
        });
    }

    /// Goes to a time, the charts with it
    pub fn go(self: &Rc<Self>, t: f64) {
        self.seek(t);
        self.follow();
    }

    pub fn skip(self: &Rc<Self>, seconds: f64) {
        self.go(self.playhead.get_untracked() + seconds);
    }

    pub fn step(self: &Rc<Self>, direction: Direction) {
        self.change(|session| {
            session.step(direction, Stop::Event);
        });
        self.follow();
    }

    pub fn is_zoomed(&self) -> bool {
        let (from, to) = self.range.get();
        to - from < self.flight.end() - 0.5
    }

    pub fn show(&self, from: f64, to: f64) {
        self.range.set(shown(from, to, self.flight.end()));
    }

    /// Shows less time or more, `at` staying where it is
    pub fn zoom(&self, factor: f64, at: f64) {
        let range = self.range.get_untracked();
        self.range.set(zoomed(range, factor, at, self.flight.end()));
    }

    /// Does what the hands asked for in a view
    pub fn act(self: &Rc<Self>, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Seek(t) => self.seek(t),
                Act::Show(from, to) => self.show(from, to),
                Act::Point(t) => self.pointed.set(t),
            }
        }
    }

    /// Zoomed in, the playhead stays in the middle
    fn follow(&self) {
        let ((from, to), t) = (self.range.get_untracked(), self.playhead.get_untracked());
        self.range
            .set(following(t, to - from, 0.0, self.flight.end()));
    }

    /// Changes the session, then says to the views what changed
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Session)) {
        change(&mut self.session.borrow_mut());
        self.tell();
        self.request_frame();
    }

    fn tell(&self) {
        let (changes, playhead, playing, speed) = {
            let mut session = self.session.borrow_mut();
            (
                session.changes(),
                session.playhead(),
                session.is_playing(),
                session.speed(),
            )
        };
        if changes.playhead {
            self.playhead.set(playhead);
        }
        if changes.playing {
            self.playing.set(playing);
        }
        if changes.speed {
            self.speed.set(speed);
        }
    }

    fn frame(self: &Rc<Self>, now: Instant) {
        self.asked.set(false);
        let dt = self
            .last
            .replace(Some(now))
            .map_or(0.0, |last| {
                now.saturating_duration_since(last).as_secs_f64()
            })
            .min(LONGEST_STEP);
        self.session.borrow_mut().tick(dt);
        self.tell();
        let mut again = self.session.borrow().is_playing();
        if again {
            self.follow();
        }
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
