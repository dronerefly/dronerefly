//! What a view of the scene draws in a frame, as its host gives it.

use std::sync::Arc;

use crate::buildings::Buildings;
use crate::camera::OrbitCamera;
use crate::geo::{Local, Placement, TileId};
use crate::land::TileTerrain;
use crate::light::Light;
use crate::line::Line;
use crate::model::ModelLayer;
use crate::symbol::SymbolLayer;
use crate::tiles::{Draped, Piece};
use crate::vector::style::Palette;

/// The colors of a view, in sRGB
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub background: [u8; 4],
    /// A sky behind the land, the land fading into its horizon: over the imagery, as the land
    /// seen from the air; none: the background behind it
    pub sky: Option<Sky>,
    /// The land without imagery
    pub ground: [u8; 4],
    /// The light of the hour: on the land, the buildings and the models, and the air's colors
    pub light: Light,
    /// The windows drawn on the walls of the buildings
    pub windows: bool,
    /// The shadows the buildings cast away from the light
    pub shadows: bool,
    /// The trees, where the vector tiles hold them
    pub trees: bool,
}

/// A sky behind the land, in the colors of the light's air: pale and hazy at the horizon,
/// bluer up toward the zenith
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    /// The stars in the space behind the globe: the pixels of a point, which their widths are
    /// in; 0: none. See [`crate::stars`].
    pub stars: f32,
}

/// How much of a line a view draws, by the values along it of its points
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineShown {
    All,
    /// The part up to a value
    Until(f64),
    /// The part within `span` up to `until`, fading out away from it
    Trail {
        until: f64,
        span: f64,
    },
    Hidden,
}

/// How a line is drawn
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineStyle {
    /// Its width, in pixels
    pub width: f32,
    /// An edge around it, 1.5 pixels on each side, in sRGB: to set it apart from the land
    pub casing: Option<[u8; 4]>,
    /// Its opacity where the land or a building hides it, from 0 to 1; 0: hidden there
    pub hidden: f32,
    /// The opacity at the top of a curtain from it down to the ground, from 0 to 1; 0: none
    pub curtain: f32,
    /// How much of that the curtain keeps, from 0 to 1: none seen from the top, as a 2D map,
    /// where it would only smear the line
    pub curtain_shown: f32,
    /// How much of the line shows, from 0 to 1: to fade it in and out
    pub shown: f32,
    /// How high the line and its curtain stand over the ground under them, from 0 to 1: 1 at
    /// their heights, 0 on the ground, seen from the top as a 2D map, where a line drawn at
    /// its height would slide over the land as the view moves
    pub risen: f32,
}

/// A line over the map: a track, a route, an edge
#[derive(Debug, Clone)]
pub struct LineLayer {
    pub line: Arc<Line>,
    pub shown: LineShown,
    pub style: LineStyle,
}

impl LineLayer {
    fn same(&self, other: &LineLayer) -> bool {
        Arc::ptr_eq(&self.line, &other.line)
            && self.shown == other.shown
            && self.style == other.style
    }
}

/// A part of the land drawn: the terrain of a tile and its texture, over the tile or over one
/// of its descendants
#[derive(Debug, Clone)]
pub struct LandPiece {
    pub terrain: Arc<TileTerrain>,
    /// Imagery or a part of the map, of the terrain's tile or of a tile within it; none, the
    /// land in its color
    pub skin: Option<Draped>,
    /// The tile whose area is drawn: the terrain's, or one of its descendants
    pub clip: TileId,
    /// The copy of the world it is drawn on, where the world is repeated east and west: that
    /// many worlds east of the world's square. None, the nearest the view.
    pub copy: Option<i32>,
}

impl LandPiece {
    /// Where the points of its terrain are in a view's frame, on its copy of the world
    pub fn placement(&self, local: &Local) -> Placement {
        match self.copy {
            Some(copy) => local.place_on(&self.terrain.origin, copy),
            None => local.place(&self.terrain.origin),
        }
    }

    /// The west, north, east and south edges of its terrain's tile in a view's frame, on its
    /// copy of the world
    pub fn edges(&self, local: &Local) -> [f64; 4] {
        match self.copy {
            Some(copy) => local.tile_edges_on(self.terrain.id, copy),
            None => local.tile_edges(self.terrain.id),
        }
    }

    /// The area drawn, in the texture coordinates of the terrain
    pub fn rect(&self) -> [f32; 4] {
        Piece {
            tile: self.terrain.id,
            clip: self.clip,
            copy: None,
        }
        .rect()
    }

    /// The area its texture covers, in the texture coordinates of the terrain: all of it, the
    /// part of a tile within it, or that of an ancestor around it, past its edges
    pub fn skin_rect(&self) -> [f32; 4] {
        match &self.skin {
            Some(skin) if skin.id().z > self.terrain.id.z => Piece {
                tile: self.terrain.id,
                clip: skin.id(),
                copy: None,
            }
            .rect(),
            Some(skin) if skin.id().z < self.terrain.id.z => {
                // The terrain within the skin, turned around: the skin within the terrain
                let [west, north, east, south] = Piece {
                    tile: skin.id(),
                    clip: self.terrain.id,
                    copy: None,
                }
                .rect();
                let (width, height) = (east - west, south - north);
                [
                    -west / width,
                    -north / height,
                    (1.0 - west) / width,
                    (1.0 - north) / height,
                ]
            }
            _ => [0.0, 0.0, 1.0, 1.0],
        }
    }

