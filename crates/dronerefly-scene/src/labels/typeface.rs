//! The fonts the names of the map are written in, and the names of a frame as the renderer
//! draws them: the triangles of their letters and the image of their glyphs. The text is laid
//! out, cut in triangles and its glyphs drawn by `epaint`, which nothing else here knows of.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use epaint::text::{
    FontData, FontDefinitions, FontTweak, Fonts, TextOptions, VariationCoords, ViewportKey,
};
use epaint::{
    pos2, vec2, Color32, FontColorTransferFunction, FontFamily, FontId, Mesh, TessellationOptions,
    Tessellator, TextShape,
};

use super::{points, Letters, Written};
use crate::vector::drawing::LabelKind;
use crate::vector::style::Palette;

/// Where the copies of a letter in the color of the land stand around it, in points: they make
/// its edge, so that it reads on roads and water alike
const AROUND: [(f32, f32); 4] = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];

/// Empty pixels kept around the image of the glyphs: a letter that is turned takes a little of
/// the pixels next to its glyph, which at the edge of the image would be the glyph's own again,
/// and show as a dot at its corner
const EDGE: usize = 1;

/// A font the names are written in
#[derive(Clone)]
pub struct Face {
    /// The content of its file, TrueType or OpenType
    pub bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Which face of the file
    pub index: u32,
    /// Where it stands on the axes of a variable font, each by its tag: `(*b"wght", 400.0)`
    pub axes: Vec<([u8; 4], f32)>,
    /// How much larger it is drawn than its size: to match the faces before it
    pub scale: f32,
}

impl Face {
    /// The first face of a file
    pub fn new(bytes: &'static [u8]) -> Self {
        Self {
            bytes: Arc::new(bytes),
            index: 0,
            axes: Vec::new(),
            scale: 1.0,
        }
    }

    /// At a place on an axis of a variable font
    #[must_use]
    pub fn axis(mut self, tag: [u8; 4], value: f32) -> Self {
        self.axes.push((tag, value));
        self
    }
}

/// The fonts the names are written in and the image of the glyphs drawn so far. Made once and
/// shared by the views: a clone is the same one.
#[derive(Clone)]
pub struct Typeface(Arc<Mutex<Type>>);

struct Type {
    fonts: Fonts,
    /// The image of the glyphs, as it was last given to a view
    atlas: Arc<Atlas>,
}

impl std::fmt::Debug for Typeface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typeface")
    }
}

