//! The instruments as the panels draw them, written as SVG for the website: what egui would
//! paint, its circles, lines and paths as they are, its text as text in the same fonts, both
//! themes in one; the aircraft of the attitude in a few flat shapes rather than its thousands of
//! triangles, see [`flat`]. Out of the tests that run by default: it reads logs out
//! of the repository.
//!
//! ```sh
//! DRAWINGS_LOG=<a log> DRAWINGS_AT=<seconds> DRAWINGS_OUT=<folder> \
//!     cargo test -p dronerefly-flight-views --release --lib -- --ignored drawings
//! ```

use std::fmt::Write as _;
use std::{env, fs, path::Path};

use dronerefly_model::FlightLog;
use egui::epaint::{ColorMode, Mesh, Shape};
use egui::{Color32, FontFamily, Pos2, Rect, Stroke, Theme};

use super::{attitude, sticks};
use crate::theme::{self, Choice, Palettes};
use crate::StickMode;

/// Draws a panel `size` large in a theme and writes what it paints as SVG, its meshes as
/// `flat` writes them in the rectangle they are drawn in, where it does
fn svg(
    theme: Theme,
    size: [f32; 2],
    draw: impl Fn(&mut egui::Ui),
    flat: &dyn Fn(Rect) -> Option<String>,
) -> String {
    let ctx = egui::Context::default();
    let choice = match theme {
        Theme::Dark => Choice::Dark,
        Theme::Light => Choice::Light,
    };
    theme::apply(&ctx, &Palettes::default(), choice);
    let area = Rect::from_min_size(Pos2::ZERO, size.into());
    let input = || egui::RawInput {
        screen_rect: Some(area),
        ..Default::default()
    };
    let frame = |ui: &mut egui::Ui| {
        theme::follow(ui.ctx(), &Palettes::default());
        draw(ui);
    };
    // A first frame to lay the text out, the second as it is drawn
    let _ = ctx.run_ui(input(), frame);
    let output = ctx.run_ui(input(), frame);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}">"#,
        size[0], size[1]
    );
    for clipped in output.shapes {
        match (&clipped.shape, flat(clipped.clip_rect)) {
            (Shape::Mesh(_), Some(drawn)) => out.push_str(&drawn),
            (shape, _) => write_shape(&mut out, shape),
        }
    }
    out.push_str("</svg>");
    out
}

fn color(c: Color32) -> Option<String> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    match a {
        0 => None,
        255 => Some(format!("#{r:02x}{g:02x}{b:02x}")),
        a => Some(format!("#{r:02x}{g:02x}{b:02x}{a:02x}")),
    }
}

fn paint(fill: Color32, stroke: Stroke) -> String {
    let mut out = format!(r#" fill="{}""#, color(fill).unwrap_or("none".into()));
    if let (Some(c), true) = (color(stroke.color), stroke.width > 0.0) {
        let _ = write!(out, r#" stroke="{c}" stroke-width="{}""#, stroke.width);
    }
    out
}

fn points(points: &[Pos2]) -> String {
    points
        .iter()
        .map(|p| format!("{:.2},{:.2}", p.x, p.y))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write_shape(out: &mut String, shape: &Shape) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| write_shape(out, s)),
        Shape::Circle(c) => {
            let _ = write!(
                out,
                r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}"{}/>"#,
                c.center.x,
                c.center.y,
                c.radius,
                paint(c.fill, c.stroke)
            );
        }
        Shape::LineSegment {
            points: [a, b],
            stroke,
        } => {
            let _ = write!(
                out,
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}"{} stroke-linecap="round"/>"#,
                a.x,
                a.y,
                b.x,
                b.y,
                paint(Color32::TRANSPARENT, *stroke)
            );
        }
        Shape::Path(path) => {
            let stroke = match path.stroke.color {
                ColorMode::Solid(c) => Stroke::new(path.stroke.width, c),
                ColorMode::UV(_) => Stroke::NONE,
            };
            let tag = if path.closed { "polygon" } else { "polyline" };
            let _ = write!(
                out,
                r#"<{tag} points="{}"{} stroke-linejoin="round"/>"#,
                points(&path.points),
                paint(path.fill, stroke)
            );
        }
        Shape::Rect(r) => {
            let _ = write!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{}"{}/>"#,
                r.rect.min.x,
                r.rect.min.y,
                r.rect.width(),
                r.rect.height(),
                r.corner_radius.nw,
                paint(r.fill, r.stroke)
            );
        }
        Shape::Text(text) => {
            let galley = &text.galley;
            let Some(section) = galley.job.sections.first() else {
                return;
            };
            let format = &section.format;
            let fill = text.override_text_color.unwrap_or(format.color);
            let Some(fill) = color(fill.gamma_multiply(text.opacity_factor)) else {
                return;
            };
            let (family, weight) = match &format.font_id.family {
                FontFamily::Monospace => ("var(--font-mono)", 400),
                FontFamily::Name(name) if &**name == "semibold" => ("var(--font-sans)", 600),
                FontFamily::Name(name) if &**name == "medium" => ("var(--font-sans)", 500),
                _ => ("var(--font-sans)", 400),
            };
            for row in &galley.rows {
                let line: String = row.row.glyphs.iter().map(|g| g.chr).collect();
                if line.trim().is_empty() {
                    continue;
                }
                let rect = row.rect();
                let at = text.pos + rect.center().to_vec2();
                let _ = write!(
                    out,
                    r#"<text x="{:.2}" y="{:.2}" text-anchor="middle" dominant-baseline="central" style="white-space:pre;font:{weight} {}px {family}" fill="{fill}">{}</text>"#,
                    at.x,
                    at.y,
                    format.font_id.size,
                    escape(&line)
                );
            }
        }
        Shape::Mesh(mesh) => write_mesh(out, mesh),
        _ => {}
    }
}

