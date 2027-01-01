//! What lies over the map: the battery, the status of the aircraft, its figures, its attitude, its
//! sticks and the colors of its track. A host lays them out, and writes their texts.

use dronerefly_flight_display::format::{clock, number};
use dronerefly_flight_display::map_value::MapValue;
use dronerefly_flight_display::sticks::StickMode;
use dronerefly_flight_display::track::{ramp, Track};
use dronerefly_flight_display::{states, Curves, Hue, Shade, Units};
use dronerefly_model::{Angle, BatteryChannel, Channel, Link, Stick};
use dronerefly_session::Channels;

use crate::attitude::{dial, home, home_mark, tilt, Stands, TILT};
use crate::map::choices::{battery, has, has_figure, Display, Layer};
use crate::paint::{palette, state, Color, Drawing, Op, Rect, Stroke, Tint};
use crate::value_at;

pub const INK: Tint = Tint::Pair([palette::INK[0], 0xf4f5f7]);
pub const RED: Tint = Tint::Pair([0xd63a37, 0xff6166]);
pub const AMBER: Tint = Tint::Pair([0xd08a10, 0xffb93d]);
const GREEN: Tint = Tint::Pair([0x1f9d60, 0x5ccf86]);
/// Around what is marked on a bar
const RIM: Tint = Tint::Pair([palette::PANE[0], palette::PANE[1]]);

/// Of what is right on the land, without glass: light over the imagery, which is dark
pub fn on_land(is_pale: bool) -> Tint {
    Tint::Pair([if is_pale { 0x16181d } else { 0xffffff }; 2])
}

const LEGEND: (f32, f32) = (760.0, 230.0);
/// Of a figure, and the least map they show on
const FIGURE: f32 = 67.5;
const FIGURES: (f32, f32) = (200.0, 150.0);

/// The least width and height of a map a layer leaves room on
fn least(layer: Layer) -> (f32, f32) {
    match layer {
        Layer::Status => (320.0, 90.0),
        Layer::Attitude => (660.0, 230.0),
        Layer::Sticks => (340.0, 360.0),
        Layer::Gimbal => (600.0, 330.0),
        Layer::Legend => LEGEND,
        _ => (200.0, 60.0),
    }
}

/// Whether a map of this size has room for a layer
pub fn has_room(layer: Layer, (w, h): (f32, f32)) -> bool {
    let (least_w, least_h) = least(layer);
    w >= least_w && h >= least_h
}

/// Whether the log has at a time what a layer shows: often not yet when it starts. The bar of the
/// battery stays, empty: it is as wide as the map, and would leave a hole.
pub fn is_told(channels: Channels<'_>, layer: Layer, t: f64) -> bool {
    let has = |channel| value_at(channels, channel, t).is_some();
    match layer {
        Layer::Attitude => has(Channel::Attitude(Angle::Roll)),
        Layer::Gimbal => has(Channel::Gimbal(Angle::Pitch)),
        Layer::Sticks => has(Channel::Stick(Stick::Roll)),
        _ => true,
    }
}

/// The charge left, then the time it gives
pub fn charge_told(channels: Channels<'_>, t: f64) -> [String; 2] {
    let now = |channel| value_at(channels, battery(channel), t);
    let charge = now(BatteryChannel::ChargeLevel);
    [
        charge.map_or("–".to_owned(), |v| format!("{v:.0}%")),
        now(BatteryChannel::RemainingFlightTime).map_or("–:––".to_owned(), clock),
    ]
}

