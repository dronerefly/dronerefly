//! The fonts the names of the map are written in: [`Typeface`] lays the names out, cuts
//! their letters in triangles and draws their glyphs, which the map knows nothing of. A host
//! gives one to the [`dronerefly_map::labels::Labels`] of its views.

mod font;
mod glyphs;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dronerefly_map::labels::{points, Lettering, Letters, NameVertex, Names, Page, Written};
use dronerefly_map::vector::drawing::LabelKind;
use dronerefly_map::vector::style::Palette;
use harfrust::BufferFlags;

use font::{Glyph, Loaded};
use glyphs::{is_dark, Glyphs, Key};

/// Where the copies of a letter in the color of the land stand around it, in points: they make
/// its edge, so that it reads on roads and water alike
const AROUND: [[f32; 2]; 4] = [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];

/// How many lines are kept laid out: the names are written again at each frame
const LINES_KEPT: usize = 4096;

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

/// Gives a face for a letter that no other has, as one of the system; asked once for each letter
pub type Fallback = Arc<dyn Fn(char) -> Option<Face> + Send + Sync>;

/// The fonts the names are written in and the image of the glyphs drawn so far. Made once and
/// shared by the views: a clone is the same one.
#[derive(Clone)]
pub struct Typeface(Arc<Mutex<Type>>);

struct Type {
    faces: Vec<Loaded>,
    fallback: Option<Fallback>,
    /// The letters the fallback had nothing for
    missing: HashSet<char>,
    /// Those laid out, by the bits of their size in pixels
    lines: HashMap<u32, HashMap<String, Arc<Line>>>,
    glyphs: Glyphs,
}

/// A text on one line, in pixels
#[derive(Debug, Default)]
struct Line {
    /// Each with its face and where it starts
    glyphs: Vec<(usize, f32, Glyph)>,
    /// Each letter, where it starts and its width
    letters: Vec<(char, f32, f32)>,
    width: f32,
    height: f32,
    /// From its top to the foot of its letters
    foot: f32,
}

impl std::fmt::Debug for Typeface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typeface")
    }
}

impl Typeface {
    /// Of faces in their order: a letter is drawn from the first that has it
    pub fn new(faces: Vec<Face>) -> Self {
        Self::made(faces, None)
    }

    /// The same, the fallback asked for a face for the letters none of them has
    pub fn with_fallback(faces: Vec<Face>, fallback: Fallback) -> Self {
        Self::made(faces, Some(fallback))
    }

