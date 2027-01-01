//! A chart of the flight's channels over time.

use dronerefly_flight_display::chart::{line_value, traces, two_packs, value_text, Pen, Trace};
use dronerefly_flight_display::format::{clock, minutes, number};
use dronerefly_flight_display::window::Rescale;
use dronerefly_flight_display::{Chart, ChartOptions, Curves, Hue, Tone, Units, Zone};
use dronerefly_model::{Channel, Quantity};
use dronerefly_session::Channels;

use crate::paint::{state, Align, Drawing, Op, Rect, Stroke, Tint, Written};
use crate::time::Across;

/// Of the values written at the left of the lines
pub const LEFT: f32 = 46.0;
pub const RIGHT: f32 = 10.0;
/// The same, of the values of a second scale
const RIGHT_VALUES: f32 = 42.0;
const TOP: f32 = 4.0;
/// Under the lines, with the times written and without
const TIMES: f32 = 18.0;
const NO_TIMES: f32 = 5.0;

/// The flight, as all its views read it
#[derive(Clone, Copy)]
pub struct Read<'a> {
    pub channels: Channels<'a>,
    pub curves: &'a Curves,
    /// The time shown, from one second to another
    pub range: (f64, f64),
    pub units: Units,
}

/// The room of a chart, and whether the times are written under it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub w: f32,
    pub h: f32,
    pub times: bool,
}

/// A chart and its lines
#[derive(Debug, Clone)]
pub struct Lines {
    pub chart: Chart,
    pub traces: Vec<Trace>,
    options: ChartOptions,
}

/// Where the values are in a room
struct Scale {
    across: Across,
    bottom: f32,
    low: f64,
    high: f64,
    /// The lowest and the highest of the lines on the right, which have a scale of their own
    right: Option<(f64, f64)>,
}

impl Scale {
    fn y(&self, v: f64) -> f32 {
        let share = (v - self.low) / (self.high - self.low).max(1e-9);
        self.bottom - (self.bottom - TOP) * share as f32
    }

    /// A value of a line as the scale on the left has it
    fn place(&self, line: &Trace, v: f64) -> f64 {
        match (line.right, self.rescale()) {
            (true, Some(scale)) => scale.to_left(v),
            _ => v,
        }
    }

    fn rescale(&self) -> Option<Rescale> {
        let left = (self.low, self.high);
        self.right.map(|right| Rescale { right, left })
    }
}

/// Has the curves of the lines a host gave, which may be of no chart
pub fn prepare(curves: &mut Curves, options: &ChartOptions, channels: Channels, units: Units) {
    if options.lines.is_some() {
        for line in traces(Chart::Lines, options, false, channels, units) {
            curves.ensure(line.channel, channels);
        }
    }
}

impl Lines {
    /// Those of a chart that the flight has values for
    pub fn new(chart: Chart, options: &ChartOptions, read: &Read) -> Lines {
        let packs = two_packs(read.channels.flight);
        let mut lines = traces(chart, options, packs, read.channels, read.units);
        lines.retain(|line| read.curves.has(line.channel));
        Lines {
            chart,
            traces: lines,
            options: options.clone(),
        }
    }

    /// The times across the chart, `w` wide
    pub fn across(&self, w: f32, (from, to): (f64, f64)) -> Across {
        let has_right = self.traces.iter().any(|line| line.right && line.drawn);
        let right = if has_right { RIGHT_VALUES } else { RIGHT };
        Across {
            left: LEFT,
            right: (w - right).max(LEFT + 1.0),
            from,
            to,
        }
    }

    /// A value a host gave for the scale on the left, in the user's units
    fn given(&self, units: Units, v: f64) -> f64 {
        let line = self.traces.iter().find(|line| !line.right);
        line.map_or(v, |line| units.convert(line.channel.info().quantity, v))
    }

    /// What a line says at a time, with its unit
    pub fn value(&self, line: &Trace, read: &Read, t: f64) -> String {
        value_text(self.chart, line, read.channels, read.units, t)
    }

    fn shown<'a>(&'a self, hidden: &'a [Channel]) -> impl Iterator<Item = &'a Trace> + Clone {
        let lines = self.traces.iter();
        lines.filter(|line| line.drawn && !hidden.contains(&line.channel))
    }