/// The charge left along a bar, against what the flight back needs and the warnings the pilot set
pub fn charge(channels: Channels<'_>, t: f64, w: f32, h: f32) -> Drawing {
    let now = |channel| value_at(channels, battery(channel), t);
    let x = |v: f64| w * (v / 100.0).clamp(0.0, 1.0) as f32;
    let y = h / 2.0;
    let mut drawing = Drawing::default();
    let charge = now(BatteryChannel::ChargeLevel);
    let set = |channel| now(channel).filter(|v| *v > 0.0);
    let critical = set(BatteryChannel::CriticalThreshold).unwrap_or(0.0);
    let low = set(BatteryChannel::LowThreshold)
        .unwrap_or(0.0)
        .max(critical);
    drawing.within(rail(w, y), |drawing| {
        let off = Stroke::new(INK.opacity(0.2), 5.0);
        drawing.segment([0.0, y], [w, y], off);
        for (from, to, ink) in [
            (0.0, critical, RED),
            (critical, low, AMBER),
            (low, 100.0, GREEN),
        ] {
            let to = to.min(charge.unwrap_or(0.0));
            if to > from {
                drawing.segment([x(from), y], [x(to), y], Stroke::new(ink, 5.0));
            }
        }
    });
    let Some(charge) = charge else { return drawing };
    for (at, ink) in [(critical, RED), (low, AMBER)] {
        if at > 0.0 {
            knob(&mut drawing, [x(at), y], [2.0, 12.0], ink);
        }
    }
    if let Some(home) = set(BatteryChannel::ReturnCharge) {
        drawing.disc([x(home), y], 8.5, RIM);
        home_mark(&mut drawing, [x(home), y], 7.5);
    }
    let at = [inside(x(charge), w), y];
    knob(&mut drawing, at, [4.0, 13.0], INK);
    drawing
}

/// Keeps what is drawn next within a bar with round ends
fn rail(w: f32, y: f32) -> Op {
    Op::Clip {
        rect: Rect::new(0.0, y - 2.5, w, 5.0),
        radius: 2.0,
    }
}

/// Where a mark is whole on a bar, which may have no room yet
fn inside(x: f32, w: f32) -> f32 {
    x.min(w - 3.0).max(3.0)
}

/// A mark across a bar, round and apart from it
fn knob(drawing: &mut Drawing, [x, y]: [f32; 2], [w, h]: [f32; 2], ink: Tint) {
    for (more, ink) in [(1.0, RIM), (0.0, ink)] {
        let (w, h) = (w + 2.0 * more, h + 2.0 * more);
        let room = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
        drawing.round_rect(room, (w / 2.0).min(2.5), ink);
    }
}

/// Bars of a signal, from 0 to 1, over 20 points
pub fn bars(level: f64, h: f32) -> Drawing {
    let lit = (level * 5.0).ceil() as usize;
    let mut drawing = Drawing::default();
    for index in 0..5 {
        let tall = 4.0 + index as f32 * 2.0;
        let ink = INK.opacity(if index < lit { 0.95 } else { 0.28 });
        let room = Rect::new(index as f32 * 4.0, h - tall, 3.0, tall);
        drawing.rect(room, ink);
    }
    drawing
}

/// A part of the status of the aircraft
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Mode,
    Recording,
    Satellites,
    Link(Link),
}

/// What a part tells at a time
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// Of a dot before it
    pub dot: Option<Color>,
    pub text: Option<String>,
    /// How many of its bars are lit, from 0 to 1
    pub level: Option<f64>,
}

impl Part {
    /// Those of the flight
    pub fn of(channels: Channels<'_>, curves: &Curves) -> Vec<Part> {
        let all = [
            Part::Mode,
            Part::Recording,
            Part::Satellites,
            Part::Link(Link::Uplink),
            Part::Link(Link::Downlink),
        ];
        let is_in = |part: &Part| match part {
            Part::Mode => !curves.modes.is_empty(),
            Part::Recording => !channels.flight.recordings().is_empty(),
            Part::Satellites => has(channels, Channel::GnssSatellites),
            Part::Link(link) => has(channels, Channel::Signal(*link)),
        };
        all.into_iter().filter(is_in).collect()
    }

