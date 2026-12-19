//! The icons the user can give a layout, from Lucide

use std::path::Path;

use kurbo::{BezPath, Circle, Line, PathEl, RoundedRect, Shape};
use serde_json::Value;

/// Where the icons go, from the root of the repo
const ICONS: &str = "apps/app/assets/icons/icons.txt";

/// How far the lines may be from the curves they stand for, on the icons' 24-unit grid
const TOLERANCE: f64 = 0.03;

/// The icons kept, by their name in Lucide, in the order the user sees them, six in a row: what a
/// layout shows, or what it is for
#[rustfmt::skip]
const KEPT: [&str; 30] = [
    "drone", "send", "plane-takeoff", "plane-landing", "route", "map",
    "map-pin", "compass", "crosshair", "mountain", "satellite", "signal",
    "gauge", "activity", "chart-line", "step-response", "table", "timer",
    "fan", "battery-full", "zap", "thermometer", "wind", "radar",
    "gamepad-2", "camera", "video", "triangle-exclamation-point", "wrench", "clipboard-check",
];

/// Our own icons among them, in the same lines, where Lucide has none: the step response is the
/// app's icon of the PID tuning (`Icon::Step` of the viewer)
const OWN: [(&str, &str); 1] = [(
    "step-response",
    "3 19 7 19 7 11 10 11;7 19 10 19 10.7 17.4 11.4 13.6 12.1 9.9 12.8 7.5 13.4 7.2 14.1 8.4 14.8 10.3 15.5 12 16.2 12.9 16.9 12.8 17.6 12 18.2 11 18.9 10.3 19.6 10 20.3 10.2 21 10.7",
)];

/// Writes the icons kept, one per line: its name and its lines, each the x and y of its
/// points, separated by a tab. A closed line ends where it starts.
pub fn icons(folder: Option<&str>) -> Result<(), String> {
    let folder = Path::new(folder.ok_or("usage: cargo xtask icons <folder>")?);
    let read = |name: &str| -> Result<String, String> {
        let path = folder.join(name);
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let json = |name: &str| -> Result<Value, String> {
        serde_json::from_str(&read(name)?).map_err(|error| format!("{name}: {error}"))
    };
    let nodes = json("icon-nodes.json")?;
    let mut out = String::new();
    for name in KEPT {
        if let Some((_, lines)) = OWN.iter().find(|(own, _)| *own == name) {
            out += &format!("{name}\t{lines}\n");
            continue;
        }
        let shapes = nodes[name].as_array().ok_or(format!("no icon {name}"))?;
        let mut lines = Vec::new();
        for shape in shapes {
            let path = path(shape).ok_or(format!("{name}: unknown shape {shape}"))?;
            lines.extend(flatten(&path));
        }
        out += &format!("{name}\t{}\n", lines.join(";"));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let to = root.join(ICONS);
    let write = |to: &Path, text: &str| {
        std::fs::write(to, text).map_err(|error| format!("{}: {error}", to.display()))
    };
    write(&to, &out)?;
    write(&to.with_file_name("Lucide-LICENSE.txt"), &read("LICENSE")?)?;
    println!("{} icons, {} bytes: {ICONS}", KEPT.len(), out.len());
    Ok(())
}

/// A shape of an icon, `[tag, attributes]`
fn path(shape: &Value) -> Option<BezPath> {
    let number = |name: &str| -> Option<f64> {
        let value = &shape[1][name];
        value.as_f64().or_else(|| value.as_str()?.parse().ok())
    };
    Some(match shape[0].as_str()? {
        "path" => BezPath::from_svg(shape[1]["d"].as_str()?).ok()?,
        "line" => Line::new(
            (number("x1")?, number("y1")?),
            (number("x2")?, number("y2")?),
        )
        .to_path(TOLERANCE),
        "circle" => Circle::new((number("cx")?, number("cy")?), number("r")?).to_path(TOLERANCE),
        "rect" => {
            let (x, y) = (number("x")?, number("y")?);
            let radius = number("rx").or(number("ry")).unwrap_or(0.0);
            RoundedRect::new(x, y, x + number("width")?, y + number("height")?, radius)
                .to_path(TOLERANCE)
        }
        _ => return None,
    })
}

/// The lines of a path, as text
fn flatten(path: &BezPath) -> Vec<String> {
    let mut lines: Vec<Vec<(i64, i64)>> = Vec::new();
    // In hundredths, the same point twice in a row kept once
    let round = |v: f64| (v * 100.0).round() as i64;
    kurbo::flatten(path, TOLERANCE, |element| match element {
        PathEl::MoveTo(p) => lines.push(vec![(round(p.x), round(p.y))]),
        PathEl::LineTo(p) => {
            if let Some(line) = lines.last_mut() {
                let point = (round(p.x), round(p.y));
                if line.last() != Some(&point) {
                    line.push(point);
                }
            }
        }
        PathEl::ClosePath => {
            if let Some(line) = lines.last_mut() {
                if line.first() != line.last() {
                    line.extend(line.first().copied());
                }
            }
        }
        PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
    });
    let text = |v: i64| format!("{}", v as f64 / 100.0);
    lines
        .iter()
        .map(|line| {
            let points = line.iter().flat_map(|(x, y)| [text(*x), text(*y)]);
            points.collect::<Vec<_>>().join(" ")
        })
        .collect()
}