    fn scale(&self, read: &Read, hidden: &[Channel], room: Room) -> Scale {
        let across = self.across(room.w, read.range);
        let width = (across.right - across.left) as usize;
        let (flight, curves) = (read.channels.flight, read.curves);
        let held = self
            .chart
            .scale(flight, &self.traces, read.units, curves.yaw_shown);
        let extent = |right: bool| {
            let lines = self.shown(hidden).filter(|line| line.right == right);
            curves.extent(lines, read.range, width, read.units)
        };
        let (mut low, mut high) = held.or_else(|| extent(false)).unwrap_or((0.0, 1.0));
        if let Some(range) = self.options.range {
            let given = |v: Option<f64>| v.map(|v| self.given(read.units, v));
            let (from, to) = (given(range.min), given(range.max));
            let (from, to) = (from.unwrap_or(low), to.unwrap_or(high));
            if to > from {
                (low, high) = (from, to);
            }
        }
        let foot = if room.times { TIMES } else { NO_TIMES };
        Scale {
            across,
            bottom: (room.h - foot).max(TOP + 1.0),
            low,
            high,
            right: extent(true),
        }
    }

    /// The lines, over their grid and their zones
    pub fn draw(&self, read: &Read, hidden: &[Channel], room: Room) -> Drawing {
        let scale = self.scale(read, hidden, room);
        let mut drawing = Drawing::default();
        self.modes(read, &scale, &mut drawing);
        self.zones(read, &scale, &mut drawing);
        self.grid(&scale, room, &mut drawing);
        if room.times {
            times(scale.across, room.h - 7.0, &mut drawing);
        }
        let Across { left, right, .. } = scale.across;
        let clip = Rect::new(left, TOP - 1.0, right - left, scale.bottom - TOP + 2.0);
        drawing.clipped(clip, |drawing| {
            let limits = self.chart.limits(read.channels.flight);
            let has_own = self.options.zones.is_none();
            for limit in limits.into_iter().filter(|_| has_own) {
                let y = scale.y(limit);
                let stroke = Stroke::new(Tint::Error.opacity(0.6), 1.0).dashed(4.0);
                drawing.segment([left, y], [right, y], stroke);
            }
            for line in self.shown(hidden) {
                curve(line, read, &scale, drawing);
            }
        });
        drawing
    }

    fn zones(&self, read: &Read, scale: &Scale, drawing: &mut Drawing) {
        let Scale { low, high, .. } = *scale;
        let Across { left, right, .. } = scale.across;
        let flight = read.channels.flight;
        let zones = match &self.options.zones {
            Some(zones) => {
                let given = |zone: &Zone| Zone {
                    from: self.given(read.units, zone.from),
                    to: self.given(read.units, zone.to),
                    ..*zone
                };
                zones.iter().map(given).collect()
            }
            None => self.chart.zones(flight, read.units, || high, high),
        };
        for zone in zones {
            let (from, to) = (zone.from.clamp(low, high), zone.to.clamp(low, high));
            let tint = match zone.tone {
                Tone::Caution => Tint::Warning,
                Tone::Danger => Tint::Error,
            };
            let top = scale.y(to);
            let rect = Rect::new(left, top, right - left, scale.y(from) - top);
            drawing.rect(rect, tint.opacity(0.1));
        }
    }

    /// The flight modes behind the lines, where there are several. Not with zones, whose colors
    /// theirs would be taken for
    fn modes(&self, read: &Read, scale: &Scale, drawing: &mut Drawing) {
        let modes = &read.curves.modes;
        let has_zones = self.options.zones.is_some() || self.chart.has_zones();
        if !self.options.modes || has_zones || modes.len() < 2 {
            return;
        }
        let across = scale.across;
        for mode in modes {
            let (from, to) = (mode.from.max(across.from), mode.to.min(across.to));
            if from >= to {
                continue;
            }
            let (left, right) = (across.x(from), across.x(to));
            let ink = match mode.shade {
                Some(shade) => state(shade, &mode.label),
                None => Tint::Hue(Hue::Gray),
            };
            let room = Rect::new(left, TOP, right - left, scale.bottom - TOP);
            drawing.rect(room, ink.opacity(0.07));
            if right - left > 30.0 {
                let room = Rect::new(left, TOP, right - left - 4.0, 16.0);
                drawing.clipped(room, |drawing| {
                    let name = Written::new(&*mode.label, [left + 5.0, TOP + 8.0], Tint::Faint);
                    drawing.write(name.align(Align::Left));
                });
            }
        }
    }

