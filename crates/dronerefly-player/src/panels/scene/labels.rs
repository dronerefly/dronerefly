//! The names of the map over the scene, drawn by egui where `dronerefly_scene::labels` places
//! them: this module lays out each name in its font and writes it, with the land's color
//! around its letters.

use dronerefly_scene::globe::Globe;
use dronerefly_scene::labels::{self, Labels, Letters, Sight};
use dronerefly_scene::vector::drawing::{Label, LabelKind};
use dronerefly_scene::vector::style::Palette;
use dronerefly_scene::{geo::TileId, OrbitCamera};
use egui::{Align2, Color32, FontId, Pos2, Rect};

/// Draws the names of the map over the scene in `rect`: see [`Labels::place`]. Gives whether
/// to draw again: some are still fading, or wait to be placed.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    labels: &mut Labels,
    painter: &egui::Painter,
    rect: Rect,
    camera: &OrbitCamera,
    globe: &Globe,
    height_at: &dyn Fn([f64; 2]) -> Option<f32>,
    fog: [f32; 2],
    palette: Palette,
    names: &[(TileId, Label)],
    now: f64,
) -> bool {
    let measure = |text: &str, kind: LabelKind| measure(painter, text, kind);
    let sight = Sight {
        size: [rect.width(), rect.height()],
        scale: painter.ctx().pixels_per_point(),
        camera,
        globe,
        height_at,
        fog,
        measure: &measure,
    };
    let placed = labels.place(&sight, names, now);
    for name in &placed.names {
        write(painter, rect.min, palette, name);
    }
    placed.again
}

fn font(kind: LabelKind) -> FontId {
    FontId::proportional(labels::points(kind))
}

/// A name laid out on one line, letter by letter
fn measure(painter: &egui::Painter, text: &str, kind: LabelKind) -> Letters {
    let galley = painter.layout_no_wrap(text.to_owned(), font(kind), Color32::WHITE);
    let letters = galley.rows.first().map_or_else(Vec::new, |row| {
        row.glyphs
            .iter()
            .map(|glyph| {
                (
                    glyph.chr,
                    glyph.pos.x + glyph.advance_width / 2.0,
                    glyph.advance_width,
                )
            })
            .collect()
    });
    Letters {
        size: galley.size().into(),
        letters,
    }
}

/// Writes a name, letter by letter, each turned around its middle, with the color of the land
/// around its letters: read on roads and water alike
fn write(painter: &egui::Painter, origin: Pos2, palette: Palette, name: &labels::Written) {
    let (ink, around) = palette.label(name.kind == LabelKind::Water);
    let color = |[r, g, b, _]: [u8; 4]| Color32::from_rgb(r, g, b).gamma_multiply(name.opacity);
    let (ink, around) = (color(ink), color(around));
    let font = font(name.kind);
    for (text, at, angle) in &name.letters {
        if text.trim().is_empty() {
            continue;
        }
        let at = origin + egui::Vec2::from(*at);
        // In any color: each copy has its own, and a name that fades is laid out once
        let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
        let copy = |offset: (f32, f32), color: Color32| {
            let corner = at - galley.size() / 2.0 + egui::vec2(offset.0, offset.1);
            painter.add(
                egui::epaint::TextShape::new(corner, galley.clone(), color)
                    .with_override_text_color(color)
                    .with_angle_and_anchor(*angle, Align2::CENTER_CENTER),
            );
        };
        for offset in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            copy(offset, around);
        }
        copy((0.0, 0.0), ink);
    }
}