    pub fn name(self) -> Option<&'static str> {
        match self {
            Part::Mode | Part::Recording => None,
            Part::Satellites => Some("GPS"),
            Part::Link(Link::Uplink) => Some("Up"),
            Part::Link(Link::Downlink) => Some("Down"),
            Part::Link(Link::Overall) => Some("Link"),
        }
    }

    /// None while it has nothing to tell, as with no recording
    pub fn told(self, channels: Channels<'_>, curves: &Curves, t: f64) -> Option<Told> {
        let now = |channel| value_at(channels, channel, t);
        match self {
            Part::Mode => {
                let mode = states::mode_at(&curves.modes, t);
                let dot = mode.map_or(Tint::Hue(Hue::Gray), |mode| {
                    state(mode.shade.unwrap_or(Shade::Normal), "")
                });
                let text = mode.map_or("No mode".to_owned(), |mode| mode.label.clone());
                Some(Told {
                    dot: Some(dot.into()),
                    text: Some(text),
                    level: None,
                })
            }
            Part::Recording => {
                let recording = channels.flight.recording_at(t)?;
                Some(Told {
                    dot: Some(RED.into()),
                    text: Some(clock(t - recording.span.start)),
                    level: None,
                })
            }
            Part::Satellites => {
                let count = now(Channel::GnssSatellites);
                Some(Told {
                    dot: None,
                    text: Some(count.map_or("–".to_owned(), |v| format!("{v:.0}"))),
                    // Fifteen satellites are plenty
                    level: Some(count.unwrap_or(0.0) / 15.0),
                })
            }
            Part::Link(link) => Some(Told {
                level: Some(now(Channel::Signal(link)).unwrap_or(0.0) / 100.0),
                ..Told::default()
            }),
        }
    }
}

/// The figures chosen that the flight has: the first where a map of this size has no room for all
pub fn figures(channels: Channels<'_>, display: &Display, (w, h): (f32, f32)) -> Vec<MapValue> {
    if w < FIGURES.0 || h < FIGURES.1 {
        return Vec::new();
    }
    // Between the attitude and the legend, where they are
    let beside = match w {
        w if w >= LEGEND.0 && display.shows(Layer::Legend) => 170.0,
        w if w >= least(Layer::Attitude).0 && display.shows(Layer::Attitude) => 110.0,
        _ => 10.0,
    };
    let room = ((w - 2.0 * beside - 10.0) / FIGURE) as usize;
    let figures = display.figures.iter().copied();
    let figures = figures.filter(|figure| has_figure(channels, *figure));
    figures.take(room).collect()
}

/// A figure at a time, and its unit
pub fn figure(
    channels: Channels<'_>,
    units: Units,
    figure: MapValue,
    t: f64,
) -> (String, &'static str) {
    let channel = figure.channel_of(channels);
    let value = value_at(channels, channel, t).map_or("–".to_owned(), |v| {
        let value = units.convert(channel.info().quantity, v);
        number(value, figure.precision())
    });
    (value, units.channel_unit(channel))
}

/// The horizon and the headings around it: the north and the way home on its edge
pub fn attitude(channels: Channels<'_>, t: f64, w: f32, h: f32) -> Drawing {
    let angle = |angle| {
        let degrees = value_at(channels, Channel::Attitude(angle), t).unwrap_or(0.0);
        degrees.to_radians() as f32
    };
    let stands = Stands {
        roll: angle(Angle::Roll),
        pitch: angle(Angle::Pitch),
        yaw: Some(angle(Angle::Yaw)),
        home: home(channels, t),
    };
    let mut drawing = Drawing::default();
    drawing.within(middle(w, h, 0.0), |drawing| {
        dial(drawing, &stands, Tint::Pane);
    });
    drawing
}

fn middle(w: f32, h: f32, turn: f32) -> Op {
    Op::Place {
        at: [w / 2.0, h / 2.0],
        turn,
        scale: 1.0,
    }
}