    fn grid(&self, scale: &Scale, room: Room, drawing: &mut Drawing) {
        let Scale { low, high, .. } = *scale;
        let Across { left, right, .. } = scale.across;
        let stroke = Stroke::new(Tint::Line, 1.0);
        for t in scale.across.ticks() {
            let x = scale.across.x(t);
            drawing.segment([x, TOP], [x, scale.bottom], stroke);
        }
        let is_duration = |line: &Trace| line.channel.info().quantity == Quantity::Duration;
        let duration = self.traces.iter().any(is_duration);
        let most = f64::from((scale.bottom - TOP) / 34.0);
        let values = match duration {
            true => round(low / 60.0, high / 60.0, most)
                .into_iter()
                .map(|v| v * 60.0)
                .collect(),
            false => round(low, high, most),
        };
        let decimals = decimals_of(&values);
        for v in values {
            let y = scale.y(v);
            drawing.segment([left, y], [right, y], stroke);
            // Not cut by the edges
            if y > TOP + 3.0 && y < room.h - 5.0 {
                let text = match duration {
                    true => minutes(v),
                    false => number(v, decimals),
                };
                drawing.text(text, [left - 6.0, y], Align::Right, Tint::Faint);
            }
        }
        let Some(rescale) = scale.rescale() else {
            return;
        };
        // Round too, so beside the lines of the grid
        let values = round(rescale.right.0, rescale.right.1, most);
        let decimals = decimals_of(&values);
        for v in values {
            let y = scale.y(rescale.to_left(v));
            if y > TOP + 3.0 && y < room.h - 5.0 {
                let at = [right + 6.0, y];
                drawing.text(number(v, decimals), at, Align::Left, Tint::Faint);
            }
        }
    }

    /// The playhead, the time `pointed` by the pointer and the values read there, over the lines
    pub fn cursor(
        &self,
        read: &Read,
        hidden: &[Channel],
        room: Room,
        playhead: f64,
        pointed: Option<f64>,
    ) -> Drawing {
        let scale = self.scale(read, hidden, room);
        let Scale { across, bottom, .. } = scale;
        let mut drawing = Drawing::default();
        let inside = |t: f64| (across.from..=across.to).contains(&t);
        let mut upright = |t: f64, stroke: Stroke| {
            if inside(t) {
                let x = across.x(t);
                drawing.segment([x, TOP], [x, bottom], stroke.round());
            }
        };
        if let Some(t) = pointed {
            upright(t, Stroke::new(Tint::Faint, 1.0));
        }
        upright(playhead, Stroke::new(Tint::Accent, 1.5));
        let t = pointed.unwrap_or(playhead);
        if !inside(t) {
            return drawing;
        }
        for line in self.shown(hidden) {
            let value = read.channels.value_at(line.channel, t);
            let Some(v) = value.filter(|v| v.is_finite()) else {
                continue;
            };
            let v = scale.place(line, line_value(line, read.units, v));
            if v < scale.low || v > scale.high {
                continue;
            }
            drawing.0.push(Op::Dot {
                at: [across.x(t), scale.y(v)],
                radius: 4.0,
                fill: Tint::Of(line.color).into(),
                edge: Some(Stroke::new(Tint::Content, 1.5)),
            });
        }
        drawing
    }
}

/// A line of a chart, where it has values
fn curve(line: &Trace, read: &Read, scale: &Scale, drawing: &mut Drawing) {
    let across = scale.across;
    let tint = Tint::Of(line.color);
    let (width, opacity) = match line.pen {
        Pen::Solid | Pen::Area => (1.5, 1.0),
        Pen::Thin => (1.0, 0.9),
        Pen::Faint => (1.0, 0.4),
    };
    let stroke = Stroke::new(tint.opacity(opacity), width);
    let most = (across.right - across.left) as usize;
    let runs = read.curves.runs(line.channel, across.from, across.to, most);
    for run in runs {
        let at = |[t, v]: &[f64; 2]| {
            let v = scale.place(line, line_value(line, read.units, *v));
            [across.x(*t), scale.y(v)]
        };
        let points: Vec<_> = run.iter().map(at).collect();
        let (first, last) = (points[0][0], points[points.len() - 1][0]);
        if line.pen != Pen::Area {
            drawing.line(points, stroke);
            continue;
        }
        drawing.line(points.clone(), stroke);
        let mut points = points;
        points.extend([[last, scale.bottom], [first, scale.bottom]]);
        drawing.shape(points, tint.opacity(0.16));
    }
}