/// A mesh's triangles in their order, each in the mean of its corners' colors, those of a color
/// in a row as one path; edged in it where opaque, so that no seam shows between them. The
/// see-through edges egui smooths its meshes with are left out: the SVG is smoothed where it is
/// drawn.
fn write_mesh(out: &mut String, mesh: &Mesh) {
    let mut runs: Vec<(Color32, String)> = Vec::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let corners = [0, 1, 2].map(|k| &mesh.vertices[t[k] as usize]);
        let colors = corners.map(|v| v.color.to_srgba_unmultiplied());
        if colors.iter().any(|c| c[3] == 0) {
            continue;
        }
        // Each channel to a step of 4: the shades of the light don't show finer
        let mean = |k: usize| {
            let mean = colors.iter().map(|c| u32::from(c[k])).sum::<u32>() / 3;
            if k == 3 {
                mean as u8
            } else {
                ((mean + 2) / 4 * 4).min(255) as u8
            }
        };
        let fill = Color32::from_rgba_unmultiplied(mean(0), mean(1), mean(2), mean(3));
        if runs.last().is_none_or(|(c, _)| *c != fill) {
            runs.push((fill, String::new()));
        }
        let d = &mut runs.last_mut().expect("a run").1;
        let _ = write!(
            d,
            "M{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}Z",
            corners[0].pos.x,
            corners[0].pos.y,
            corners[1].pos.x,
            corners[1].pos.y,
            corners[2].pos.x,
            corners[2].pos.y,
        );
    }
    for (fill, d) in runs {
        let Some(c) = color(fill) else { continue };
        let edge = if fill.a() == 255 {
            format!(r#" stroke="{c}" stroke-width=".35" stroke-linejoin="round""#)
        } else {
            String::new()
        };
        let _ = write!(out, r#"<path d="{d}" fill="{c}"{edge}/>"#);
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[expect(clippy::disallowed_methods, reason = "a test reads its log")]
fn flight(path: &str) -> FlightLog {
    let bytes = fs::read(path).expect("the log");
    let importer = dronerefly_import::importer_for(path, &bytes).expect("its format");
    importer
        .import(&bytes, &dronerefly_import::ImportContext::default())
        .expect("its flight")
}

/// The elements of an SVG of [`svg`], none in another
fn elements(svg: &str) -> Vec<&str> {
    let body = &svg[svg.find('>').expect("its tag") + 1..svg.len() - "</svg>".len()];
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in body.match_indices('<') {
        // A text's closing tag stays with it
        if i > start && !body[i..].starts_with("</") {
            out.push(&body[start..i]);
            start = i;
        }
    }
    out.push(&body[start..]);
    out.retain(|e| !e.is_empty());
    out
}

/// The drawing in both themes as one SVG: what they share once, the rest of each shown in its
/// theme alone by the page's `dark-only` and `light-only`
fn both(dark: &str, light: &str) -> String {
    let head = &dark[..=dark.find('>').expect("its tag")];
    let (a, b) = (elements(dark), elements(light));
    // The longest run they share, element by element
    let mut longest = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i][j] = if a[i] == b[j] {
                longest[i + 1][j + 1] + 1
            } else {
                longest[i + 1][j].max(longest[i][j + 1])
            };
        }
    }
    let mut out = head.to_owned();
    let (mut i, mut j) = (0, 0);
    let (mut only_a, mut only_b) = (String::new(), String::new());
    let flush = |out: &mut String, only_a: &mut String, only_b: &mut String| {
        for (class, only) in [("dark-only", only_a), ("light-only", only_b)] {
            if !only.is_empty() {
                let _ = write!(out, r#"<g class="{class}">{only}</g>"#);
                only.clear();
            }
        }
    };
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            flush(&mut out, &mut only_a, &mut only_b);
            out.push_str(a[i]);
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && longest[i + 1][j] >= longest[i][j + 1]) {
            only_a.push_str(a[i]);
            i += 1;
        } else {
            only_b.push_str(b[j]);
            j += 1;
        }
    }
    flush(&mut out, &mut only_a, &mut only_b);
    out.push_str("</svg>");
    out
}

