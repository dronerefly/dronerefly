//! The analyses of a channel over the whole flight or the time the charts show: its spectrum as
//! curves, or as maps by the throttle, the motors' speed or the time, before its filters and
//! after, and the error of the gyro against what was asked.

mod curves;
mod maps;
mod options;

use std::rc::Rc;

use dronerefly_flight_display::Hue;
use dronerefly_flight_display::analysis::{
    self, ERROR_GROUPS, ERROR_SHOWN, Imported, Kind, Method, Overlay, Worked, before_after,
    choice_label, roll_gyro,
};
use dronerefly_flight_display::format::{clock, number};
use dronerefly_flight_display::step::Over;
use dronerefly_model::analyser::{DENSITY_SEGMENT, ErrorBySetpoint, Measure};
use dronerefly_model::{BodyAxis, Channel, Filter, FilterKind, Flight};
use nsh_core::canvas::CanvasTextAlign;
use nsh_core::prelude::*;

use super::plot::{Plot, Zoomed, figures, message, points};
use super::{painted, time_over};
use crate::look::{CANVAS_MONO, INK, hue, ink_3, small};
use crate::menu::{Row, menu};
use crate::player::Player;
use crate::work::{Desk, Shared};

/// What the colors of the amplitude go between at first, as shares of the loudest
const SHARES: (f64, f64) = (0.0, 1.0);

/// The analysers of the views, each with its own choices
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// By the throttle, before the filters and after
    Heat,
    Spectrum,
    Error,
    /// The vertical acceleration over time
    Vibration,
}

impl Slot {
    pub const ALL: [Slot; 4] = [Slot::Heat, Slot::Spectrum, Slot::Error, Slot::Vibration];

    pub fn kind(self) -> Kind {
        match self {
            Slot::Heat => Kind::FrequencyByThrottle,
            Slot::Spectrum => Kind::Density,
            Slot::Error => Kind::ErrorBySetpoint,
            Slot::Vibration => Kind::DensityByTime,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Slot::Heat => "heat",
            Slot::Spectrum => "spectrum",
            Slot::Error => "error",
            Slot::Vibration => "vibration-spectrum",
        }
    }

    /// The channel it opens with
    fn channel(self, flight: &Flight, choices: &[Channel]) -> Option<Channel> {
        match self {
            Slot::Vibration => {
                Some(Channel::Acceleration(BodyAxis::Up)).filter(|c| choices.contains(c))
            }
            _ => roll_gyro(flight, choices),
        }
    }

    /// What the colors of its density go between at first, in decibels
    fn decibels(self) -> (f64, f64) {
        match self {
            // What shakes much goes past the gyro's scale
            Slot::Vibration => (-40.0, 20.0),
            _ => (-40.0, 10.0),
        }
    }

    pub fn is_in(self, flight: &Flight) -> bool {
        let available = analysis::channels(flight);
        let choices = analysis::choices(flight, self.kind(), &available);
        self.channel(flight, &choices).is_some()
    }
}

struct Done {
    key: Key,
    worked: Worked,
}

#[derive(Clone, PartialEq)]
struct Key {
    kind: Kind,
    channel: Channel,
    compared: Vec<Channel>,
    pair: bool,
    hann: bool,
    segment: u32,
    time: (f64, f64),
}

pub struct Analyser {
    slot: Slot,
    pub kind: Signal<Kind>,
    /// The channel picked; the slot's until then
    picked: Signal<Option<Channel>>,
    over: Signal<Over>,
    /// Before the filters and after, side by side
    pair: Signal<bool>,
    overlay: Signal<Overlay>,
    hann: Signal<bool>,
    /// The power spectral density's segments, as a power of two
    segment: Signal<u32>,
    /// Other channels over the curves, and curves from files
    compared: Signal<Vec<Channel>>,
    imported: Signal<Vec<Imported>>,
    /// The curves hidden, by their names
    hidden: Signal<Vec<String>>,
    /// What the darkest and the brightest colors of the maps are of
    decibels: Signal<(f64, f64)>,
    shares: Signal<(f64, f64)>,
    /// The frequencies shown
    zoomed: Zoomed,
    available: Rc<Vec<Channel>>,
    first: Option<Channel>,
    desk: Rc<Desk<Key, Done>>,
    owner: Owner,
}

