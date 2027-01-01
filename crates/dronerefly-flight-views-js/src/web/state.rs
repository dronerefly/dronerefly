//! What every view of a viewer reads: its flight, its clock and its settings.

use std::sync::Arc;

use dronerefly_flight_display::window::following;
use dronerefly_flight_display::{ChartOptions, Curves};
use dronerefly_flight_drawing::chart::{prepare, Read};
use dronerefly_flight_drawing::hands::Act;
use dronerefly_flight_map::Ground;
use dronerefly_map::TileServer;
use dronerefly_model::Flight;
use dronerefly_session::{Channels, Session};

use super::paint::Look;
use super::tiles::platform;
use crate::input::Shortcut;
use crate::settings::{Checked, Theme};

/// Seconds a frame moves the playhead at most: one late, as in a hidden page, doesn't jump it
const LATE: f64 = 0.1;

pub struct State {
    pub session: Session,
    ground: Ground,
    /// Where the heights of the land come from, for every flight
    pub elevation: Option<TileServer>,
    pub curves: Curves,
    /// The time the charts show
    pub range: (f64, f64),
    /// The time under the pointer, in one of them
    pub pointed: Option<f64>,
    pub settings: Checked,
    pub is_dark: bool,
    /// Counts the flights opened
    pub flights: u32,
    /// Counts what changes the views but the time: a flight, its ground, the settings
    pub changes: u32,
    ticked: Option<f64>,
}

impl State {
    /// Of the viewer of this id, for its frames
    pub fn new(id: u32, settings: Checked, elevation: Option<TileServer>) -> State {
        State {
            session: Session::new(),
            ground: Ground::new(platform(id), elevation.clone()),
            elevation,
            curves: Curves::default(),
            range: (0.0, 0.0),
            pointed: None,
            settings,
            is_dark: false,
            flights: 0,
            changes: 0,
            ticked: None,
        }
    }

    pub fn open(&mut self, flight: Flight) {
        let flight = Arc::new(flight);
        self.curves = Curves::default();
        self.curves.prepare(&flight, None);
        self.session.set_flight(flight);
        self.renew();
    }

    pub fn close(&mut self) {
        self.session.close_flight();
        self.curves = Curves::default();
        self.renew();
    }

    fn renew(&mut self) {
        self.range = (0.0, self.session.end());
        self.pointed = None;
        self.flights += 1;
        self.changes += 1;
    }

    pub fn follow_theme(&mut self, is_system_dark: bool) {
        self.is_dark = match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => is_system_dark,
        };
    }

    /// Takes the ground once it came, and moves the playhead while it plays: whether it does
    pub fn advance(&mut self, now: f64) -> bool {
        if let Some(ground) = self.ground.update(self.session.flight()) {
            if self.session.set_ground(ground) {
                if let Some(flight) = self.session.flight() {
                    self.curves.prepare(flight, self.session.ground());
                }
                self.changes += 1;
            }
        }
        if !self.session.is_playing() {
            self.ticked = None;
            return false;
        }
        let last = self.ticked.replace(now).unwrap_or(now);
        self.session.tick(((now - last) / 1000.0).clamp(0.0, LATE));
        self.follow();
        true
    }

    /// Zoomed in, the playhead stays in the middle
    pub fn follow(&mut self) {
        let (from, to) = self.range;
        // All of it stays as it is
        self.range = following(self.session.playhead(), to - from, 0.0, self.session.end());
    }

    pub fn read(&self) -> Option<Read<'_>> {
        Some(Read {
            channels: self.session.channels()?,
            curves: &self.curves,
            range: self.range,
            units: self.settings.units,
        })
    }

    /// Has the curves of the lines a host gave
    pub fn prepare(&mut self, options: &ChartOptions) {
        if let Some(flight) = self.session.flight() {
            let channels = Channels {
                flight,
                ground: self.session.ground().map(|ground| &**ground),
            };
            prepare(&mut self.curves, options, channels, self.settings.units);
        }
    }

    /// The time the values are read at
    pub fn read_at(&self) -> f64 {
        self.pointed.unwrap_or(self.session.playhead())
    }

    pub fn look(&self) -> Look {
        Look {
            colors: self.settings.colors[usize::from(self.is_dark)],
            dark: self.is_dark,
        }
    }

    pub fn act(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Seek(t) => {
                    self.pointed = None;
                    self.session.seek(t);
                }
                Act::Show(from, to) => self.range = (from, to),
                Act::Point(t) => self.pointed = t,
            }
        }
    }

    pub fn run(&mut self, shortcut: Shortcut) {
        let session = &mut self.session;
        match shortcut {
            Shortcut::Toggle if session.is_playing() => session.pause(),
            Shortcut::Toggle => session.play(),
            Shortcut::Move(by) => _ = session.seek(session.playhead() + by),
            Shortcut::Step(direction, stop) => _ = session.step(direction, stop),
        }
    }
}
