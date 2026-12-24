use std::ops::Range;
use std::sync::Arc;

use dronerefly_model::analysis::Analysis;
use dronerefly_model::{Channel, EventFilter, FlightLog};
use serde_json::Value;

use crate::registry::{command, run_of};
use crate::{
    Call, CommandError, CommandSpec, Dispatched, ErrorCode, Requires, Run, Unavailable, Work,
};

/// Slowest and fastest playback
pub const SPEEDS: Range<f64> = 0.1..10.0;

/// What the session's commands changed since the journal was last read: each at most once, with
/// its value read from the session
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    /// A flight opened, or closed
    pub flight: bool,
    pub playhead: bool,
    pub playing: bool,
    pub speed: bool,
    pub selection: bool,
    /// The ground's channels came, or left with their flight
    pub ground: bool,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// Which way [`Session::step`] goes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Next,
    Previous,
}

/// What [`Session::step`] stops at
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stop {
    /// A takeoff, a warning, a photo…
    Event,
    /// A change of flight mode
    FlightMode,
}

/// What the viewer works on: the open flight and its playback. It has no backend: a flight is
/// given to it, or read from a flight file brought with `flight_open`. View state (panel sizes, the
/// layout) belongs to the viewer.
pub struct Session {
    flight: Option<Arc<FlightLog>>,
    /// The channels of the ground under the flight, on its timeline: from elevation data the
    /// host gives, a moment after the flight
    ground: Option<Arc<FlightLog>>,
    /// Seconds since the first frame
    playhead: f64,
    playing: bool,
    speed: f64,
    selection: Option<Range<f64>>,
    /// What changed since [`Session::changes`] was last called
    changes: Changes,
}

impl Session {
    /// A session with no flight
    pub fn new() -> Self {
        Session {
            flight: None,
            ground: None,
            playhead: 0.0,
            playing: false,
            speed: 1.0,
            selection: None,
            changes: Changes::default(),
        }
    }

    /// What changed since the last call: the viewer reads it once per frame
    pub fn changes(&mut self) -> Changes {
        std::mem::take(&mut self.changes)
    }

    pub fn flight(&self) -> Option<&Arc<FlightLog>> {
        self.flight.as_ref()
    }

    /// The channels of the ground under the flight, once given
    pub fn ground(&self) -> Option<&Arc<FlightLog>> {
        self.ground.as_ref()
    }