/// The times along an axis, centered on where they are
pub fn times(across: Across, y: f32, drawing: &mut Drawing) {
    for t in across.ticks() {
        let x = across.x(t);
        if x > across.left + 14.0 && x < across.right - 14.0 {
            drawing.text(clock(t), [x, y], Align::Center, Tint::Faint);
        }
    }
}

/// Round values between two, about `most` of them
pub fn round(low: f64, high: f64, most: f64) -> Vec<f64> {
    let rough = (high - low) / most.max(1.0);
    if !(rough.is_finite() && rough > 0.0) {
        return Vec::new();
    }
    let power = 10f64.powf(rough.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0].map(|by| by * power);
    let step = steps.into_iter().find(|s| *s >= rough).unwrap_or(steps[3]);
    let (first, last) = ((low / step).ceil() as i64, (high / step).floor() as i64);
    (first..=last).map(|i| i as f64 * step).collect()
}

/// The decimals that tell round values apart
pub fn decimals_of(values: &[f64]) -> usize {
    match values {
        [first, second, ..] => (-(second - first).log10() - 1e-9).ceil().clamp(0.0, 4.0) as usize,
        // Alone, it may be of any step
        [only] => (0..4)
            .find(|by| (only * 10f64.powi(*by)).fract() == 0.0)
            .unwrap_or(4) as usize,
        [] => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dronerefly_flight_display::{LineSpec, ValueRange};
    use dronerefly_model::{BatteryChannel, BatteryId, Flight, FlightData, Stream, Values};

    use super::*;

    #[test]
    fn the_values_written_are_round() {
        assert_eq!(round(0.0, 100.0, 5.0), [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(round(-3.0, 12.0, 3.0), [0.0, 5.0, 10.0]);
        assert!(round(2.0, 2.0, 3.0).is_empty());
        // Of a flight that stays low, by half a meter
        assert_eq!(decimals_of(&round(-0.5, 5.4, 14.0)), 1);
        assert_eq!(decimals_of(&round(0.0, 0.1, 4.0)), 2);
        assert_eq!(decimals_of(&round(0.0, 10.0, 10.0)), 0);
        assert_eq!(decimals_of(&[0.5]), 1);
    }

    /// A minute of height, which climbs by a meter each second, without its tenth one
    fn flight() -> Flight {
        let mut heights: Vec<f32> = (0..=60).map(|t| t as f32).collect();
        heights[10] = f32::NAN;
        let mut data = FlightData::default();
        data.streams.push(Stream::sampled(
            "main",
            (0..=60).map(f64::from).collect(),
            [(HEIGHT, Values::F32(heights))].into(),
        ));
        Flight::new(data)
    }

    const HEIGHT: Channel = Channel::HeightAboveTakeoff;
    const ROOM: Room = Room {
        w: 456.0,
        h: 222.0,
        times: true,
    };

    fn with_lines(check: impl Fn(&Lines, &Read)) {
        let flight = Arc::new(flight());
        let mut curves = Curves::default();
        curves.prepare(&flight, None);
        let read = Read {
            channels: Channels {
                flight: &flight,
                ground: None,
            },
            curves: &curves,
            range: (0.0, 60.0),
            units: Units::METRIC,
        };
        check(
            &Lines::new(Chart::Height, &ChartOptions::default(), &read),
            &read,
        );
    }

    #[test]
    fn a_line_breaks_where_its_values_are_missing_and_stays_in_its_room() {
        with_lines(|lines, read| {
            assert_eq!(lines.traces.len(), 1);
            let Drawing(ops) = lines.draw(read, &[], ROOM);
            let inside = ops.iter().skip_while(|op| !matches!(op, Op::Clip { .. }));
            let curves: Vec<_> = inside
                .filter_map(|op| match op {
                    Op::Line { points, .. } => Some(points),
                    _ => None,
                })
                .collect();
            assert_eq!(curves.len(), 2);
            let (first, last) = (curves[0][0], curves[1][curves[1].len() - 1]);
            assert_eq!((first[0], last[0]), (LEFT, ROOM.w - RIGHT));
            assert!(first[1] > last[1] && last[1] > TOP && first[1] < ROOM.h - TIMES);
            assert_eq!(ops.last(), Some(&Op::Back));
            // Hidden, the line leaves its grid alone
            let Drawing(hidden) = lines.draw(read, &[HEIGHT], ROOM);
            assert!(matches!(
                &hidden[hidden.len() - 2..],
                [Op::Clip { .. }, Op::Back]
            ));
        });
    }

    #[test]
    fn a_host_gives_the_scale_and_the_zones_in_si_units() {
        with_lines(|lines, read| {
            let read = Read {
                units: Units::IMPERIAL,
                ..*read
            };
            let options = ChartOptions {
                range: Some(ValueRange {
                    min: None,
                    max: Some(100.0),
                }),
                zones: Some(vec![Zone {
                    from: 50.0,
                    to: 100.0,
                    tone: Tone::Danger,
                }]),
                ..ChartOptions::default()
            };
            let given = Lines::new(Chart::Height, &options, &read);
            let scale = given.scale(&read, &[], ROOM);
            let own = lines.scale(&read, &[], ROOM);
            assert!((scale.high - 328.084).abs() < 0.01 && scale.low == own.low);
            let Drawing(ops) = given.draw(&read, &[], ROOM);
            let Some(Op::Rect { rect, .. }) = ops.first() else {
                panic!("no zone");
            };
            assert!((rect.y - TOP).abs() < 0.01 && rect.h > 50.0);
        });
    }

    #[test]
    fn a_second_unit_has_a_scale_on_the_right() {
        let mut data = FlightData::default();
        let charge = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        let of = |from: f32, by: f32| {
            let values = (0..=60).map(|t| from + by * t as f32);
            Values::F32(values.collect())
        };
        data.streams.push(Stream::sampled(
            "main",
            (0..=60).map(f64::from).collect(),
            [(HEIGHT, of(0.0, 1.0)), (charge, of(90.0, -0.5))].into(),
        ));
        let flight = Arc::new(Flight::new(data));
        let mut curves = Curves::default();
        curves.prepare(&flight, None);
        let read = Read {
            channels: Channels {
                flight: &flight,
                ground: None,
            },
            curves: &curves,
            range: (0.0, 60.0),
            units: Units::METRIC,
        };
        let line = |channel: Channel| LineSpec {
            channel: channel.id(),
            label: None,
            color: None,
            style: Default::default(),
        };
        let options = ChartOptions {
            lines: Some(vec![line(HEIGHT), line(charge)]),
            ..ChartOptions::default()
        };
        let lines = Lines::new(Chart::Lines, &options, &read);
        assert_eq!(lines.across(456.0, read.range).right, 414.0);
        // Each goes from edge to edge, the one up and the other down
        let Drawing(ops) = lines.draw(&read, &[], ROOM);
        let curves: Vec<_> = ops
            .iter()
            .skip_while(|op| !matches!(op, Op::Clip { .. }))
            .filter_map(|op| match op {
                Op::Line { points, .. } => Some((points[0][1], points[points.len() - 1][1])),
                _ => None,
            })
            .collect();
        let [(a, b), (c, d)] = curves[..] else {
            panic!("{curves:?}");
        };
        assert!((a - d).abs() < 0.5 && (b - c).abs() < 0.5 && a > b);
    }

    #[test]
    fn the_values_are_read_under_the_pointer_or_at_the_playhead() {
        with_lines(|lines, read| {
            let dot = |playhead, pointed| {
                let Drawing(ops) = lines.cursor(read, &[], ROOM, playhead, pointed);
                ops.into_iter().find_map(|op| match op {
                    Op::Dot { at, .. } => Some(at[0]),
                    _ => None,
                })
            };
            assert_eq!(dot(30.0, None), Some(246.0));
            assert_eq!(dot(30.0, Some(15.0)), Some(146.0));
            // Out of the time shown
            assert_eq!(dot(90.0, None), None);
            assert_eq!(lines.value(&lines.traces[0], read, 30.0), "30.0 m");
        });
    }
}