    fn same(&self, other: &LandPiece) -> bool {
        Arc::ptr_eq(&self.terrain, &other.terrain)
            && self.clip == other.clip
            && self.copy == other.copy
            && match (&self.skin, &other.skin) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// What a view draws in a frame
#[derive(Debug, Clone)]
pub struct Frame {
    /// The frame the camera is in: around where it looks. The land, the buildings, the lines,
    /// the models and the symbols each have their own, placed in it.
    pub local: Local,
    /// The land as a map in a palette: its parts are the map's, and the buildings take the
    /// map's color
    pub map: Option<Palette>,
    /// The land around the camera, in parts side by side
    pub land: Vec<LandPiece>,
    /// The buildings, as they come, each set with how far it has risen: from 0, flat on the
    /// ground, to 1, at its heights
    pub buildings: Vec<(Arc<Buildings>, f32)>,
    /// The lines over the map, each drawn over those before it
    pub lines: Vec<LineLayer>,
    /// The models over the map, each layer drawn over those before it
    pub models: Vec<ModelLayer>,
    /// The symbols over all of it, each layer drawn over those before it
    pub symbols: Vec<SymbolLayer>,
    pub camera: OrbitCamera,
    /// Pixels
    pub size: [u32; 2],
    /// How far the view is from Mercator, at 0, to the globe, at 1: see [`crate::globe`]
    pub globe: f32,
    /// Meters from the camera's target where the land starts to fade into the background, and
    /// where it is gone: the horizon
    pub fog: Option<[f32; 2]>,
    pub style: Style,
}

impl Frame {
    /// Whether another frame draws the very same image
    pub fn same(&self, other: &Frame) -> bool {
        self.local == other.local
            && self.map == other.map
            && self.land.len() == other.land.len()
            && self.land.iter().zip(&other.land).all(|(a, b)| a.same(b))
            && self.buildings.len() == other.buildings.len()
            && self
                .buildings
                .iter()
                .zip(&other.buildings)
                .all(|(a, b)| Arc::ptr_eq(&a.0, &b.0) && a.1 == b.1)
            && self.lines.len() == other.lines.len()
            && self.lines.iter().zip(&other.lines).all(|(a, b)| a.same(b))
            && self.models.len() == other.models.len()
            && self
                .models
                .iter()
                .zip(&other.models)
                .all(|(a, b)| a.same(b))
            && self.symbols.len() == other.symbols.len()
            && self
                .symbols
                .iter()
                .zip(&other.symbols)
                .all(|(a, b)| a.same(b))
            && self.camera == other.camera
            && self.size == other.size
            && self.globe == other.globe
            && self.fog == other.fog
            && self.style == other.style
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::MapTile;

    #[test]
    fn a_texture_of_a_tile_within_the_terrain_covers_only_its_part() {
        let tile = TileId {
            z: 10,
            x: 529,
            y: 366,
        };
        let terrain = Arc::new(TileTerrain::new(tile, None, 32));
        let within = TileId {
            z: 12,
            x: 529 * 4 + 1,
            y: 366 * 4 + 2,
        };
        let map = |id: TileId| {
            Some(Draped::Map(Arc::new(MapTile {
                id,
                source: tile,
                drawing: Arc::new(Default::default()),
                palette: Palette::Dark,
                scale: 1.0,
            })))
        };
        let piece = LandPiece {
            terrain: terrain.clone(),
            skin: map(within),
            clip: within,
            copy: None,
        };
        assert_eq!(piece.skin_rect(), [0.25, 0.5, 0.5, 0.75]);
        assert_eq!(piece.skin_rect(), piece.rect());
        // The terrain's own texture, over all of it
        let whole = LandPiece {
            terrain,
            skin: map(tile),
            clip: within,
            copy: None,
        };
        assert_eq!(whole.skin_rect(), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_line_draws_the_same_with_the_same_points_shown_the_same_way() {
        let line = Arc::new(Line {
            origin: Local::new(45.0, 6.0),
            points: Vec::new(),
        });
        let layer = LineLayer {
            line: line.clone(),
            shown: LineShown::Until(12.0),
            style: LineStyle {
                width: 3.5,
                casing: None,
                hidden: 0.35,
                curtain: 0.0,
                curtain_shown: 1.0,
                shown: 1.0,
                risen: 1.0,
            },
        };
        assert!(layer.same(&layer.clone()));
        let mut later = layer.clone();
        later.shown = LineShown::Until(13.0);
        assert!(!layer.same(&later));
        let mut sunk = layer.clone();
        sunk.style.risen = 0.5;
        assert!(!layer.same(&sunk));
        // Told by the line itself, not by its points: one placed again is drawn again
        let mut placed = layer.clone();
        placed.line = Arc::new(Line::clone(&line));
        assert!(!layer.same(&placed));
    }
}