impl Analyser {
    pub fn new(slot: Slot, flight: &Flight) -> Rc<Analyser> {
        let available = analysis::channels(flight);
        let choices = analysis::choices(flight, slot.kind(), &available);
        Rc::new(Analyser {
            kind: signal(slot.kind()),
            picked: signal(None),
            over: signal(Over::default()),
            pair: signal(slot == Slot::Heat),
            overlay: signal(Overlay::All),
            hann: signal(true),
            segment: signal(DENSITY_SEGMENT),
            compared: signal(Vec::new()),
            imported: signal(Vec::new()),
            hidden: signal(Vec::new()),
            slot,
            decibels: signal(slot.decibels()),
            shares: signal(SHARES),
            zoomed: Zoomed::new(),
            first: slot.channel(flight, &choices),
            available: Rc::new(available),
            desk: Desk::new(),
            owner: Owner::current(),
        })
    }

    /// The channel analysed: a kind that can't be of the one picked is of the first it can be of
    fn channel(&self, flight: &Flight) -> Option<Channel> {
        let choices = analysis::choices(flight, self.kind.get(), &self.available);
        let known = self.picked.get().or(self.first);
        known
            .filter(|channel| choices.contains(channel))
            .or_else(|| roll_gyro(flight, &choices))
            .or_else(|| choices.first().copied())
    }

    /// What to work out
    fn key(&self, player: &Player) -> Option<Key> {
        let kind = self.kind.get();
        let channel = self.channel(&player.flight)?;
        let compared = match kind.has_curves() {
            true => self.compared.get(),
            false => Vec::new(),
        };
        Some(Key {
            kind,
            channel,
            compared: compared.into_iter().filter(|c| *c != channel).collect(),
            pair: self.pair.get() && kind.map().is_some(),
            hann: self.hann.get(),
            segment: self.segment.get(),
            time: time_over(self.over.get(), player),
        })
    }

    /// What the colors of the maps go between
    fn scale(&self, measure: Measure) -> Signal<(f64, f64)> {
        match measure {
            Measure::Density => self.decibels,
            Measure::Amplitude => self.shares,
        }
    }

    /// The menus beside its title: of what it is
    pub fn menus(self: &Rc<Self>, player: &Rc<Player>) -> Vec<View> {
        let (named, of) = (self.clone(), player.clone());
        let name = move || match named.channel(&of.flight) {
            Some(channel) => choice_label(named.kind.get(), channel),
            None => "Channel".to_owned(),
        };
        let (offered, of) = (self.clone(), player.clone());
        let channels = menu(name, "Channel", false, move || {
            let channel = offered.channel(&of.flight);
            let kind = offered.kind.get();
            let picked = offered.picked;
            analysis::choices(&of.flight, kind, &offered.available)
                .into_iter()
                .map(|other| {
                    let on = channel == Some(other);
                    Row::choice(choice_label(kind, other), on, move || {
                        picked.set(Some(other));
                    })
                })
                .collect()
        });
        vec![channels]
    }

    pub fn panel(self: &Rc<Self>, player: &Rc<Player>) -> View {
        let (asked, of) = (self.clone(), player.clone());
        let wanted = computed(move || asked.key(&of));
        let (desk, flight, available) = (
            self.desk.clone(),
            player.flight.clone(),
            self.available.clone(),
        );
        effect(move || {
            let Some(key) = wanted.get() else { return };
            let (flight, available) = (flight.clone(), available.clone());
            desk.ask(key, move |key| {
                let (flight, key) = (flight.clone(), key.clone());
                let pair = key
                    .pair
                    .then(|| before_after(&flight, key.channel, &available))
                    .flatten();
                move || {
                    let method = Method {
                        kind: key.kind,
                        segment: key.segment,
                        hann: key.hann,
                    };
                    let (channel, compared) = (key.channel, &key.compared);
                    let worked = analysis::work(&flight, method, channel, compared, pair, key.time);
                    Done { key, worked }
                }
            });
        });
        let (result, analyser, player) = (self.desk.result, self.clone(), player.clone());
        // What it is of: another time or another window is drawn over the former one
        let of = computed(move || wanted.get().map(|key| (key.kind, key.channel)));
        view().flex_1().overflow_hidden().child(dynamic(move || {
            let of = of.get();
            // Nothing of what was asked before under the new names
            let done = result.get();
            let done = done.filter(|done| of == Some((done.0.key.kind, done.0.key.channel)));
            let Some(done) = done else {
                return painted(|w, h| message(w, h, "Working it out…"));
            };
            match &done.0.worked {
                Worked::Nothing(why) => {
                    let why = *why;
                    painted(move |w, h| message(w, h, why))
                }
                Worked::Curves(_) => curves::curves(&done, &analyser, &player),
                Worked::Error(..) => errors(done.clone(), &player),
                Worked::Map(..) => maps::maps(done.clone(), &analyser, &player),
            }
        }))
    }
}