pub fn sticks(channels: Channels<'_>, mode: StickMode, t: f64, w: f32, h: f32) -> Drawing {
    let stick = |stick| value_at(channels, Channel::Stick(stick), t).unwrap_or(0.0) as f32;
    let [left, right] = mode.axes();
    let y = h / 2.0;
    let mut drawing = Drawing::default();
    for (x, [right, up]) in [(27.0, left), (w - 27.0, right)] {
        let (right, up) = (stick(right), stick(up));
        // The gate is round here: a corner is on its edge
        let by = 18.0 / right.hypot(up).max(1.0);
        let to = [x + right * by, y - up * by];
        let line = Stroke::new(INK.opacity(0.25), 1.0);
        drawing.disc([x, y], 26.0, Tint::Pane);
        drawing.circle([x, y], 26.0, line);
        drawing.segment([x - 19.0, y], [x + 19.0, y], line);
        drawing.segment([x, y - 19.0], [x, y + 19.0], line);
        drawing.segment([x, y], to, Stroke::new(INK.opacity(0.8), 2.0));
        drawing.disc(to, 5.5, INK);
    }
    drawing
}

/// How far the camera looks down, on a scale whose `ink` is right over the land
pub fn gimbal(channels: Channels<'_>, t: f64, ink: Tint, w: f32, h: f32) -> Drawing {
    let pitch = value_at(channels, Channel::Gimbal(Angle::Pitch), t);
    let mut drawing = Drawing::default();
    let place = [w - TILT - 2.0, 10.0];
    tilt(&mut drawing, place, h - 20.0, pitch, ink, Tint::Pane);
    drawing
}

/// The needle of a compass, of a view that looks at `heading` radians from the north
pub fn compass(heading: f32, w: f32, h: f32) -> Drawing {
    let mut drawing = Drawing::default();
    drawing.within(middle(w, h, -heading), |drawing| {
        for (ink, tip) in [(RED, -10.0), (INK, 10.0)] {
            drawing.shape(vec![[-3.6, 0.0], [0.0, tip], [3.6, 0.0]], ink);
        }
    });
    drawing
}

/// The colors of the track, from the first to the last
pub fn rainbow(w: f32, h: f32) -> Drawing {
    const PARTS: usize = 40;
    let (y, part) = (h / 2.0, w / PARTS as f32);
    let mut drawing = Drawing::default();
    drawing.within(rail(w, y), |drawing| {
        for index in 0..PARTS {
            let [r, g, b] = ramp(index as f32 / (PARTS - 1) as f32);
            let ink = Tint::Pair([u32::from_be_bytes([0, r, g, b]); 2]);
            let left = index as f32 * part;
            drawing.rect(Rect::new(left, y - 2.5, part + 0.5, 5.0), ink);
        }
    });
    drawing
}

/// The same, with where a value is among them, from 0 to 1
pub fn legend(level: Option<f32>, w: f32, h: f32) -> Drawing {
    let mut drawing = rainbow(w, h);
    if let Some(level) = level {
        let at = [inside(w * level, w), h / 2.0];
        knob(&mut drawing, at, [4.0, h - 2.0], INK);
    }
    drawing
}

/// What the first and the last of the colors tell; none for a track of one color
pub fn legend_ends(track: &Track, units: Units) -> Option<[String; 2]> {
    let (by, (low, high)) = (track.drawn_by, track.range?);
    // The gradient goes the other way where the low values matter
    let ends = match by.low_matters() {
        true => [high, low],
        false => [low, high],
    };
    Some(ends.map(|value| by.text(value, units)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_map_has_room_for_little() {
        assert!(has_room(Layer::Battery, (300.0, 100.0)));
        assert!(!has_room(Layer::Status, (300.0, 100.0)));
        assert!(has_room(Layer::Legend, (760.0, 230.0)));
        assert!(!has_room(Layer::Sticks, (760.0, 230.0)));
    }

    #[test]
    fn a_legend_without_room_is_drawn_still() {
        assert!(!legend(Some(0.5), 0.0, 0.0).0.is_empty());
    }

    #[test]
    fn a_signal_lights_its_bars() {
        let lit = |level| {
            let ops = bars(level, 12.0).0;
            let lit = ops.iter().filter(|op| match op {
                Op::Rect { fill, .. } => fill.opacity > 0.9,
                _ => false,
            });
            lit.count()
        };
        assert_eq!([0.0, 0.1, 0.8, 2.0].map(lit), [0, 1, 4, 5]);
    }
}
