//! A font as it is read: its letters one after another on a line, and their shapes as pixels.

use std::collections::HashMap;

use harfrust::{Buffer, BufferFlags, ShapeOptions, ShaperFont, Tag};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, HintingInstance, OutlinePen, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Mask, Origin, Vector};

use crate::Face;

/// Fitted to the pixels up and down only: across, the letters stay where the line has them
const FIT: Target = Target::Smooth {
    mode: SmoothMode::Normal,
    symmetric_rendering: true,
    preserve_linear_metrics: true,
};

/// A face, and what was read of it
pub(crate) struct Loaded {
    face: Face,
    shaper: harfrust::Font,
    /// Where it stands on its axes
    location: Location,
    per_em: f32,
    /// Over its foot and under it, in its own units
    ascent: f32,
    descent: f32,
    gap: f32,
    /// What fits its glyphs to the pixels, by size
    fits: HashMap<u32, Option<HintingInstance>>,
}

/// A glyph on a line, in pixels: from where the line starts
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Glyph {
    pub id: u32,
    /// Where the letter it draws starts in the text, in bytes
    pub letter: usize,
    pub offset: [f32; 2],
    pub advance: f32,
}

/// The pixels of a glyph: how much of each is covered
pub(crate) struct Bitmap {
    pub size: [u32; 2],
    /// Of its top left corner from its place on the line
    pub offset: [i32; 2],
    pub coverage: Vec<u8>,
}

impl Loaded {
    /// None for a file that is no font
    pub fn new(face: Face) -> Option<Loaded> {
        let blob = harfrust::font::Blob::from(face.bytes.clone());
        let base = harfrust::Font::new(blob, face.index)?;
        let axes = || {
            let axes = face.axes.iter();
            axes.map(|(tag, value)| (Tag::new(tag), *value))
        };
        let shaper = match face.axes.is_empty() {
            true => base,
            false => base.instance_builder().variations(axes()).build(),
        };
        let bytes: &[u8] = (*face.bytes).as_ref();
        let font = FontRef::from_index(bytes, face.index).ok()?;
        let location = font.axes().location(axes());
        let metrics = font.metrics(Size::unscaled(), &location);
        Some(Loaded {
            shaper,
            per_em: f32::from(metrics.units_per_em).max(1.0),
            ascent: metrics.ascent,
            descent: metrics.descent,
            gap: metrics.leading,
            location,
            fits: HashMap::new(),
            face,
        })
    }

    fn font(&self) -> Option<FontRef<'_>> {
        let bytes: &[u8] = (*self.face.bytes).as_ref();
        FontRef::from_index(bytes, self.face.index).ok()
    }

    pub fn has(&self, letter: char) -> bool {
        let font = self.font();
        font.is_some_and(|font| {
            font.charmap()
                .map(letter)
                .is_some_and(|id| id.to_u32() != 0)
        })
    }

    /// From the top of a line to its foot, and its height, for letters of a size
    pub fn line(&self, size: f32) -> [f32; 2] {
        let by = size * self.face.scale / self.per_em;
        let height = self.ascent - self.descent + self.gap;
        [self.ascent * by, height * by]
    }

    /// The glyphs of a text, in the order they are drawn from the left
    pub fn shape(&self, text: &str, size: f32, flags: BufferFlags) -> Vec<Glyph> {
        let mut buffer = Buffer::new();
        buffer.set_flags(flags);
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let font = ShaperFont::new(&self.shaper);
        if harfrust::shape(&font, &mut buffer, ShapeOptions::new()).is_err() {
            return Vec::new();
        }
        let by = size * self.face.scale / self.per_em;
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        let glyphs = glyphs.map(|(info, place)| Glyph {
            id: info.glyph_id,
            letter: info.cluster as usize,
            // Up in the font, down on the page
            offset: [place.x_offset as f32 * by, -(place.y_offset as f32) * by],
            advance: place.x_advance as f32 * by,
        });
        glyphs.collect()
    }

    /// The pixels of a glyph, `shift` quarters of a pixel to the right; none for one with
    /// nothing to draw
    pub fn draw(&mut self, glyph: u32, size: f32, shift: u8) -> Option<Bitmap> {
        let bytes = self.face.bytes.clone();
        let font = FontRef::from_index((*bytes).as_ref(), self.face.index).ok()?;
        let outlines = font.outline_glyphs();
        let outline = outlines.get(GlyphId::new(glyph))?;
        let at = Size::new(size * self.face.scale);
        let fit = self.fits.entry(size.to_bits());
        let fit =
            fit.or_insert_with(|| HintingInstance::new(&outlines, at, &self.location, FIT).ok());
        let mut pen = Pen {
            shift: f32::from(shift) / 4.0,
            path: Vec::new(),
        };
        let fitted = fit.as_ref().is_some_and(|fit| {
            let settings = DrawSettings::hinted(fit, false);
            outline.draw(settings, &mut pen).is_ok()
        });
        if !fitted {
            pen.path.clear();
            let settings = DrawSettings::unhinted(at, &self.location);
            outline.draw(settings, &mut pen).ok()?;
        }
        let (coverage, place) = Mask::new(&pen.path[..]).origin(Origin::TopLeft).render();
        let size = [place.width, place.height];
        (size[0] > 0 && size[1] > 0).then_some(Bitmap {
            size,
            offset: [place.left, place.top],
            coverage,
        })
    }
}

/// Takes the outline of a glyph, down as the page goes
struct Pen {
    shift: f32,
    path: Vec<Command>,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> Vector {
        Vector::new(x + self.shift, -y)
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.push(Command::MoveTo(self.at(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.push(Command::LineTo(self.at(x, y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (control, to) = (self.at(cx, cy), self.at(x, y));
        self.path.push(Command::QuadTo(control, to));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (first, second, to) = (self.at(ax, ay), self.at(bx, by), self.at(x, y));
        self.path.push(Command::CurveTo(first, second, to));
    }

    fn close(&mut self) {
        self.path.push(Command::Close);
    }
}