/// The attitude's drawing without the values under it, closer to the aircraft and its compass: at
/// the size of the website's, the drawing says it all
fn without_values(svg: &str) -> String {
    let kept = elements(svg)
        .into_iter()
        .filter(|e| !(e.starts_with("<text") && (e.contains(">Pitch ") || e.contains(">Gimbal "))));
    let body: String = kept.collect();
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="70 10 100 82">{body}</svg>"#)
}

#[test]
#[ignore = "reads logs out of the repository"]
#[expect(clippy::disallowed_methods, reason = "a test writes its drawings")]
fn drawings() {
    let var = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let out = var("DRAWINGS_OUT");
    let at: f64 = env::var("DRAWINGS_AT").map_or(163.0, |v| v.parse().unwrap());
    let a = flight(&var("DRAWINGS_LOG"));
    let write = |what: &str,
                 size: [f32; 2],
                 draw: &dyn Fn(&mut egui::Ui),
                 flat: &dyn Fn(Rect) -> Option<String>,
                 crop: &dyn Fn(&str) -> String| {
        let [dark, light] =
            [Theme::Dark, Theme::Light].map(|theme| crop(&svg(theme, size, draw, flat)));
        let path = Path::new(&out).join(format!("{what}.svg"));
        fs::write(path, both(&dark, &light)).unwrap();
    };
    let aircraft = attitude::attitude_at(&a, at).expect("an attitude");
    write(
        "attitude",
        [240.0, 130.0],
        &|ui| attitude::ui(ui, &a, at, None),
        &|rect| Some(flat::aircraft(rect, &aircraft)),
        &without_values,
    );
    write(
        "sticks",
        [240.0, 130.0],
        &|ui| sticks::ui(ui, &a, at, StickMode::Mode2),
        &|_| None,
        &str::to_owned,
    );
}

/// The aircraft of the attitude panel in flat shapes, as Zdog draws: its arms as thick round
/// strokes, its motors, propellers and gimbal as discs, its body as faces, the camera's picture
/// as a frame; each placed by the same coordinates, tilt, projection and light as the panel's
/// triangles, and drawn from the farthest. A quad, as the website's flight.
mod flat {
    use std::fmt::Write as _;

    use dronerefly_flight_map::models::{self, rotor_place};
    use dronerefly_map::math::{self, Mat4};
    use egui::Rect;

    use super::super::attitude::{self, Attitude, View};
    use crate::theme;

    type Point = [f32; 3];

    /// A shape and how far it is: drawn from the farthest
    struct Drawn {
        depth: f32,
        svg: String,
    }

