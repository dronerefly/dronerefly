//! Writes the tuning charts of the home's visualization suite, as the app's own code draws them, to
//! `src/data/suite/drawings.json`: of one Blackbox log, a few seconds around one time. They are in shares
//! of their room, for the page to stretch them without their texts.
//!
//! `suite-drawings <log> <seconds>`

use std::error::Error;
use std::fmt::Write;
use std::sync::Arc;

use dronerefly_flight_display::{Chart, ChartOptions, Curves, Units};
use dronerefly_flight_drawing::chart::{Lines, Read, Room, LEFT, RIGHT};
use dronerefly_flight_drawing::paint::{Align, Color, Op, Rgba, Tint, Written};
use dronerefly_flight_log::{open, OpenOptions};
use dronerefly_model::Angle;
use dronerefly_session::Channels;
use serde_json::{json, Value};

const CHARTS: [(&str, Chart); 4] = [
    ("tracking", Chart::Tracking(Angle::Roll)),
    ("pid", Chart::Pid(Angle::Roll)),
    ("dterm", Chart::DTerm),
    ("motors", Chart::Motors),
];
/// The seconds shown before the time looked at, and after it
const AROUND: (f64, f64) = (1.2, 1.0);
/// About as large as the page shows them: what is written along them depends on it
const ROOM: Room = Room {
    w: 400.0,
    h: 176.0,
    times: true,
};
/// The lines of a chart, in its room
const TOP: f32 = 4.0;
const BOTTOM: f32 = ROOM.h - 18.0;

/// A color as the page has it, which follows its theme
fn css(color: Color) -> String {
    let name = match color.tint {
        Tint::Accent => "accent",
        Tint::Content => "bg",
        Tint::Control => "controls",
        Tint::Ink => "ink",
        Tint::Soft => "ink-2",
        Tint::Faint => "ink-3",
        Tint::Line => "line",
        Tint::Warning => "warning",
        Tint::Error => "error",
        tint => {
            let [light, dark] = tint
                .both()
                .map(|Rgba([r, g, b], _)| format!("#{r:02x}{g:02x}{b:02x}"));
            return match light == dark {
                true => light,
                false => format!("light-dark({light},{dark})"),
            };
        }
    };
    format!("var(--color-{name})")
}

fn path(points: &[[f32; 2]], close: bool) -> String {
    let mut d = String::new();
    for (index, [x, y]) in points.iter().enumerate() {
        let _ = write!(d, "{}{x:.1} {y:.1}", if index == 0 { "M" } else { "L" });
    }
    d + if close { "Z" } else { "" }
}

/// Across the lines of a chart and down them, from 0 to 1
fn share([x, y]: [f32; 2]) -> [f32; 2] {
    let right = ROOM.w - RIGHT;
    [(x - LEFT) / (right - LEFT), (y - TOP) / (BOTTOM - TOP)].map(|v| (v * 1e4).round() / 1e4)
}

/// In a box of 1000 × 100
fn stretched(points: &[[f32; 2]], close: bool) -> String {
    let points: Vec<_> = points.iter().map(|at| share(*at)).collect();
    let points: Vec<_> = points
        .iter()
        .map(|[x, y]| [x * 1000.0, y * 100.0])
        .collect();
    path(&points, close)
}

fn chart(chart: Chart, read: &Read, t: f64) -> Value {
    let options = ChartOptions {
        modes: false,
        ..ChartOptions::default()
    };
    let lines = Lines::new(chart, &options, read);
    let legend: Vec<_> = lines
        .traces
        .iter()
        .map(|line| json!({ "label": line.name, "color": css(Tint::Of(line.color).into()), "value": lines.value(line, read, t) }))
        .collect();
    let (mut x, mut y, mut grid, mut bands, mut drawn) = (vec![], vec![], vec![], vec![], vec![]);
    for op in lines.draw(read, &[], ROOM).0 {
        match op {
            Op::Text(Written { text, at, align: Align::Right, .. }) => {
                y.push(json!({ "at": share(at)[1], "label": text }));
            }
            Op::Text(Written { text, at, .. }) => x.push(json!({ "at": share(at)[0], "label": text })),
            Op::Rect { rect, fill, .. } => {
                let (from, to) = (share([0.0, rect.y])[1], share([0.0, rect.y + rect.h])[1]);
                bands.push(json!({ "from": from, "to": to, "color": css(fill), "opacity": fill.opacity }));
            }
            Op::Line { points, stroke } if stroke.color.tint == Tint::Line => grid.push(stretched(&points, false)),
            // The limit of the motors or of the PID, far from what the lines do
            Op::Line { points, .. } if points.iter().all(|at| !(0.0..=1.0).contains(&share(*at)[1])) => {}
            Op::Line { points, stroke } => drawn.push(json!({
                "d": stretched(&points, false), "color": css(stroke.color), "opacity": stroke.color.opacity, "width": stroke.width,
                "dash": stroke.dash,
            })),
            Op::Shape { points, fill } => {
                drawn.push(json!({ "d": stretched(&points, true), "fill": css(fill), "opacity": fill.opacity }));
            }
            Op::Clip { .. } | Op::Back => {}
            op => unimplemented!("{op:?}"),
        }
    }
    let mut dots = vec![];
    let mut cursor = None;
    for op in lines.cursor(read, &[], ROOM, t, None).0 {
        match op {
            Op::Line { points, .. } => cursor = Some(share(points[0])[0]),
            Op::Dot { at, fill, .. } => dots.push(json!({ "at": share(at), "color": css(fill) })),
            op => unimplemented!("{op:?}"),
        }
    }
    json!({
        "title": chart.title(), "legend": legend, "x": x, "y": y, "grid": grid.concat(),
        "bands": bands, "lines": drawn, "cursor": cursor, "dots": dots,
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [file, t] = &args[..] else {
        return Err("suite-drawings <flight> <seconds>".into());
    };
    let t: f64 = t.parse()?;
    let flight = Arc::new(open(std::fs::read(file)?, OpenOptions::default())?);
    let mut curves = Curves::default();
    curves.prepare(&flight, None);
    let read = Read {
        channels: Channels {
            flight: &flight,
            ground: None,
        },
        curves: &curves,
        range: (t - AROUND.0, t + AROUND.1),
        units: Units::METRIC,
    };
    let charts: serde_json::Map<_, _> = CHARTS
        .iter()
        .map(|(name, of)| ((*name).to_owned(), chart(*of, &read, t)))
        .collect();
    println!("{}", json!({ "charts": charts }));
    Ok(())
}