    /// The flight's channels and its ground's, read alike
    pub fn channels(&self) -> Option<crate::Channels<'_>> {
        Some(crate::Channels {
            flight: self.flight.as_deref()?,
            ground: self.ground.as_deref(),
        })
    }

    /// What the flight's channels come to, its highest altitude from the ground's when the log has none
    pub fn analysis(&self) -> Option<Analysis> {
        let all = self.channels()?;
        let mut analysis = all.flight.analysis();
        analysis.max_altitude = all
            .series(Channel::AltitudeMsl)
            .and_then(|s| s.iter().filter(|v| !v.is_nan()).reduce(f64::max));
        Some(analysis)
    }

    /// Gives the channels of the ground under the open flight: the height above the ground and
    /// the ground's height, on the flight's timeline. Refused without a flight or on another
    /// timeline; dropped when the flight closes or another opens.
    pub fn set_ground(&mut self, ground: Arc<FlightLog>) -> bool {
        let fits = self
            .flight
            .as_ref()
            .is_some_and(|flight| fits_ground(flight, &ground));
        if fits {
            self.ground = Some(ground);
            self.changes.ground = true;
        }
        fits
    }

    fn drop_ground(&mut self) {
        if self.ground.take().is_some() {
            self.changes.ground = true;
        }
    }

    pub fn playhead(&self) -> f64 {
        self.playhead
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn selection(&self) -> Option<Range<f64>> {
        self.selection.clone()
    }

    /// Whether a command can run now, and why not
    pub fn availability(&self, spec: &CommandSpec) -> Result<(), Unavailable> {
        match spec.requires {
            Requires::Nothing => Ok(()),
            Requires::OpenFlight if self.flight.is_some() => Ok(()),
            Requires::OpenFlight => Err(Unavailable {
                reason: "No flight is open.".into(),
                fix: "Open a flight log first.".into(),
            }),
        }
    }

    /// Dispatches a call: the result at once, or work to run then to apply
    pub fn dispatch(&mut self, call: Call) -> Dispatched {
        let Some(spec) = command(&call.id) else {
            return Dispatched::Done(Err(CommandError::new(
                ErrorCode::UnknownCommand,
                format!("no command `{}`", call.id),
            )));
        };
        if let Err(unavailable) = self.availability(spec) {
            return Dispatched::Done(Err(CommandError::new(
                ErrorCode::Unavailable,
                unavailable.reason,
            )
            .with_fix(unavailable.fix)));
        }
        match run_of(spec.id) {
            Some(Run::Now(run)) => Dispatched::Done(run(self, &call)),
            Some(Run::Later(start)) => match start(self, call) {
                Ok(work) => Dispatched::Work(work),
                Err(error) => Dispatched::Done(Err(error)),
            },
            None => Dispatched::Done(Err(CommandError::new(
                ErrorCode::UnknownCommand,
                format!("no command `{}`", spec.id),
            ))),
        }
    }

    /// Applies the result of a command's work
    pub fn apply(
        &mut self,
        done: Result<crate::Apply, CommandError>,
    ) -> Result<Value, CommandError> {
        done.and_then(|apply| apply(self))
    }

    /// Runs a call to its end: for a host that owns its session, with no viewer
    pub async fn run(&mut self, call: Call) -> Result<Value, CommandError> {
        match self.dispatch(call) {
            Dispatched::Done(result) => result,
            Dispatched::Work(work) => {
                let done = work.await;
                self.apply(done)
            }
        }
    }

    /// Moves the playhead while playing: `dt` seconds of real time. True when it moved.
    pub fn tick(&mut self, dt: f64) -> bool {
        if !self.playing {
            return false;
        }
        let end = self.end();
        self.set_playhead((self.playhead + dt * self.speed).min(end));
        if self.playhead >= end {
            self.set_playing_flag(false);
        }
        true
    }

    fn set_playhead(&mut self, t: f64) {
        if t != self.playhead {
            self.playhead = t;
            self.changes.playhead = true;
        }
    }

    fn set_playing_flag(&mut self, playing: bool) {
        if playing != self.playing {
            self.playing = playing;
            self.changes.playing = true;
        }
    }

    fn set_selection_range(&mut self, selection: Option<Range<f64>>) {
        if selection != self.selection {
            self.selection = selection;
            self.changes.selection = true;
        }
    }

    /// The time of the flight's last record, 0 without a flight
    pub fn end(&self) -> f64 {
        self.flight().map(|log| log.end()).unwrap_or(0.0)
    }

    /// The time of the flight's first record: 0, the flight's time 0
    pub fn start(&self) -> f64 {
        0.0
    }

    /// Opens a flight the host gives: imported from a log, or kept from before
    pub fn set_flight(&mut self, flight: impl Into<Arc<FlightLog>>) {
        self.set_playhead(0.0);
        self.drop_ground();
        self.flight = Some(flight.into());
        self.changes.flight = true;
        self.set_playing_flag(false);
        self.set_selection_range(None);
    }

    pub fn close_flight(&mut self) {
        if self.flight.take().is_some() {
            self.changes.flight = true;
        }
        self.drop_ground();
        self.set_playing_flag(false);
        self.set_selection_range(None);
        self.set_playhead(0.0);
    }

    /// Moves the playhead, kept within the flight: where it is then
    pub fn seek(&mut self, t: f64) -> f64 {
        self.set_playhead(t.clamp(self.start(), self.end()));
        self.playhead
    }

    /// Plays from the playhead, or from the start at the end. Nothing without a flight
    pub fn play(&mut self) {
        if self.flight.is_none() {
            return;
        }
        if self.playhead >= self.end() {
            self.set_playhead(self.start());
        }
        self.set_playing_flag(true);
    }

    pub fn pause(&mut self) {
        self.set_playing_flag(false);
    }

    /// Moves the playhead to the next event or change of flight mode, or to the previous one:
    /// where it is then, `None` when there is none that way
    pub fn step(&mut self, direction: Direction, to: Stop) -> Option<f64> {
        let (flight, t) = (self.flight.as_ref()?, self.playhead);
        let mode = Channel::FlightMode;
        let at = match (to, direction) {
            (Stop::Event, Direction::Next) => flight.next_event_after(t, EventFilter::Any)?.t,
            (Stop::Event, Direction::Previous) => {
                flight.previous_event_before(t, EventFilter::Any)?.t
            }
            (Stop::FlightMode, Direction::Next) => flight.next_state_change_after(mode, t)?.0,
            (Stop::FlightMode, Direction::Previous) => {
                flight.previous_state_change_before(mode, t)?.0
            }
        };
        Some(self.seek(at))
    }

    /// Sets the speed of the playback, kept within [`SPEEDS`]: what it is then
    pub fn set_speed(&mut self, speed: f64) -> f64 {
        let speed = speed.clamp(SPEEDS.start, SPEEDS.end);
        if speed != self.speed {
            self.speed = speed;
            self.changes.speed = true;
        }
        self.speed
    }

    /// Selects a range of time of the flight, or none
    pub fn set_selection(&mut self, selection: Option<Range<f64>>) {
        if self.flight.is_some() || selection.is_none() {
            self.set_selection_range(selection);
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

/// Makes the work of a command that runs later
pub fn work<F>(future: F) -> Work
where
    F: std::future::Future<Output = Result<crate::Apply, CommandError>> + MaybeSend + 'static,
{
    Box::pin(future)
}

/// What a command's work must be: `Send` on native targets, anything on the web
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}

/// Whether the ground's channels are at the times of a stream of the flight
fn fits_ground(flight: &FlightLog, ground: &FlightLog) -> bool {
    let Some(times) = ground.main_timeline() else {
        return false;
    };
    flight
        .streams()
        .iter()
        .filter_map(|stream| stream.timeline())
        .any(|own| own.t == times.t)
}
