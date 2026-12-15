//! What a view of the scene draws in a frame, as its host gives it.

use std::sync::Arc;

use crate::buildings::Buildings;
use crate::camera::OrbitCamera;
use crate::geo::{Local, TileId};
use crate::land::TileTerrain;
use crate::line::Line;
use crate::math::Vec3;
use crate::models::AircraftColors;
use crate::tiles::{Draped, Piece};
use crate::vector::style::Palette;

/// The aircraft at a time: where it is and how it is turned, in radians
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// In the frame of its flight's track, its height above the sea
    pub position: Vec3,
    /// The height of the land under it, above the sea
    pub floor: f32,
    /// Clockwise from the north
    pub yaw: f32,
    /// Nose up
    pub pitch: f32,
    /// Right side down
    pub roll: f32,
    /// The gimbal's pitch, up positive, and its heading clockwise from the north: its own
    /// angles, not the aircraft's
    pub gimbal: Option<(f32, f32)>,
    /// Where the log lost the aircraft and the host guesses its pose: drawn as a ghost, faint
    /// and pale, without its stem
    pub ghost: bool,
    /// The nearby obstacles in front, on the right, behind and on the left: the color of an
    /// arc around the aircraft on that side, as part of it; none without one
    pub obstacles: [Option<[u8; 4]>; 4],
    /// Whether its camera records: its pinhole in the style's `recording` color
    pub recording: bool,
}

/// The colors and sizes of a view, in sRGB
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub background: [u8; 4],
    /// A sky behind the land, the land fading into its horizon: over the imagery, as the land
    /// seen from the air; none: the background behind it
    pub sky: Option<Sky>,
    /// The land without imagery
    pub ground: [u8; 4],
    /// A color the imagery is mixed with, by its alpha: to quiet it, so that the lines stand
    /// out on it
    pub imagery_tint: [u8; 4],
    pub aircraft: AircraftColors,
    /// The camera's pinhole
    pub camera: [u8; 4],
    /// The pinholes of the photos taken: set apart from the camera's
    pub photo: [u8; 4],
    /// The camera's pinhole while it records
    pub recording: [u8; 4],
    pub home: [u8; 4],
    /// The line from the aircraft down to the ground
    pub stem: [u8; 4],
    /// How much of the photos shows, from 0 to 1: to fade them in and out
    pub photos_shown: f32,
    /// Pixels on the screen for a unit of the models, whatever their distance: the aircraft is
    /// about two units wide
    pub model_pixels: f32,
    /// The aircraft's real width in meters, to draw it at its size, small far away and large
    /// near, in place of `model_pixels`: never smaller than a sixth of them, not to be lost
    pub model_meters: Option<f32>,
}

/// The colors of a sky, in sRGB: pale and hazy at the horizon, bluer up toward the zenith
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    pub horizon: [u8; 4],
    pub zenith: [u8; 4],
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
}

impl LandPiece {
    /// The area drawn, in the texture coordinates of the terrain
    pub fn rect(&self) -> [f32; 4] {
        Piece {
            tile: self.terrain.id,
            clip: self.clip,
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
            }
            .rect(),
            Some(skin) if skin.id().z < self.terrain.id.z => {
                // The terrain within the skin, turned around: the skin within the terrain
                let [west, north, east, south] = Piece {
                    tile: skin.id(),
                    clip: self.terrain.id,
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
            && match (&self.skin, &other.skin) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// A flight over the map: the aircraft, its home point and its photos, all in a frame of their
/// own, wherever the view is. Its track is a line of the frame.
#[derive(Debug, Clone)]
pub struct FlightLayer {
    /// The frame its places are in: its track's
    pub origin: Local,
    pub aircraft: Option<Pose>,
    /// The home point, on the ground
    pub home: Option<Vec3>,
    /// The photos taken, in their order, drawn as pinholes: none, or seen from too far, only
    /// as marks the host draws
    pub photos: Option<Photos>,
}

impl FlightLayer {
    fn same(&self, other: &FlightLayer) -> bool {
        self.origin == other.origin
            && self.aircraft == other.aircraft
            && self.home == other.home
            && match (&self.photos, &other.photos) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// A photo the camera took: where it was and where it looked, in radians
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub t: f64,
    /// In the frame of its flight's track, its height above the sea
    pub position: Vec3,
    /// The height of the land under it, above the sea
    pub floor: f32,
    /// The gimbal's pitch, up positive, and its heading clockwise from the north
    pub pitch: f32,
    pub heading: f32,
    /// The aircraft's heading, pitch and roll, as in [`Pose`]: where its lens was
    pub attitude: [f32; 3],
}

/// The photos of a flight drawn as pinholes
#[derive(Debug, Clone)]
pub struct Photos {
    pub shots: Arc<[Shot]>,
    /// Those drawn: their indices in `shots`
    pub shown: std::ops::Range<usize>,
    /// The last one taken, drawn in full, the others faint
    pub last: Option<usize>,
}

impl Photos {
    fn same(&self, other: &Photos) -> bool {
        Arc::ptr_eq(&self.shots, &other.shots)
            && self.shown == other.shown
            && self.last == other.last
    }
}

/// What a view draws in a frame
#[derive(Debug, Clone)]
pub struct Frame {
    /// The frame the camera is in: around where it looks. The land, the buildings and the
    /// flight each have their own, placed in it.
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
    /// The flight over the map; none: the map alone
    pub flight: Option<FlightLayer>,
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
            && match (&self.flight, &other.flight) {
                (Some(a), Some(b)) => a.same(b),
                (None, None) => true,
                _ => false,
            }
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
        };
        assert_eq!(piece.skin_rect(), [0.25, 0.5, 0.5, 0.75]);
        assert_eq!(piece.skin_rect(), piece.rect());
        // The terrain's own texture, over all of it
        let whole = LandPiece {
            terrain,
            skin: map(tile),
            clip: within,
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