    fn made(faces: Vec<Face>, fallback: Option<Fallback>) -> Self {
        Self(Arc::new(Mutex::new(Type {
            faces: faces.into_iter().filter_map(Loaded::new).collect(),
            fallback,
            missing: HashSet::new(),
            lines: HashMap::new(),
            glyphs: Glyphs::new(),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Type> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Type {
    /// The face a letter is drawn from; the first for a letter none has
    fn face_of(&mut self, letter: char) -> usize {
        if let Some(face) = self.faces.iter().position(|face| face.has(letter)) {
            return face;
        }
        if letter.is_control() || self.missing.contains(&letter) {
            return 0;
        }
        let found = self.fallback.as_ref().and_then(|asked| asked(letter));
        match found.and_then(Loaded::new).filter(|face| face.has(letter)) {
            Some(face) => {
                self.faces.push(face);
                self.faces.len() - 1
            }
            None => {
                self.missing.insert(letter);
                0
            }
        }
    }

    /// A text laid out for letters of a size in pixels, once
    fn line(&mut self, text: &str, size: f32) -> Arc<Line> {
        let bits = size.to_bits();
        if let Some(line) = self.lines.get(&bits).and_then(|of| of.get(text)) {
            return line.clone();
        }
        let line = Arc::new(self.lay(text, size));
        if self.lines.values().map(HashMap::len).sum::<usize>() >= LINES_KEPT {
            self.lines.clear();
        }
        let of = self.lines.entry(bits).or_default();
        of.insert(text.to_owned(), line.clone());
        line
    }

    fn lay(&mut self, text: &str, size: f32) -> Line {
        // Parts of one face each: a space or a mark stays with what is before it, when its face
        // has it
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for (at, letter) in text.char_indices() {
            let stays = parts.last().is_some_and(|(face, _)| {
                let goes_along = letter.is_whitespace() || !letter.is_alphanumeric();
                goes_along && self.faces[*face].has(letter)
            });
            if stays || self.faces.is_empty() {
                continue;
            }
            let face = self.face_of(letter);
            if parts.last().is_none_or(|(last, _)| *last != face) {
                parts.push((face, at));
            }
        }
        let Some(first) = self.faces.first() else {
            return Line::default();
        };
        let [foot, height] = first.line(size);
        let mut line = Line {
            foot: foot.round(),
            height,
            ..Line::default()
        };
        for (nth, &(face, start)) in parts.iter().enumerate() {
            let end = parts.get(nth + 1).map(|(_, next)| *next);
            let part = &text[start..end.unwrap_or(text.len())];
            let mut flags = BufferFlags::empty();
            flags.set(BufferFlags::BEGINNING_OF_TEXT, nth == 0);
            flags.set(BufferFlags::END_OF_TEXT, end.is_none());
            let mut last = None;
            for glyph in self.faces[face].shape(part, size, flags) {
                let (at, wide) = (line.width, glyph.advance);
                match line.letters.last_mut() {
                    // Of the letter before, as an accent
                    Some(letter) if last == Some(glyph.letter) => letter.2 += wide,
                    _ => {
                        let letter = part.get(glyph.letter..).and_then(|of| of.chars().next());
                        line.letters.push((letter.unwrap_or(' '), at, wide));
                    }
                }
                last = Some(glyph.letter);
                line.glyphs.push((face, at, glyph));
                line.width += wide;
            }
        }
        line
    }
}

impl Lettering for Typeface {
    fn begin(&self, _view: u64, _palette: Palette) {
        self.lock().glyphs.begin();
    }

    /// Nothing is kept for a view alone
    fn forget(&self, _view: u64) {}

    fn measure(&self, _view: u64, scale: f32, text: &str, kind: LabelKind) -> Letters {
        let line = self.lock().line(text, points(kind) * scale);
        let letters = line.letters.iter();
        Letters {
            size: [line.width / scale, line.height / scale],
            letters: letters
                .map(|&(letter, at, wide)| (letter, (at + wide / 2.0) / scale, wide / scale))
                .collect(),
        }
    }

    fn write(&self, _view: u64, page: &Page, names: &[Written]) -> Names {
        let mut this = self.lock();
        // The view on the host's surface, in pixels, as the host's viewport rounds it
        let pixel = |at: f32| (at * page.scale).round();
        let (left, top) = (pixel(page.origin[0]), pixel(page.origin[1]));
        let width = (pixel(page.origin[0] + page.size[0]) - left).max(1.0);
        let height = (pixel(page.origin[1] + page.size[1]) - top).max(1.0);
        let mut vertices = Vec::new();
        for name in names {
            let size = points(name.kind) * page.scale;
            let (ink, around) = page.palette.label(name.kind == LabelKind::Water);
            let (ink, around) = (faded(ink, name.opacity), faded(around, name.opacity));
            for (text, at, angle) in &name.letters {
                if text.trim().is_empty() {
                    continue;
                }
                let line = this.line(text, size);
                let quads = this.quads(&line, size, is_dark(page.palette));
                // Where it is on the host's surface, so that it stands on its pixels
                let middle = [
                    (page.origin[0] + at[0]) * page.scale,
                    (page.origin[1] + at[1]) * page.scale,
                ];
                let (sin, cos) = angle.sin_cos();
                let turned = |[x, y]: [f32; 2]| [x * cos - y * sin, x * sin + y * cos];
                let corner = turned([-line.width / 2.0, -line.height / 2.0]);
                let mut copy = |offset: [f32; 2], color: [u8; 4]| {
                    let from: [f32; 2] = std::array::from_fn(|axis| {
                        (middle[axis] + offset[axis] * page.scale + corner[axis]).round()
                    });
                    for (place, of_image) in quads.iter().flatten() {
                        let [x, y] = turned(*place);
                        vertices.push(NameVertex {
                            at: [
                                (from[0] + x - left) / width * 2.0 - 1.0,
                                1.0 - (from[1] + y - top) / height * 2.0,
                            ],
                            uv: *of_image,
                            color,
                        });
                    }
                };
                for offset in AROUND {
                    copy(offset, around);
                }
                copy([0.0; 2], ink);
            }
        }
        // Once every glyph is in the image, whose size is known
        let atlas = this.glyphs.atlas().clone();
        let [wide, tall] = atlas.size.map(|side| side.max(1) as f32);
        for vertex in &mut vertices {
            vertex.uv = [vertex.uv[0] / wide, vertex.uv[1] / tall];
        }
        let corners = 0..(vertices.len() / 4) as u32;
        Names {
            vertices,
            indices: corners
                .flat_map(|quad| [0, 1, 2, 2, 1, 3].map(|corner| quad * 4 + corner))
                .collect(),
            atlas,
        }
    }
}

/// The corners of a glyph, each from the top left of its line and in the image, in pixels
type Quad = [([f32; 2], [f32; 2]); 4];

impl Type {
    fn quads(&mut self, line: &Line, size: f32, is_dark: bool) -> Vec<Quad> {
        let mut quads = Vec::with_capacity(line.glyphs.len());
        for (face, at, glyph) in &line.glyphs {
            // To a quarter of a pixel
            let quarters = ((at + glyph.offset[0]) * 4.0).round();
            let key = Key {
                face: *face,
                glyph: glyph.id,
                size: size.to_bits(),
                shift: quarters.rem_euclid(4.0) as u8,
                is_dark,
            };
            let Some(drawn) = self.glyphs.get(key, &mut self.faces) else {
                continue;
            };
            let x = (quarters / 4.0).floor() + drawn.offset[0] as f32;
            let y = line.foot + glyph.offset[1] + drawn.offset[1] as f32;
            let [w, h] = drawn.size.map(|side| side as f32);
            let [u, v] = drawn.at.map(|at| at as f32);
            let corners = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]];
            quads.push(corners.map(|[right, down]| ([x + right, y + down], [u + right, v + down])));
        }
        quads
    }
}

/// A color with its alpha in it
fn faded([r, g, b, _]: [u8; 4], opacity: f32) -> [u8; 4] {
    [r, g, b, 255].map(|part| (f32::from(part) * opacity.clamp(0.0, 1.0)).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face() -> Face {
        let inter = include_bytes!("../../dronerefly-flight-views/assets/fonts/Inter-Variable.ttf");
        Face::new(inter).axis(*b"wght", 400.0)
    }

    fn typeface() -> Typeface {
        Typeface::new(vec![face()])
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
        assert_ne!(self::typeface().lock().glyphs.atlas().key.0, atlas.key.0);
    }

    #[test]
    fn a_name_is_laid_out_letter_by_letter_from_its_left_end() {
        let typeface = typeface();
        typeface.begin(1, PAGE.palette);
        let laid = typeface.measure(1, PAGE.scale, "Rue", LabelKind::Road);
        assert_eq!(laid.letters.len(), 3);
        assert_eq!(laid.letters[0].0, 'R');
        // Each where the one before ends
        let mut end = 0.0;
        for &(_, middle, width) in &laid.letters {
            assert!((middle - width / 2.0 - end).abs() < 1e-3, "{laid:?}");
            end = middle + width / 2.0;
        }
        assert!((end - laid.size[0]).abs() < 1e-3, "{laid:?}");
    }

    #[test]
    fn a_letter_no_face_has_is_asked_once_of_the_fallback() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let fallback = {
            let asked = asked.clone();
            move |letter| {
                asked.lock().unwrap().push(letter);
                None
            }
        };
        let typeface = Typeface::with_fallback(vec![face()], Arc::new(fallback));
        for text in ["Lac 湖", "湖"] {
            let laid = typeface.measure(1, 1.0, text, LabelKind::Water);
            // Shown as missing, in its place
            assert!(laid.letters.last().is_some_and(|last| last.2 > 0.0));
        }
        assert_eq!(*asked.lock().unwrap(), ['湖']);
    }

    #[test]
    fn an_accent_written_apart_is_of_its_letter() {
        let laid = typeface().measure(1, 2.0, "Cafe\u{301}s", LabelKind::City);
        let letters: String = laid.letters.iter().map(|(letter, ..)| letter).collect();
        assert_eq!(letters, "Cafes");
    }
}