impl Typeface {
    /// Of faces in their order: a letter is drawn from the first that has it
    pub fn new(faces: Vec<Face>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut definitions = FontDefinitions::empty();
        let mut family = Vec::new();
        for (index, face) in faces.into_iter().enumerate() {
            let name = format!("face {index}");
            let tweak = FontTweak {
                scale: face.scale,
                coords: VariationCoords::new(face.axes.iter().map(|(tag, value)| (tag, *value))),
                ..FontTweak::default()
            };
            let data = FontData::from_blob(face.bytes, face.index).tweak(tweak);
            definitions.font_data.insert(name.clone(), Arc::new(data));
            family.push(name);
        }
        definitions
            .families
            .insert(FontFamily::Proportional, family);
        Self(Arc::new(Mutex::new(Type {
            fonts: Fonts::new(TextOptions::default(), definitions),
            atlas: Arc::new(Atlas {
                key: (NEXT.fetch_add(1, Ordering::Relaxed), 0),
                size: [0, 0],
                pixels: Vec::new(),
            }),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Type> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Before a view places its names in a frame: on a dark map or a light one, whose letters
    /// take their edges differently
    pub(super) fn begin(&self, view: u64, palette: Palette) {
        let options = TextOptions {
            color_transfer_function: match palette {
                Palette::Dark => FontColorTransferFunction::DARK_MODE_DEFAULT,
                Palette::Light => FontColorTransferFunction::LIGHT_MODE_DEFAULT,
            },
            ..TextOptions::default()
        };
        self.lock()
            .fonts
            .begin_pass(options, ViewportKey::new(view));
    }

    /// Once a view is gone: drops what was kept of its names laid out
    pub(super) fn forget(&self, view: u64) {
        self.lock()
            .fonts
            .retain_galley_caches(|kept| kept != ViewportKey::new(view));
    }

    /// A name laid out on one line, letter by letter
    pub(super) fn measure(&self, view: u64, scale: f32, text: &str, kind: LabelKind) -> Letters {
        let mut this = self.lock();
        let galley = this
            .fonts
            .with_pixels_per_point_for_viewport(scale, ViewportKey::new(view))
            .layout_no_wrap(text.to_owned(), font(kind), Color32::WHITE);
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
            size: [galley.size().x, galley.size().y],
            letters,
        }
    }

    /// The names of a frame as the renderer draws them: letter by letter, each turned around
    /// its middle, with the color of the land around it
    pub(super) fn write(&self, view: u64, sight: &Page, names: &[Written]) -> Names {
        let mut this = self.lock();
        let Type { fonts, atlas } = &mut *this;
        let mut shapes: Vec<TextShape> = Vec::new();
        {
            let mut fonts =
                fonts.with_pixels_per_point_for_viewport(sight.scale, ViewportKey::new(view));
            for name in names {
                let (ink, around) = sight.palette.label(name.kind == LabelKind::Water);
                let color =
                    |[r, g, b, _]: [u8; 4]| Color32::from_rgb(r, g, b).gamma_multiply(name.opacity);
                let (ink, around) = (color(ink), color(around));
                let font = font(name.kind);
                for (text, at, angle) in &name.letters {
                    if text.trim().is_empty() {
                        continue;
                    }
                    // Where it is on the host's surface, so that it stands on its pixels
                    let at = pos2(sight.origin[0] + at[0], sight.origin[1] + at[1]);
                    // In any color: each copy has its own
                    let galley = fonts.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
                    let mut copy = |offset: (f32, f32), color: Color32| {
                        let corner = at - galley.size() / 2.0 + vec2(offset.0, offset.1);
                        shapes.push(
                            TextShape::new(corner, galley.clone(), color)
                                .with_override_text_color(color)
                                .with_angle_and_anchor(
                                    *angle,
                                    epaint::emath::Align2::CENTER_CENTER,
                                ),
                        );
                    };
                    for offset in AROUND {
                        copy(offset, around);
                    }
                    copy((0.0, 0.0), ink);
                }
            }
        }
        // Once every glyph is in the image, whose size the triangles are cut for
        let mut tessellator = Tessellator::new(
            sight.scale,
            TessellationOptions::default(),
            fonts.font_image_resolution(),
            Vec::new(),
        );
        let mut mesh = Mesh::default();
        for shape in &shapes {
            tessellator.tessellate_text(shape, &mut mesh);
        }
        if fonts.font_image_delta().is_some() || atlas.key.1 == 0 {
            let image = fonts.image();
            let (width, height) = (image.width(), image.height());
            let across = width + 2 * EDGE;
            let mut pixels = vec![0; across * (height + 2 * EDGE) * 4];
            for (row, line) in image.pixels().chunks_exact(width).enumerate() {
                let start = ((row + EDGE) * across + EDGE) * 4;
                for (to, from) in pixels[start..].as_chunks_mut::<4>().0.iter_mut().zip(line) {
                    *to = from.to_array();
                }
            }
            *atlas = Arc::new(Atlas {
                key: (atlas.key.0, atlas.key.1 + 1),
                size: [across as u32, (height + 2 * EDGE) as u32],
                pixels,
            });
        }
        // The triangles say where they are in the image without its edge
        let [inner_width, inner_height] = fonts.font_image_resolution().map(|side| side as f32);
        let edge = EDGE as f32;
        let within = |uv: epaint::Pos2| {
            [
                (uv.x * inner_width + edge) / (inner_width + 2.0 * edge),
                (uv.y * inner_height + edge) / (inner_height + 2.0 * edge),
            ]
        };
        // The view on the host's surface, in pixels, as the host's viewport rounds it
        let pixel = |at: f32| (at * sight.scale).round();
        let (left, top) = (pixel(sight.origin[0]), pixel(sight.origin[1]));
        let width = (pixel(sight.origin[0] + sight.size[0]) - left).max(1.0);
        let height = (pixel(sight.origin[1] + sight.size[1]) - top).max(1.0);
        let vertices = mesh
            .vertices
            .iter()
            .map(|vertex| NameVertex {
                at: [
                    (vertex.pos.x * sight.scale - left) / width * 2.0 - 1.0,
                    1.0 - (vertex.pos.y * sight.scale - top) / height * 2.0,
                ],
                uv: within(vertex.uv),
                color: vertex.color.to_array(),
            })
            .collect();
        Names {
            vertices,
            indices: mesh.indices,
            atlas: atlas.clone(),
        }
    }
}

/// What the letters are drawn on: a view on its host's surface
pub(super) struct Page {
    /// Where the view's top-left corner is on the surface, and its size, in points
    pub(super) origin: [f32; 2],
    pub(super) size: [f32; 2],
    /// Pixels per point
    pub(super) scale: f32,
    pub(super) palette: Palette,
}

fn font(kind: LabelKind) -> FontId {
    FontId::proportional(points(kind))
}

/// The names of a frame as the renderer draws them, over the image of their view
pub struct Names {
    pub(crate) vertices: Vec<NameVertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) atlas: Arc<Atlas>,
}

/// A corner of a letter: where it is on the view, from -1 to 1 across it and up it, where it
/// is in the image of the glyphs, and its color in sRGB, its alpha in it
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct NameVertex {
    pub(crate) at: [f32; 2],
    pub(crate) uv: [f32; 2],
    pub(crate) color: [u8; 4],
}

/// The image of the glyphs drawn so far, with empty pixels around it
pub(crate) struct Atlas {
    /// Its typeface, and how many times its image changed: another image has another key
    pub(crate) key: (u64, u64),
    pub(crate) size: [u32; 2],
    /// Four bytes a pixel, in sRGB, its alpha in it
    pub(crate) pixels: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typeface() -> Typeface {
        let fonts = FontDefinitions::default();
        let name = &fonts.families[&FontFamily::Proportional][0];
        let data = &fonts.font_data[name];
        Typeface::new(vec![Face {
            bytes: data.font.clone(),
            index: data.index,
            axes: Vec::new(),
            scale: 1.0,
        }])
    }

    const PAGE: Page = Page {
        origin: [30.0, 20.0],
        size: [400.0, 300.0],
        scale: 2.0,
        palette: Palette::Dark,
    };

    fn name(text: &str, opacity: f32) -> Written {
        let letters = text.chars().enumerate();
        Written {
            kind: LabelKind::Road,
            letters: letters
                .map(|(nth, letter)| (letter.to_string(), [200.0 + 8.0 * nth as f32, 150.0], -0.4))
                .collect(),
            opacity,
        }
    }

    #[test]
    fn a_letter_is_written_over_four_copies_in_the_color_of_the_land() {
        let typeface = typeface();
        typeface.begin(1, PAGE.palette);
        let names = typeface.write(1, &PAGE, &[name("a b", 1.0)]);
        // Two letters, the space between them not drawn: five copies each, of four corners
        assert_eq!(names.vertices.len(), 2 * 5 * 4);
        assert_eq!(names.indices.len(), 2 * 5 * 6);
        let (ink, around) = PAGE.palette.label(false);
        for (nth, corner) in names.vertices.iter().enumerate() {
            let color = if nth % 20 < 16 { around } else { ink };
            assert_eq!(corner.color, color, "corner {nth}");
            // Near the middle of the view, and inside the image
            assert!(corner.at.iter().all(|at| at.abs() < 0.2), "{corner:?}");
            assert!(
                corner.uv.iter().all(|uv| *uv > 0.0 && *uv < 1.0),
                "{corner:?}"
            );
        }
    }

    #[test]
    fn a_name_that_fades_has_its_alpha_in_its_colors() {
        let typeface = typeface();
        typeface.begin(1, PAGE.palette);
        let names = typeface.write(1, &PAGE, &[name("a", 0.5)]);
        let (ink, _) = PAGE.palette.label(false);
        let color = names.vertices.last().expect("a letter").color;
        assert!(color[3] > 100 && color[3] < 155, "{color:?}");
        assert!(color[0] < ink[0] && color[0] > ink[0] / 3, "{color:?}");
    }

    #[test]
    fn the_image_of_the_glyphs_has_an_empty_edge_and_another_key_once_it_changed() {
        let typeface = typeface();
        typeface.begin(1, PAGE.palette);
        let first = typeface.write(1, &PAGE, &[name("ab", 1.0)]);
        let atlas = &first.atlas;
        let [width, height] = atlas.size.map(|side| side as usize);
        assert_eq!(atlas.pixels.len(), width * height * 4);
        let pixel = |x: usize, y: usize| &atlas.pixels[(y * width + x) * 4..][..4];
        assert!((0..width).all(|x| pixel(x, 0) == [0; 4] && pixel(x, height - 1) == [0; 4]));
        assert!((0..height).all(|y| pixel(0, y) == [0; 4] && pixel(width - 1, y) == [0; 4]));
        // The glyphs are in it, the first of them against its edge
        assert!((0..width).any(|x| pixel(x, 1) != [0; 4]));

        typeface.begin(1, PAGE.palette);
        let same = typeface.write(1, &PAGE, &[name("ba", 1.0)]);
        assert_eq!(same.atlas.key, atlas.key);
        typeface.begin(1, PAGE.palette);
        let more = typeface.write(1, &PAGE, &[name("abc", 1.0)]);
        assert_ne!(more.atlas.key, atlas.key);
        // Another typeface has other keys
        assert_ne!(self::typeface().lock().atlas.key.0, atlas.key.0);
    }

    #[test]
    fn a_name_is_laid_out_letter_by_letter_from_its_left_end() {
        let typeface = typeface();
        typeface.begin(1, PAGE.palette);
        let laid = typeface.measure(1, PAGE.scale, "Rue", LabelKind::Road);
        assert_eq!(laid.letters.len(), 3);
        assert_eq!(laid.letters[0].0, 'R');
        // Each where the one before ends, to the pixel it starts on
        let mut end = 0.0;
        for &(_, middle, width) in &laid.letters {
            assert!((middle - width / 2.0 - end).abs() < 0.51, "{laid:?}");
            end = middle + width / 2.0;
        }
        assert!((end - laid.size[0]).abs() < 0.6, "{laid:?}");
    }
}
