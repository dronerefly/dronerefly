//! The image of the glyphs drawn so far, filled as letters need them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use dronerefly_map::labels::Atlas;
use dronerefly_map::vector::style::Palette;

use crate::font::{Bitmap, Loaded};

const WIDTH: u32 = 1024;
/// The image starts again from nothing past this height, which every GPU takes
const MOST: u32 = 2048;
/// Empty pixels around each glyph: a letter that is turned takes a little of the pixels next to
/// its own, which would show as a dot at its corner
const EDGE: u32 = 1;

/// A glyph of a font at a size, a part of a pixel to the right, drawn for a dark map or a light
/// one
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub face: usize,
    pub glyph: u32,
    /// The bits of its size in pixels
    pub size: u32,
    /// In quarters of a pixel
    pub shift: u8,
    pub is_dark: bool,
}

/// Where a glyph is in the image, in pixels, and where it goes from its place on the line
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Drawn {
    pub at: [u32; 2],
    pub size: [u32; 2],
    pub offset: [i32; 2],
}

pub(crate) struct Glyphs {
    atlas: Arc<Atlas>,
    /// None for a glyph with nothing to draw, as a space
    drawn: HashMap<Key, Option<Drawn>>,
    /// Where the next glyph goes, and the height of its row
    next: [u32; 2],
    row: u32,
}

impl Glyphs {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            atlas: Arc::new(Atlas {
                key: (NEXT.fetch_add(1, Ordering::Relaxed), 0),
                size: [0, 0],
                pixels: Vec::new(),
            }),
            drawn: HashMap::new(),
            next: [EDGE; 2],
            row: 0,
        }
    }

    pub fn atlas(&self) -> &Arc<Atlas> {
        &self.atlas
    }

    /// Before the names of a frame, never amid them: starts the image again once it is full
    pub fn begin(&mut self) {
        if self.next[1] + self.row > MOST * 3 / 4 {
            let key = (self.atlas.key.0, self.atlas.key.1 + 1);
            *self = Glyphs {
                atlas: Arc::new(Atlas {
                    key,
                    ..Atlas::default()
                }),
                ..Glyphs::new()
            };
        }
    }

    /// A glyph, drawn the first time it is asked
    pub fn get(&mut self, key: Key, faces: &mut [Loaded]) -> Option<Drawn> {
        if let Some(drawn) = self.drawn.get(&key) {
            return *drawn;
        }
        let bitmap = faces[key.face].draw(key.glyph, f32::from_bits(key.size), key.shift);
        let drawn = bitmap.and_then(|bitmap| self.add(&bitmap, key.is_dark));
        self.drawn.insert(key, drawn);
        drawn
    }

    fn add(&mut self, bitmap: &Bitmap, is_dark: bool) -> Option<Drawn> {
        let [w, h] = bitmap.size;
        if self.next[0] + w + EDGE > WIDTH {
            self.next = [EDGE, self.next[1] + self.row + EDGE];
            self.row = 0;
        }
        let [left, top] = self.next;
        if w + 2 * EDGE > WIDTH || top + h + EDGE > MOST {
            return None;
        }
        self.next[0] += w + EDGE;
        self.row = self.row.max(h);
        // Copied when a view still draws with the one before
        let atlas = Arc::make_mut(&mut self.atlas);
        let tall = (top + h + EDGE).next_power_of_two().max(128);
        if tall > atlas.size[1] {
            atlas.size = [WIDTH, tall];
            atlas.pixels.resize((WIDTH * tall * 4) as usize, 0);
        }
        for (nth, row) in bitmap.coverage.chunks_exact(w as usize).enumerate() {
            let start = ((top + nth as u32) * WIDTH + left) as usize * 4;
            let to = atlas.pixels[start..].as_chunks_mut::<4>().0;
            for (to, covered) in to.iter_mut().zip(row) {
                *to = [inked(*covered, is_dark); 4];
            }
        }
        atlas.key.1 += 1;
        Some(Drawn {
            at: [left, top],
            size: [w, h],
            offset: bitmap.offset,
        })
    }
}

/// How much of the ink a pixel has, by how much of it the glyph covers: light letters on a dark
/// map look thinner than they are, and have more
fn inked(covered: u8, is_dark: bool) -> u8 {
    if !is_dark {
        return covered;
    }
    let covered = f32::from(covered) / 255.0;
    ((2.0 * covered - covered * covered) * 255.0).round() as u8
}

pub(crate) fn is_dark(palette: Palette) -> bool {
    matches!(palette, Palette::Dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_grows_then_starts_again_once_full() {
        let mut glyphs = Glyphs::new();
        let bitmap = Bitmap {
            size: [100, 100],
            offset: [0, 0],
            coverage: vec![255; 100 * 100],
        };
        let first = glyphs.add(&bitmap, false).unwrap();
        assert_eq!(first.at, [1, 1]);
        assert_eq!(glyphs.atlas.size, [WIDTH, 128]);
        // Ten to a row
        let more: Vec<_> = (0..10).map(|_| glyphs.add(&bitmap, false)).collect();
        assert_eq!(more[9].unwrap().at, [1, 102]);
        assert_eq!(glyphs.atlas.size, [WIDTH, 256]);
        glyphs.begin();
        assert_eq!(glyphs.atlas.size, [WIDTH, 256], "not full yet");
        while glyphs.add(&bitmap, false).is_some() {}
        assert_eq!(glyphs.atlas.size, [WIDTH, MOST]);
        let key = glyphs.atlas.key;
        glyphs.begin();
        assert_eq!(glyphs.atlas.size, [0, 0]);
        assert_eq!(glyphs.atlas.key, (key.0, key.1 + 1));
    }
}