    /// As the panel lights its models: half in the shade, the rest as they face the light
    fn lit(color: [u8; 4], normal: Point) -> String {
        let light = math::normalize([-0.45, -0.55, 0.7]);
        let k = 0.5 + 0.6 * math::dot(normal, light).max(0.0);
        let [r, g, b, a] = color.map(f32::from);
        // In linear light, as egui's Rgba
        let channel = |c: f32| {
            let linear = (c / 255.0).powf(2.2) * k;
            (linear.min(1.0).powf(1.0 / 2.2) * 255.0).round() as u8
        };
        hex([channel(r), channel(g), channel(b), a as u8])
    }

    fn hex([r, g, b, a]: [u8; 4]) -> String {
        match a {
            255 => format!("#{r:02x}{g:02x}{b:02x}"),
            a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        }
    }

    pub(super) fn aircraft(rect: Rect, attitude: &Attitude) -> String {
        let view = View::new(rect);
        let tilt = attitude::tilt(attitude.pitch, attitude.roll);
        let place = |m: &Mat4, p: Point| {
            let [x, y, z, _] = m.transform(p);
            [x, y, z]
        };
        let origin = place(&tilt, [0.0; 3]);
        let turned = |n: Point| math::normalize(math::sub(place(&tilt, n), origin));
        let screen = |p: Point| view.project(p);
        let at = |p: Point| {
            let (s, _) = screen(p);
            format!("{:.1} {:.1}", s.x, s.y)
        };
        let colors = attitude::aircraft_colors();
        let mut drawn: Vec<Drawn> = Vec::new();
        // A circle of the aircraft about `center`, flat on its frame, as a polygon
        let disc = |center: Point, radius: f32| -> (String, f32) {
            let mut d = String::from("M");
            for i in 0..20 {
                let a = i as f32 / 20.0 * std::f32::consts::TAU;
                let p = [
                    center[0] + a.cos() * radius,
                    center[1] + a.sin() * radius,
                    center[2],
                ];
                let _ = write!(d, "{}{}", if i > 0 { "L" } else { "" }, at(place(&tilt, p)));
            }
            d.push('Z');
            (d, screen(place(&tilt, center)).1)
        };
        let up = turned([0.0, 0.0, 1.0]);
        let scale = view.scale;
        for bearing in [45.0f32, -45.0, -135.0, 135.0] {
            let color = if bearing.abs() < 90.0 {
                colors.front
            } else {
                colors.rear
            };
            let Some((rotor, propeller)) =
                rotor_place(attitude.airframe, f64::from(bearing), false)
            else {
                continue;
            };
            let [x, y, _] = rotor;
            let (sin, cos) = bearing.to_radians().sin_cos();
            let root = [sin * 0.26, cos * 0.26, 0.0];
            let (a, b) = (place(&tilt, root), place(&tilt, [x, y, 0.0]));
            drawn.push(Drawn {
                depth: (screen(a).1 + screen(b).1) / 2.0,
                svg: format!(
                    r#"<path d="M{}L{}" stroke="{}" stroke-width="{:.1}" stroke-linecap="round"/>"#,
                    at(a),
                    at(b),
                    lit(color, up),
                    0.08 * scale
                ),
            });
            // The motor, a short drum: its top, edged as thick as it is high
            let (d, depth) = disc([x, y, 0.035], 0.07);
            let c = lit(color, up);
            drawn.push(Drawn {
                depth: depth - 0.01,
                svg: format!(
                    r#"<path d="{d}" fill="{c}" stroke="{c}" stroke-width="{:.1}" stroke-linejoin="round"/>"#,
                    0.05 * scale
                ),
            });
            // The propeller, translucent in its ring
            let (d, depth) = disc(rotor, propeller);
            let [r, g, b, _] = color;
            drawn.push(Drawn {
                depth: depth - 0.02,
                svg: format!(
                    r#"<path d="{d}" fill="{}" stroke="{}" stroke-width="{:.1}" stroke-linejoin="round"/>"#,
                    hex([r, g, b, 40]),
                    lit(color, up),
                    0.044 * scale
                ),
            });
        }
        // The body: its top, and the sides that face the eye
        const BODY: [[f32; 2]; 4] = [[0.2, 0.32], [-0.2, 0.32], [-0.22, -0.3], [0.22, -0.3]];
        let (top, bottom) = (0.1, -0.06);
        let corner = |i: usize, z: f32| place(&tilt, [BODY[i][0], BODY[i][1], z]);
        let eye = view.eye();
        let faces = |corners: [Point; 4], normal: Point, color: [u8; 4], drawn: &mut Vec<Drawn>| {
            let center = math::scale(corners.iter().fold([0.0; 3], |s, &p| math::add(s, p)), 0.25);
            if math::dot(normal, math::sub(center, eye)) > 0.0 {
                return;
            }
            let c = lit(color, normal);
            drawn.push(Drawn {
                depth: screen(center).1,
                svg: format!(
                    r#"<path d="M{}L{}L{}L{}Z" fill="{c}" stroke="{c}" stroke-width=".5" stroke-linejoin="round"/>"#,
                    at(corners[0]),
                    at(corners[1]),
                    at(corners[2]),
                    at(corners[3])
                ),
            });
        };
        for (z, n) in [(top, 1.0), (bottom, -1.0)] {
            faces(
                [0, 1, 2, 3].map(|i| corner(i, z)),
                turned([0.0, 0.0, n]),
                colors.body,
                &mut drawn,
            );
        }
        for (i, [x, y]) in BODY.into_iter().enumerate() {
            let j = (i + 1) % 4;
            let along = math::sub([BODY[j][0], BODY[j][1], 0.0], [x, y, 0.0]);
            let normal = turned(math::normalize([along[1], -along[0], 0.0]));
            faces(
                [
                    corner(i, bottom),
                    corner(j, bottom),
                    corner(j, top),
                    corner(i, top),
                ],
                normal,
                colors.edge,
                &mut drawn,
            );
        }
        // The gimbal, a ball under the nose
        let ball = place(&tilt, [0.0, 0.3, -0.03]);
        let (center, depth) = screen(ball);
        drawn.push(Drawn {
            depth,
            svg: format!(
                r#"<circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{}"/>"#,
                center.x,
                center.y,
                0.075 * scale * 6.0 / (6.0 + depth),
                lit(colors.edge, turned([0.0, -0.4, 0.9]))
            ),
        });
        // The camera's picture, from its lens, turned by the gimbal alone, as the panel's
        if let Some((pitch, heading)) = attitude.gimbal {
            let lens = place(&tilt, models::LENS);
            let camera = Mat4::translation(lens)
                .mul(&Mat4::rotation_z(
                    -((heading - attitude.yaw).to_radians() as f32),
                ))
                .mul(&Mat4::rotation_x(
                    (pitch.to_radians() as f32).clamp(-1.6, 1.6),
                ));
            let depth = attitude::DEPTH;
            let (w, h) = (depth * 0.5, depth * 0.5 * 9.0 / 16.0);
            let picture =
                [[-w, h], [w, h], [w, -h], [-w, -h]].map(|[r, u]| place(&camera, [r, depth, u]));
            let color = if attitude.recording {
                theme::error()
            } else {
                theme::ink()
            };
            let [r, g, b, _] = color.to_srgba_unmultiplied();
            let ink = hex([r, g, b, 255]);
            let mut d = format!(
                "M{}L{}L{}L{}Z",
                at(picture[0]),
                at(picture[1]),
                at(picture[2]),
                at(picture[3])
            );
            for p in picture {
                let _ = write!(d, "M{}L{}", at(lens), at(p));
            }
            let mark = [[-w * 0.3, h], [w * 0.3, h], [0.0, h * 1.5]]
                .map(|[r, u]| at(place(&camera, [r, depth, u])));
            let far = picture.iter().map(|&p| screen(p).1).fold(0.0, f32::max);
            drawn.push(Drawn {
                depth: (screen(lens).1 + far) / 2.0,
                svg: format!(
                    r#"<path d="M{}L{}L{}L{}Z" fill="{}"/><path d="M{}L{}L{}Z" fill="{}"/><path d="{d}" fill="none" stroke="{ink}" stroke-width="{:.1}" stroke-linejoin="round"/>"#,
                    at(picture[0]),
                    at(picture[1]),
                    at(picture[2]),
                    at(picture[3]),
                    hex([r, g, b, 46]),
                    mark[0],
                    mark[1],
                    mark[2],
                    hex([r, g, b, 128]),
                    2.0 * depth * 0.012 * scale
                ),
            });
        }
        drawn.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        drawn.into_iter().map(|d| d.svg).collect()
    }
}