/// The unit of what an analysis measures
fn unit(kind: Kind, channel: Channel) -> String {
    let unit = channel.info().unit;
    let density = match kind.map() {
        Some((_, measure)) => measure == Measure::Density,
        None => kind == Kind::Density,
    };
    match density {
        true if unit.is_empty() => "dB/Hz".to_owned(),
        true => format!("dB ({unit})²/Hz"),
        false => unit.to_owned(),
    }
}

/// Text of the line over a drawing
fn told(says: impl Into<String>) -> Text {
    small(SharedString::from(says.into()))
        .text_color(ink_3())
        .px(px(5.0))
}

/// What is measured, and in which time if it isn't the whole flight
fn measured(says: String, key: &Key, player: &Player) -> Text {
    let whole = key.time == (0.0, player.flight.end());
    told(match whole {
        true => says,
        false => {
            let (from, to) = key.time;
            format!("{says}, {} to {}", clock(from), clock(to))
        }
    })
}

/// The two ends of what a filter takes out, if it is a band
fn band(filter: &Filter) -> Option<(f64, f64)> {
    match (filter.kind, filter.cutoff_hz, filter.max_hz) {
        (FilterKind::Notch, Some(cutoff), _) => Some((cutoff, 2.0 * filter.hz - cutoff)),
        (FilterKind::DynamicNotch, _, Some(max)) => Some((filter.hz, max)),
        _ => None,
    }
}

/// The name of a filter beside its line, readable over the other lines
fn filter_named(
    p: Painter,
    name: &str,
    [x, y]: [f32; 2],
    // The edge it doesn't go past
    right: f32,
    (ground, ink): (Hsla, Hsla),
) -> Painter {
    // About, in this font
    let width = name.chars().count() as f32 * 5.7 + 4.0;
    let is_before = x + 3.0 + width > right;
    let (left, at, align) = match is_before {
        true => (x - 3.0 - width, x - 5.0, CanvasTextAlign::Right),
        false => (x + 3.0, x + 5.0, CanvasTextAlign::Left),
    };
    p.fill_color(ground)
        .fill_rect(left, y - 7.0, width, 14.0)
        .fill_color(ink)
        .text_align(align)
        .fill_text(name, at, y)
}

fn errors(done: Shared<Done>, player: &Player) -> View {
    let says = "Mean error in °/s, by the rate asked for".to_owned();
    let says = measured(says, &done.0.key, player);
    let pointed = signal(None::<f32>);
    let drawn = painted(move |w, h| {
        let Worked::Error(error, _) = &done.0.worked else {
            return Painter::new();
        };
        let error: &ErrorBySetpoint = error;
        let end = (error.error.len() as f64).max(ERROR_SHOWN);
        let groups = error.groups(end, ERROR_GROUPS);
        let most = groups.iter().filter(|v| v.is_finite());
        let most = most.fold(1.0_f64, |most, v| most.max(*v));
        let plot = Plot::new(w, h, (0.0, end), (0.0, most * 1.15));
        let mut p = plot.grid(|asked| format!("{asked:.0} °/s"), |v| number(v, 0));
        let width = end / ERROR_GROUPS as f64;
        let ink = color(hue(Hue::Blue));
        let over = pointed.get().filter(|x| plot.has(*x));
        let over = over.map(|x| (plot.t(x) / width) as usize);
        for (index, value) in groups.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            let from = plot.x(index as f64 * width) + 2.0;
            let to = plot.x((index + 1) as f64 * width) - 2.0;
            let y = plot.y(*value);
            p = p
                .fill_color(ink.opacity(if over == Some(index) { 1.0 } else { 0.75 }))
                .fill_rect(from, y, (to - from).max(1.0), plot.bottom - y);
            if to - from > 24.0 {
                p = p
                    .font(CANVAS_MONO)
                    .fill_color(color(INK))
                    .text_align(CanvasTextAlign::Center)
                    .fill_text(&number(*value, 1), (from + to) / 2.0, y - 8.0);
            }
        }
        p
    });
    view()
        .flex_1()
        .child(figures().child(says))
        .child(points(drawn, pointed))
}
