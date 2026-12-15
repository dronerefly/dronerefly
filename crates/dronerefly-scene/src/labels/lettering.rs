//! What writes the names of the map, and the names of a frame as the renderer draws them: the
//! triangles of their letters and the image of their glyphs. The scene knows no font: its
//! host gives each view what lays out its names and cuts them in triangles.

use std::sync::Arc;

use super::Written;
use crate::vector::drawing::LabelKind;
use crate::vector::style::Palette;

/// What lays out the names of the map and writes them, in fonts of its own. One may write for
/// many views, each named by a number of its own.
pub trait Lettering: std::fmt::Debug {
    /// Before a view places its names in a frame: on a dark map or a light one, whose letters
    /// take their edges differently
    fn begin(&self, view: u64, palette: Palette);

    /// A name laid out on one line, letter by letter, at the size [`points`] gives its kind
    fn measure(&self, view: u64, scale: f32, text: &str, kind: LabelKind) -> Letters;

    /// The names of a frame as the renderer draws them: letter by letter, each turned around
    /// its middle, with the color of the land around it
    fn write(&self, view: u64, page: &Page, names: &[Written]) -> Names;

    /// Once a view is gone: drops what was kept for it
    fn forget(&self, view: u64);
}

/// The size of a name of the kind, in points
pub fn points(kind: LabelKind) -> f32 {
    match kind {
        LabelKind::City => 15.0,
        LabelKind::Town => 13.0,
        LabelKind::Village => 12.0,
        LabelKind::Suburb | LabelKind::Water | LabelKind::Peak => 11.0,
        LabelKind::Road => 10.5,
    }
}

/// A name laid out on one line, in points, at the size [`points`] gives its kind
#[derive(Debug, Clone, PartialEq)]
pub struct Letters {
    /// Its width and height
    pub size: [f32; 2],
    /// Each letter: where its middle is from the name's left end, and its width
    pub letters: Vec<(char, f32, f32)>,
}

/// What the letters are drawn on: a view on its host's surface
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    /// Where the view's top-left corner is on the surface, and its size, in points
    pub origin: [f32; 2],
    pub size: [f32; 2],
    /// Pixels per point
    pub scale: f32,
    pub palette: Palette,
}

/// The names of a frame as the renderer draws them, over the image of their view
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub vertices: Vec<NameVertex>,
    /// Three for each triangle
    pub indices: Vec<u32>,
    pub atlas: Arc<Atlas>,
}

/// A corner of a letter: where it is on the view, from -1 to 1 across it and up it, where it
/// is in the image of the glyphs, and its color in sRGB, its alpha in it
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NameVertex {
    pub at: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// The image of the glyphs drawn so far
#[derive(Clone, Default)]
pub struct Atlas {
    /// What made it, and how many times it changed: another image has another key
    pub key: (u64, u64),
    pub size: [u32; 2],
    /// Four bytes a pixel, in sRGB, its alpha in it
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Atlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Atlas")
            .field("key", &self.key)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}
