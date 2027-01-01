//! The tiles of the land around the camera, as on web maps: its elevation, its imagery or the
//! map painted from vector tiles, and the buildings near where it looks. Chosen from the camera
//! each frame, fetched as the view needs them, the nearest first, decoded off the UI thread,
//! and forgotten once no longer used: the land is there wherever the camera goes. The platform
//! fetches them and runs the work ([`Platform`]); whoever shows the map starts each frame with
//! [`Store::begin`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::buildings::{Buildings, Footprint, Site};
use crate::camera::OrbitCamera;
use crate::frame::LandPiece;
use crate::geo::{Area, Local, TileId};
use crate::land::{cells_for, TileTerrain};
use crate::language::Language;
use crate::platform::{Failure, Jobs, Platform, PARALLEL};
use crate::raster::{Raster, RasterTile};
use crate::server::{described, TileServer};
use crate::terrain::Dem;
use crate::tiles::{self, Draped, ImageTile, MapTile, Piece, Sight, MAP_TILE};
use crate::trees::{alone, joined, Place, Trees, FARTHEST};
use crate::vector::drawing::{Drawing, Label};
use crate::vector::schema::BuildingZooms;
use crate::vector::style::Palette;

/// Tiles kept, those used last: the imagery about 90 MB with its mipmaps, the parts of the map
/// only names for what the renderer painted
const IMAGES_KEPT: usize = 256;
const VECTORS_KEPT: usize = 96;
const TREES_KEPT: usize = 512;
const MAP_TILES_KEPT: usize = 512;
const DEMS_KEPT: usize = 128;
/// The tiles whose lowest and highest points are kept, before they are all worked out again
const RANGES_KEPT: usize = 16_384;
const TERRAINS_KEPT: usize = 384;
/// The lowest and highest points of a tile, and the elevation tile they are from
#[derive(Debug, Clone, Copy)]
struct Range {
    heights: tiles::Heights,
    from: TileId,
}

/// Whether a tile is `above` or one of the tiles it is made of
fn within(id: TileId, above: TileId) -> bool {
    let shift = match id.z.checked_sub(above.z) {
        Some(shift) => u32::from(shift),
        None => return false,
    };
    id.x >> shift == above.x && id.y >> shift == above.y
}

/// The steps of the height of the flat land drawn where no elevation has come, in meters
const FLAT_STEP: f32 = 10.0;
/// The most meters an elevation tile may be off the land, up or down, where it smooths it away:
/// about as many as one of its pixels is wide, none to speak of for a sharp one
const SMOOTHED: f32 = 150.0;
const BUILDINGS_KEPT: usize = 256;
/// Zooms the map goes past the last of its vector tiles: drawn from them, it stays sharp
const PAST: u8 = 5;
/// The size and last zoom of the tiles of a land with nothing on it
const BARE: (u32, u8) = (256, 16);
/// The walls' color: a light stone, that reads on the imagery in both themes
const WALLS: [u8; 4] = [0xe2, 0xde, 0xd6, 0xff];
/// The meters around the camera's target the buildings stand in, from the camera's distance,
/// the most tiles of them, and those built at once
const BUILDINGS_REACH: (f32, f32, f32) = (3.0, 800.0, 8000.0);
const BUILDING_TILES: usize = 192;
const BUILDING_JOBS: usize = 4;
/// Buildings raised before the frames are let through: a few milliseconds of work
const RAISED_AT_ONCE: usize = 300;
/// The zoom of the imagery the trees take their colors from: a pixel or two of their crowns
const TINT_ZOOM: u8 = 15;
/// The zoom of the tiles of land kept along the track, whatever the view, and the cells of their
/// terrain on a side, as a tile of 512 pixels: they hold the track's heights where the view
/// doesn't look
pub const ALONG_ZOOM: u8 = 15;
/// The zooms up to it, a bit each
const UP_TO_ALONG: u32 = (1 << (ALONG_ZOOM + 1)) - 1;
const ALONG_CELLS: usize = 128;
/// Times a tile is asked for again after a failure, and the seconds before the first: twice as
/// long before each of the next
const RETRIES: u32 = 4;
const RETRY_AFTER: f64 = 2.0;

/// What a tile is of
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Imagery,
    Vector,
    Elevation,
    /// Trees alone
    Trees,
}

/// A vector tile, decoded: what the map paints, and on its zoom the buildings and the trees
struct VectorTile {
    drawing: Arc<Drawing>,
    footprints: Option<Arc<Vec<Footprint>>>,
    trees: Arc<Vec<Place>>,
}

/// A tile, decoded
enum Decoded {
    Image(ImageTile),
    Vector(VectorTile),
    Elevation(Dem),
    Trees(Vec<Place>),
}

/// A tile that came, or didn't
struct Arrived {
    kind: Kind,
    id: TileId,
    tile: Result<Decoded, Failure>,
    /// The servers it was asked for from: a tile of a server since changed is dropped
    sources: u64,
}

/// A tile that failed: how many times, and when to ask again
struct Retry {
    failures: u32,
    at: f64,
}

/// Where the vector tiles are, as the description of their server tells
struct Description {
    /// The address of the tiles, once known
    tiles: Option<String>,
    asking: Jobs<Option<String>>,
    /// Asked for again until it comes, however long: no tile comes without it
    retry: Retry,
}

impl Description {
    fn new(platform: &Arc<dyn Platform>) -> Self {
        Description {
            tiles: None,
            asking: Jobs::new(platform),
            retry: Retry {
                failures: 0,
                at: 0.0,
            },
        }
    }
}

/// What the land is painted with
#[derive(Debug, Clone, Copy)]
pub enum Skin<'a> {
    Imagery(&'a TileServer),
    /// The map in a palette, for a screen of that many pixels a point
    Map(&'a TileServer, Palette, f32),
    /// The land in its color
    Bare,
}

/// The servers of the land
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub elevation: Option<&'a TileServer>,
    pub skin: Skin<'a>,
}

/// The heights a tile's terrain is made from: there, none to have (at sea level), or a tile
/// to fetch first
enum Heights {
    Ready(Option<Arc<Dem>>),
    Want(TileId),
}

/// The buildings of a vector tile: those at least `lowest` meters high, how far they have risen,
/// and the frame they were last wanted in
pub struct Built {
    made: Made,
    pub buildings: Arc<Buildings>,
    pub risen: f32,
    used: u64,
}

/// The trees to plant among the buildings
#[derive(Clone, Copy)]
pub struct Planting<'a> {
    /// The server of those in tiles of their own; none: those of the vector tiles
    pub trees: Option<&'a TileServer>,
    /// The imagery they take their colors from; none: the map's
    pub imagery: Option<&'a TileServer>,
}

/// What the buildings of a tile are made with
#[derive(Debug, Clone, Copy, PartialEq)]
struct Made {
    /// The height of the lowest of them
    lowest: f32,
    /// With its trees
    planted: bool,
    /// Its trees in the colors of the imagery
    tinted: bool,
}

impl Made {
    /// Whether it does where another is wanted: with as much, if not more
    fn does_for(self, wanted: Made) -> bool {
        self.lowest == wanted.lowest
            && (self.planted || !wanted.planted)
            && (self.tinted || !wanted.tinted)
    }
}

/// Buildings made off the UI thread, for a tile, from the tiles of the servers of then
type Raised = (TileId, Made, Buildings, u64);

/// The tiles of the land
pub struct Store {
    platform: Arc<dyn Platform>,
    /// The time of the frame, in seconds, and how many frames there were
    now: f64,
    frame: u64,
    /// The tiles asked for, each fetched and decoded in a job
    fetching: Jobs<Arrived>,
    /// Where the vector tiles are, when their server has a description that tells it
    described: Description,
    /// Each tile kept with the frame it was last used in
    images: HashMap<TileId, (Arc<ImageTile>, u64)>,
    vectors: HashMap<TileId, (Arc<VectorTile>, u64)>,
    dems: HashMap<TileId, (Arc<Dem>, u64)>,
    trees: HashMap<TileId, (Arc<Vec<Place>>, u64)>,
    /// The lowest and highest points of the tiles asked for, from the elevation tiles above
    /// them: asked for again each frame, for every tile the view may draw, and a scan of the
    /// heights each time. Forgotten as a sharper elevation tile comes, or theirs goes.
    ranges: std::cell::RefCell<HashMap<TileId, Range>>,
    terrains: HashMap<TileId, (Arc<TileTerrain>, u64)>,
    /// The parts of the map, and what they were made for: a palette, and the pixels a point
    /// Keyed by the tile and the vector tile it is painted from
    map: HashMap<(TileId, TileId), (Arc<MapTile>, u64)>,
    look: (Palette, f32),
    pending: HashSet<(Kind, TileId)>,
    /// Those the server doesn't have
    missing: HashSet<(Kind, TileId)>,
    failed: HashMap<(Kind, TileId), Retry>,
    /// The land drawn in the last frame, each part's terrain by the tile it covers, and the
    /// zooms of these tiles, a bit each
    drawn: HashMap<TileId, Arc<TileTerrain>>,
    drawn_zooms: u32,
    /// The terrains kept along the track, made once their heights came
    along: HashMap<TileId, Arc<TileTerrain>>,
    /// The terrains of the parts of the land standing in for tiles not there yet, on the
    /// sharpest heights there of their own place: kept apart from those of the tiles, whose
    /// heights tell where the land may be; and the flat land where no elevation has come
    /// either, at its height
    stand_ins: HashMap<TileId, Arc<TileTerrain>>,
    flat: Option<(i32, Arc<Dem>)>,
    /// Counts the changes of the land drawn or kept along the track: what stands on the land
    /// is placed again when it changes
    revision: u64,
    /// The last revisions, each with the tiles of the land drawn it changed; none: the land
    /// anywhere, as when the tiles along the track change
    changes: std::collections::VecDeque<(u64, Option<Vec<TileId>>)>,
    /// The buildings near the camera, and those being built; the tiles of them wanted in the
    /// last frame
    buildings: HashMap<TileId, Built>,
    wanted: HashSet<TileId>,
    raising: Jobs<Raised>,
    being_raised: HashSet<TileId>,
    /// Whether the trees of the vector tiles are read: from when a view first shows them
    planted: bool,
    /// Counts the changes of the server of each kind of tile: what comes from those of before
    /// is dropped
    sources: [u64; 4],
    /// Of the names of the vector tiles
    language: Arc<Language>,
}

impl Store {
    /// With no tile yet: they come through the platform
    pub fn new(platform: Arc<dyn Platform>) -> Self {
        Store {
            fetching: Jobs::new(&platform),
            described: Description::new(&platform),
            raising: Jobs::new(&platform),
            platform,
            now: 0.0,
            frame: 0,
            images: HashMap::new(),
            vectors: HashMap::new(),
            dems: HashMap::new(),
            trees: HashMap::new(),
            ranges: Default::default(),
            stand_ins: HashMap::new(),
            flat: None,
            terrains: HashMap::new(),
            map: HashMap::new(),
            look: (Palette::default(), 1.0),
            pending: HashSet::new(),
            missing: HashSet::new(),
            failed: HashMap::new(),
            drawn: HashMap::new(),
            drawn_zooms: 0,
            along: HashMap::new(),
            revision: 0,
            changes: std::collections::VecDeque::new(),
            buildings: HashMap::new(),
            wanted: HashSet::new(),
            being_raised: HashSet::new(),
            planted: false,
            sources: [0; 4],
            language: Arc::default(),
        }
    }

    /// Forgets the imagery: another server
    pub fn clear_imagery(&mut self) {
        self.images.clear();
        self.forget_kind(Kind::Imagery);
    }

    /// Forgets the vector tiles, the map painted from them and the buildings: another server
    pub fn clear_vectors(&mut self) {
        self.planted = false;
        self.vectors.clear();
        self.map.clear();
        self.buildings.clear();
        self.wanted.clear();
        self.being_raised.clear();
        self.described = Description::new(&self.platform);
        self.forget_kind(Kind::Vector);
    }

    /// Reads the trees of the vector tiles from now on, of those there too: they are asked for
    /// again. Until then, a view that shows none doesn't spend time on them.
    /// Trees come from the vector tiles, or from tiles of their own.
    pub fn plant(&mut self, vector: &TileServer, trees: Option<&TileServer>) {
        if !self.planted && (vector.has_trees() || trees.is_some()) {
            self.clear_vectors();
            self.planted = true;
        }
    }

    /// Forgets the trees that came in tiles of their own, and what was built with them: another
    /// server
    pub fn clear_trees(&mut self) {
        self.trees.clear();
        self.forget_kind(Kind::Trees);
        self.clear_vectors();
    }

    pub fn has_trees(&self) -> bool {
        !self.trees.is_empty()
    }

    /// Names the places for a reader of the language: the vector tiles are read again for it
    pub fn set_language(&mut self, language: Language) {
        if *self.language != language {
            self.language = Arc::new(language);
            self.clear_vectors();
        }
    }

    /// Forgets the tiles of a kind on their way, missing or failed; those that come later are
    /// dropped
    fn forget_kind(&mut self, forgotten: Kind) {
        self.pending.retain(|(kind, _)| *kind != forgotten);
        self.missing.retain(|(kind, _)| *kind != forgotten);
        self.failed.retain(|(kind, _), _| *kind != forgotten);
        self.sources[forgotten as usize] += 1;
    }

    /// Whether tiles or buildings are on their way
    pub fn is_busy(&self) -> bool {
        !self.pending.is_empty() || self.raising.is_busy() || self.described.asking.is_busy()
    }

    /// Whether vector tiles came: the map or buildings are made of them
    pub fn has_vectors(&self) -> bool {
        !self.vectors.is_empty()
    }

    /// The land the camera sees, in parts side by side: each tile as soon as its heights and
    /// its skin are there, the part of its nearest ancestor there over it until then
    pub fn land(&mut self, sight: &Sight, sources: &Sources) -> Vec<LandPiece> {
        let (now, frame) = self.arrived();
        if let Skin::Map(_, palette, scale) = sources.skin {
            if self.look != (palette, scale) {
                self.look = (palette, scale);
                self.map.clear();
            }
        }
        let (tile_size, max_zoom) = match sources.skin {
            Skin::Imagery(server) => (server.tile_size, server.max_zoom),
            Skin::Map(server, ..) => (MAP_TILE, server.max_zoom.saturating_add(PAST)),
            Skin::Bare => BARE,
        };
        let cells = cells_for(tile_size);
        let chosen = tiles::choose(
            sight,
            tile_size,
            max_zoom,
            |id| {
                self.skin_ready(id, sources)
                    && matches!(
                        self.heights(id, sources.elevation, cells),
                        Heights::Ready(_)
                    )
            },
            |id| {
                self.terrains
                    .get(&id)
                    .map(|(terrain, _)| terrain.heights.into())
                    .or_else(|| self.heights_from_above(id))
            },
        );

        let coarse = self.ask(&chosen.coarse, sources, cells, now);
        let seen = self.ask(&chosen.want, sources, cells, now);
        if !coarse && !seen {
            self.ask(&chosen.later, sources, cells, now);
        }
        self.retry_later(now);

        let mut land = Vec::with_capacity(chosen.draw.len());
        for piece in &chosen.draw {
            // A part of an ancestor over a tile not there yet: its imagery over the sharpest
            // heights there of the tile itself, not the ancestor's coarse ones, which may be
            // well over or under the land, and the tiles that come would be set in it
            if piece.tile != piece.clip {
                let terrain = self.stand_in(piece.clip, sources.elevation, sight, cells);
                let skin = self.skin(*piece, sources, frame);
                land.push(LandPiece {
                    terrain,
                    skin,
                    clip: piece.clip,
                    copy: piece.copy,
                });
                continue;
            }
            let Heights::Ready(dem) = self.heights(piece.tile, sources.elevation, cells) else {
                continue;
            };
            let dem_id = dem.as_ref().map(|dem| dem.id);
            let terrain = match self.terrains.get(&piece.tile) {
                Some((terrain, _))
                    if terrain.dem.as_ref().map(|dem| dem.id) == dem_id
                        && terrain.cells == cells =>
                {
                    terrain.clone()
                }
                _ => {
                    let terrain = Arc::new(TileTerrain::new(piece.tile, dem, cells));
                    self.terrains.insert(piece.tile, (terrain.clone(), frame));
                    terrain
                }
            };
            let skin = self.skin(*piece, sources, frame);
            land.push(LandPiece {
                terrain,
                skin,
                clip: piece.clip,
                copy: piece.copy,
            });
        }
        // Where nothing has come, the land in its color rather than the sky through it
        for &(id, copy) in &chosen.bare {
            let terrain = self.stand_in(id, sources.elevation, sight, cells);
            land.push(LandPiece {
                terrain,
                skin: None,
                clip: id,
                copy,
            });
        }
        // The terrains of the parts standing in for tiles not there, while they do
        let standing: HashSet<TileId> = chosen
            .draw
            .iter()
            .filter(|piece| piece.tile != piece.clip)
            .map(|piece| piece.clip)
            .chain(chosen.bare.iter().map(|&(id, _)| id))
            .collect();
        self.stand_ins.retain(|id, _| standing.contains(id));
        // The land as it is: not the flat land guessed where no heights came, or the track would
        // be set on it, and the camera fitted to it
        let guessed = |terrain: &TileTerrain| match (&terrain.dem, &self.flat) {
            (Some(dem), Some((_, flat))) => Arc::ptr_eq(dem, flat),
            _ => false,
        };
        let now_drawn: HashMap<TileId, Arc<TileTerrain>> = land
            .iter()
            .filter(|piece| !guessed(&piece.terrain))
            .map(|piece| (piece.clip, piece.terrain.clone()))
            .collect();
        let same = now_drawn.len() == self.drawn.len()
            && now_drawn.iter().all(|(clip, terrain)| {
                self.drawn
                    .get(clip)
                    .is_some_and(|other| Arc::ptr_eq(other, terrain))
            });
        if !same {
            // The tiles come, gone, or with another terrain
            let changed = now_drawn
                .iter()
                .filter(|(clip, terrain)| {
                    self.drawn
                        .get(clip)
                        .is_none_or(|other| !Arc::ptr_eq(other, terrain))
                })
                .map(|(clip, _)| *clip)
                .chain(
                    self.drawn
                        .keys()
                        .filter(|clip| !now_drawn.contains_key(clip))
                        .copied(),
                )
                .collect();
            self.drawn_zooms = now_drawn.keys().fold(0, |zooms, id| zooms | 1 << id.z);
            self.drawn = now_drawn;
            self.changed(Some(changed));
        }
        // What is drawn, and the tiles above it the view starts from, are kept the longest
        for piece in &chosen.draw {
            let mut at = Some(piece.tile);
            while let Some(id) = at {
                if let Some((_, used)) = self.images.get_mut(&id) {
                    *used = frame;
                }
                if let Some((_, used)) = self.terrains.get_mut(&id) {
                    *used = frame;
                }
                if let Skin::Map(server, ..) = sources.skin {
                    if let Some((_, used)) = self.vectors.get_mut(&source(id, server)) {
                        *used = frame;
                    }
                }
                if let Heights::Ready(Some(dem)) = self.heights(id, sources.elevation, cells) {
                    if let Some((_, used)) = self.dems.get_mut(&dem.id) {
                        *used = frame;
                    }
                }
                at = id.parent();
            }
        }
        forget(&mut self.images, IMAGES_KEPT, frame);
        // Here too, as far views have no buildings; those of the last frame are kept, as its
        // buildings may be made from them
        forget(&mut self.vectors, VECTORS_KEPT, frame.saturating_sub(1));
        // The parts painted from a tile hold its drawing, megabytes for some: they go with it
        let vectors = &self.vectors;
        self.map.retain(|(_, from), _| vectors.contains_key(from));
        forget(&mut self.map, MAP_TILES_KEPT, frame);
        let dems = self.dems.len();
        forget(&mut self.dems, DEMS_KEPT, frame);
        if self.dems.len() != dems {
            let kept = &self.dems;
            self.ranges
                .get_mut()
                .retain(|_, range| kept.contains_key(&range.from));
        }
        forget(&mut self.terrains, TERRAINS_KEPT, frame);
        land
    }

    /// Asks for what tiles need, in their order, while requests are left; whether some of it is
    /// still to come
    fn ask(&mut self, tiles: &[TileId], sources: &Sources, cells: usize, now: f64) -> bool {
        let mut waits = false;
        for &id in tiles {
            if self.pending.len() >= PARALLEL {
                return true;
            }
            let heights = self.heights(id, sources.elevation, cells);
            if let (Heights::Want(dem), Some(server)) = (&heights, sources.elevation) {
                waits |= self.request(Kind::Elevation, *dem, server, now);
            }
            waits |= match sources.skin {
                Skin::Imagery(server) => {
                    let had = self.nearest_had(Kind::Imagery, id);
                    self.request(Kind::Imagery, had, server, now)
                }
                Skin::Map(server, ..) => {
                    self.request(Kind::Vector, source(id, server), server, now)
                }
                Skin::Bare => false,
            };
        }
        waits
    }

    /// Whether what a tile is painted with is there
    fn skin_ready(&self, id: TileId, sources: &Sources) -> bool {
        match sources.skin {
            Skin::Imagery(_) => self.images.contains_key(&id),
            Skin::Map(server, ..) => self.vectors.contains_key(&source(id, server)),
            Skin::Bare => true,
        }
    }

    /// What a part of the land is painted with, marked as used. Imagery: the image of its tile.
    /// The map: the part's own area, painted at its zoom from the sharpest vector tile there: a
    /// parent's data stands in while the part's own comes, painted again, as the parent's image
    /// would show its lines and names as wide as at its zoom, roads hundreds of meters wide.
    fn skin(&mut self, piece: Piece, sources: &Sources, frame: u64) -> Option<Draped> {
        match sources.skin {
            Skin::Imagery(_) => self.images.get_mut(&piece.tile).map(|(tile, used)| {
                *used = frame;
                Draped::Image(tile.clone())
            }),
            Skin::Map(server, palette, scale) => {
                let id = piece.clip;
                let mut from = source(id, server);
                while !self.vectors.contains_key(&from) {
                    from = from.parent()?;
                }
                let (vector, used) = self.vectors.get_mut(&from)?;
                *used = frame;
                let drawing = vector.drawing.clone();
                let (tile, used) = self.map.entry((id, from)).or_insert_with(|| {
                    let tile = MapTile {
                        id,
                        source: from,
                        drawing,
                        palette,
                        scale,
                    };
                    (Arc::new(tile), frame)
                });
                *used = frame;
                Some(Draped::Map(tile.clone()))
            }
            Skin::Bare => None,
        }
    }

    /// The heights a tile's terrain of `cells` on a side is made from: the elevation tile with
    /// about a pixel for each cell of its grid, or the nearest above it the server has
    fn heights(&self, id: TileId, elevation: Option<&TileServer>, cells: usize) -> Heights {
        let Some(server) = elevation else {
            return Heights::Ready(None);
        };
        let shift = (server.tile_size / cells as u32).max(1).ilog2() as u8;
        self.heights_at_zoom(id, id.z.saturating_sub(shift), server)
    }

    /// The lowest and highest points of a tile from the sharpest elevation tile come above it,
    /// with room for what a coarse one smooths away: rather than the camera's target's height,
    /// which may be far from the land, and the tiles seen taken for out of the view
    fn heights_from_above(&self, id: TileId) -> Option<tiles::Heights> {
        if let Some(range) = self.ranges.borrow().get(&id) {
            return Some(range.heights);
        }
        let mut at = Some(id);
        while let Some(tile) = at {
            if let Some((dem, _)) = self.dems.get(&tile) {
                let n = f64::from(1u32 << id.z);
                let area = [
                    f64::from(id.x) / n,
                    f64::from(id.y) / n,
                    f64::from(id.x + 1) / n,
                    f64::from(id.y + 1) / n,
                ];
                let (low, high) = dem.range(area);
                let middle = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
                let side = Local::at_world(middle).meters() / f64::from(1u32 << tile.z);
                let off = ((side / f64::from(dem.size)) as f32).min(SMOOTHED);
                let range = tiles::Heights { low, high, off };
                let mut ranges = self.ranges.borrow_mut();
                if ranges.len() >= RANGES_KEPT {
                    ranges.clear();
                }
                ranges.insert(
                    id,
                    Range {
                        heights: range,
                        from: tile,
                    },
                );
                return Some(range);
            }
            at = tile.parent();
        }
        None
    }

    /// The terrain of a part standing in for a tile not there yet, on the sharpest heights
    /// there over it: the coarse ones of the tile drawn there may be well over or under the
    /// land, and the tiles that come would be set in it
    fn stand_in(
        &mut self,
        id: TileId,
        elevation: Option<&TileServer>,
        sight: &Sight,
        cells: usize,
    ) -> Arc<TileTerrain> {
        let dem = self.known_heights(id, elevation, sight);
        if let Some(terrain) = self.stand_ins.get(&id) {
            let same = match (&terrain.dem, &dem) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if same && terrain.cells == cells {
                return terrain.clone();
            }
        }
        let terrain = Arc::new(TileTerrain::new(id, dem, cells));
        self.stand_ins.insert(id, terrain.clone());
        terrain
    }

    /// The sharpest heights there are over a tile, of its own elevation tile or of one above
    /// it, whether it was asked for or not; where none has come, flat at the target's height
    /// rather than at the sea's level; none without elevation
    fn known_heights(
        &mut self,
        id: TileId,
        elevation: Option<&TileServer>,
        sight: &Sight,
    ) -> Option<Arc<Dem>> {
        let server = elevation?;
        let mut at = Some(ancestor(id, id.z.min(server.max_zoom)));
        while let Some(tile) = at {
            if let Some((dem, _)) = self.dems.get(&tile) {
                return Some(dem.clone());
            }
            at = tile.parent();
        }
        // Rounded to a few meters, so that the flat land isn't made again each frame
        let key = (sight.camera.target[2] as f32 / FLAT_STEP).round() as i32;
        if let Some((at, flat)) = &self.flat {
            if *at == key {
                return Some(flat.clone());
            }
        }
        let flat = Arc::new(Dem::flat(key as f32 * FLAT_STEP));
        self.flat = Some((key, flat.clone()));
        Some(flat)
    }

    /// The elevation tile of a zoom over a tile, or the nearest above it the server has
    fn heights_at_zoom(&self, id: TileId, z: u8, server: &TileServer) -> Heights {
        let mut at = ancestor(id, z.min(server.max_zoom));
        loop {
            if let Some((dem, _)) = self.dems.get(&at) {
                return Heights::Ready(Some(dem.clone()));
            }
            if !self.missing.contains(&(Kind::Elevation, at)) {
                return Heights::Want(at);
            }
            match at.parent() {
                Some(parent) => at = parent,
                None => return Heights::Ready(None),
            }
        }
    }

    /// Keeps the terrain of the tiles along the track, whatever the view: their elevation asked
    /// for before the view's, their terrain made once it came, and kept until another flight
    pub fn keep_along(&mut self, tiles: &[TileId], elevation: Option<&TileServer>) {
        let (now, _) = self.arrived();
        let mut added = false;
        for &id in tiles {
            if self.along.contains_key(&id) {
                continue;
            }
            match self.heights(id, elevation, ALONG_CELLS) {
                Heights::Ready(dem) => {
                    let terrain = Arc::new(TileTerrain::new(id, dem, ALONG_CELLS));
                    self.along.insert(id, terrain);
                    added = true;
                }
                Heights::Want(dem) => {
                    if let (Some(server), true) = (elevation, self.pending.len() < PARALLEL) {
                        self.request(Kind::Elevation, dem, server, now);
                    }
                }
            }
        }
        if added {
            self.changed(None);
        }
    }

    /// Forgets the tiles kept along the track: another flight
    pub fn forget_along(&mut self) {
        self.along.clear();
        self.changed(None);
    }

    /// The height of the land at a place of the world, above the sea, as it is drawn: on the
    /// land drawn there, else on the tiles along the track; none where neither is yet
    pub fn land_at(&self, world: [f64; 2]) -> Option<f32> {
        surface(&self.drawn, self.drawn_zooms, world)
            .or_else(|| surface(&self.along, UP_TO_ALONG, world))
    }

    /// The height of the land at a place of the world on the tiles along the track only: the
    /// same whatever the view; none until its tile's heights came
    pub fn land_along(&self, world: [f64; 2]) -> Option<f32> {
        surface(&self.along, UP_TO_ALONG, world)
    }

    /// Changes whenever the land drawn or kept along the track changes
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A new revision, of the land under these tiles; none: of the land anywhere
    fn changed(&mut self, tiles: Option<Vec<TileId>>) {
        const KEPT: usize = 64;
        self.revision += 1;
        if self.changes.len() == KEPT {
            self.changes.pop_front();
        }
        self.changes.push_back((self.revision, tiles));
    }

    /// Whether the land in a box of the world, west, north, east, south, changed since a
    /// revision; so far back it isn't known: it did
    pub fn changed_since(&self, revision: u64, area: [f64; 4]) -> bool {
        if revision == self.revision {
            return false;
        }
        let known = self
            .changes
            .front()
            .is_some_and(|(first, _)| *first <= revision + 1);
        !known
            || self
                .changes
                .iter()
                .filter(|(at, _)| *at > revision)
                .any(|(_, tiles)| {
                    tiles.as_ref().is_none_or(|tiles| {
                        tiles.iter().any(|tile| {
                            let n = f64::from(1u32 << tile.z);
                            let [west, north] = [f64::from(tile.x) / n, f64::from(tile.y) / n];
                            west <= area[2]
                                && west + 1.0 / n >= area[0]
                                && north <= area[3]
                                && north + 1.0 / n >= area[1]
                        })
                    })
                })
    }

    /// The names on the parts of the map drawn: each with the vector tile it is in, once
    pub fn labels(&self, land: &[LandPiece]) -> Vec<(TileId, Label)> {
        let mut sources: Vec<TileId> = Vec::new();
        let mut labels = Vec::new();
        for piece in land {
            let Some(Draped::Map(tile)) = &piece.skin else {
                continue;
            };
            if sources.contains(&tile.source) {
                continue;
            }
            sources.push(tile.source);
            labels.extend(
                tile.drawing
                    .labels
                    .iter()
                    .map(|label| (tile.source, label.clone())),
            );
        }
        labels
    }

    /// The buildings to draw: each tile's, but on the way from a zoom to another, where the
    /// tiles of one stand in place of those of the other. A tile wanted in place of others is
    /// drawn once all those wanted with it are built, and the others are then no longer: the
    /// same land never has buildings of both zooms, nor none of either.
    pub fn standing(&self) -> impl Iterator<Item = &Built> {
        let hidden = self.hidden();
        self.buildings
            .iter()
            .filter(move |(id, _)| !hidden.contains(id))
            .map(|(_, built)| built)
    }

    pub fn standing_mut(&mut self) -> impl Iterator<Item = &mut Built> {
        let hidden = self.hidden();
        self.buildings
            .iter_mut()
            .filter(move |(id, _)| !hidden.contains(id))
            .map(|(_, built)| built)
    }

    /// The tiles built but not drawn: those the tiles of another zoom, all built, stand in
    /// place of, and those wanted that wait for the tiles of another zoom to go
    fn hidden(&self) -> HashSet<TileId> {
        let instead = |id: TileId| {
            self.wanted
                .iter()
                .filter(move |wanted| wanted.z != id.z && overlap(**wanted, id))
        };
        let replaced: HashSet<TileId> = self
            .buildings
            .keys()
            .filter(|id| !self.wanted.contains(id))
            .filter(|id| {
                let mut instead = instead(**id).peekable();
                instead.peek().is_some()
                    && instead.all(|wanted| self.buildings.contains_key(wanted))
            })
            .copied()
            .collect();
        let waiting: Vec<TileId> = self
            .buildings
            .keys()
            .filter(|id| self.wanted.contains(id))
            .filter(|id| {
                self.buildings.keys().any(|other| {
                    other.z != id.z
                        && !self.wanted.contains(other)
                        && !replaced.contains(other)
                        && overlap(*other, **id)
                })
            })
            .copied()
            .collect();
        replaced.into_iter().chain(waiting).collect()
    }

    /// Raises the buildings of the vector tiles around the camera's target: all of them near
    /// it, only the higher ones farther, those that stand out from afar. Each tile's buildings
    /// are built off the UI thread once its tile and the heights under it are there.
    pub fn raise(
        &mut self,
        local: &Local,
        camera: &OrbitCamera,
        vector: &TileServer,
        elevation: Option<&TileServer>,
        planting: Option<Planting>,
    ) {
        let (now, frame) = self.arrived();
        let zooms = building_zooms(vector);
        let (per_distance, least, most) = BUILDINGS_REACH;
        let reach = (camera.distance * per_distance).clamp(least, most);
        let target = camera.target;
        let corner = |east: f32, north: f32| {
            local.to_geo(target[0] + f64::from(east), target[1] + f64::from(north))
        };
        let (south, west) = corner(-reach, -reach);
        let (north, east) = corner(reach, reach);
        let area = Area {
            south,
            west,
            north,
            east,
        };
        let away = |id: TileId| {
            let [w, n, e, s] = local.tile_edges(id);
            let dx = target[0] - target[0].clamp(w, e);
            let dy = target[1] - target[1].clamp(s, n);
            dx.hypot(dy) as f32
        };
        // All of them near the target, only the higher ones farther, those that stand out
        let lowest = |away: f32| {
            if away < reach / 3.0 {
                0.0
            } else if away < reach * 2.0 / 3.0 {
                12.0
            } else {
                40.0
            }
        };
        // The tiles of the tall ones over the area; near the target, those of all of them in
        // their place, where the schema has them on a higher zoom. The nearest first.
        let mut near: Vec<(TileId, f32, f32)> = Vec::new();
        for id in area.tiles(zooms.tall) {
            let far = away(id);
            if far > reach {
                continue;
            }
            match lowest(far) {
                0.0 if zooms.all > zooms.tall => near.extend(
                    descendants(id, zooms.all)
                        .map(|child| (child, away(child), 0.0))
                        .filter(|&(_, away, _)| away <= reach),
                ),
                lowest => near.push((id, far, lowest)),
            }
        }
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        near.truncate(BUILDING_TILES);
        self.wanted = near.iter().map(|&(id, ..)| id).collect();

        for &(id, far, lowest) in &near {
            // No tree so far that they would be specks
            let planting = planting.filter(|_| self.planted && far <= FARTHEST);
            let wanted = Made {
                lowest,
                planted: planting.is_some(),
                tinted: planting.is_some_and(|planting| planting.imagery.is_some()),
            };
            if let Some(built) = self.buildings.get_mut(&id) {
                built.used = frame;
                if built.made.does_for(wanted) {
                    continue;
                }
            }
            // Trees of tiles of their own, once they all came: the buildings don't wait for them
            let mut planted = planting.is_some();
            let alone = planting.and_then(|planting| planting.trees).map(|server| {
                let tiles: Vec<TileId> = if id.z < server.min_zoom {
                    descendants(id, server.min_zoom).collect()
                } else {
                    vec![ancestor(id, server.max_zoom)]
                };
                let mut alone = Vec::new();
                for at in tiles {
                    if let Some((tile, used)) = self.trees.get_mut(&at) {
                        *used = frame;
                        alone.push((at, tile.clone()));
                    } else if !self.missing.contains(&(Kind::Trees, at)) {
                        planted = false;
                        if self.pending.len() < PARALLEL {
                            self.request(Kind::Trees, at, server, now);
                        }
                    }
                }
                alone
            });
            // The imagery its trees take their colors from, once it came
            let mut tint = None;
            let imagery = planting.and_then(|planting| planting.imagery);
            if let (true, Some(server)) = (planted, imagery) {
                let at = ancestor(id, server.max_zoom.min(TINT_ZOOM));
                if let Some((image, used)) = self.images.get_mut(&at) {
                    *used = frame;
                    tint = Some(image.clone());
                } else if self.pending.len() < PARALLEL {
                    self.request(Kind::Imagery, at, server, now);
                }
            }
            let made = Made {
                lowest,
                planted,
                tinted: tint.is_some(),
            };
            if (self.buildings.get(&id)).is_some_and(|built| built.made.does_for(made)) {
                continue;
            }
            if self.being_raised.contains(&id) || self.being_raised.len() >= BUILDING_JOBS {
                continue;
            }
            let Some((tile, used)) = self.vectors.get_mut(&id) else {
                if self.pending.len() < PARALLEL {
                    self.request(Kind::Vector, id, vector, now);
                }
                continue;
            };
            *used = frame;
            let Some(footprints) = tile.footprints.clone() else {
                continue;
            };
            let trees = planted.then(|| tile.trees.clone());
            // Their ground as sharp as the land drawn around them up close: from the elevation
            // tile of their own zoom, not one that holds the whole tile in a pixel a cell
            let heights = match elevation {
                Some(server) => self.heights_at_zoom(id, id.z, server),
                None => Heights::Ready(None),
            };
            let dem = match heights {
                Heights::Ready(dem) => dem,
                Heights::Want(dem) => {
                    if let (Some(server), true) = (elevation, self.pending.len() < PARALLEL) {
                        self.request(Kind::Elevation, dem, server, now);
                    }
                    continue;
                }
            };
            // The colors of the land under them, from the sharpest imagery over the tile
            let mut images: Vec<Arc<ImageTile>> = self
                .images
                .iter()
                .filter(|(image, _)| {
                    let (top, low) = if image.z <= id.z {
                        (*image, &id)
                    } else {
                        (&id, *image)
                    };
                    ancestor(*low, top.z) == *top
                })
                .map(|(_, (image, _))| image.clone())
                .collect();
            images.sort_by_key(|image| std::cmp::Reverse(image.id.z));
            self.being_raised.insert(id);
            let sources = self.sources[Kind::Vector as usize];
            let platform = self.platform.clone();
            self.raising.spawn(async move {
                let height =
                    |lat: f64, lon: f64| dem.as_ref().map_or(0.0, |dem| dem.height_at(lat, lon));
                let color =
                    |lat: f64, lon: f64| images.iter().find_map(|image| image.color_at(lat, lon));
                let standing: Vec<Footprint> = footprints
                    .iter()
                    .filter(|footprint| footprint.height >= lowest)
                    .cloned()
                    .collect();
                let mut buildings = Buildings::around(&standing);
                // A city has thousands in a tile
                for few in standing.chunks(RAISED_AT_ONCE) {
                    platform.pause().await;
                    let site = Site {
                        height: &height,
                        color: &color,
                        shade: lowest == 0.0,
                    };
                    buildings.raise(&site, few, WALLS);
                }
                if standing.is_empty() {
                    let n = f64::from(1u32 << id.z);
                    buildings.origin =
                        Local::at_world([(f64::from(id.x) + 0.5) / n, (f64::from(id.y) + 0.5) / n]);
                }
                if let Some(mut trees) = trees {
                    if let Some(alone) = alone {
                        trees = Arc::new(joined(id, &alone, &trees));
                    }
                    buildings.trees =
                        Trees::new(id, &buildings.origin, &trees, &height, &|lat, lon| {
                            tint.as_ref()?.color_at(lat, lon)
                        });
                }
                (id, made, buildings, sources)
            });
        }
        self.retry_later(now);
        if self.buildings.len() > BUILDINGS_KEPT {
            let mut by_use: Vec<(u64, TileId)> = self
                .buildings
                .iter()
                .map(|(id, built)| (built.used, *id))
                .collect();
            by_use.sort_unstable_by_key(|(used, _)| *used);
            for (_, id) in by_use
                .into_iter()
                .take(self.buildings.len() - BUILDINGS_KEPT)
            {
                self.buildings.remove(&id);
            }
        }
        forget(&mut self.vectors, VECTORS_KEPT, frame);
        forget(&mut self.trees, TREES_KEPT, frame);
    }

    /// Starts a frame, at a time in seconds: before anything else is asked of it in the frame
    pub fn begin(&mut self, now: f64) {
        self.now = now;
        self.frame += 1;
    }

    /// The tiles that came, then the time and the frame
    fn arrived(&mut self) -> (f64, u64) {
        let (now, frame) = (self.now, self.frame);
        self.receive(now, frame);
        (now, frame)
    }

    /// Takes in the tiles that came, and the buildings raised, whether the view still raises
    /// any or not: left where they ended, they would be on their way for ever. They come as
    /// used now: forgotten before they are drawn, they would be asked for again and again.
    fn receive(&mut self, now: f64, frame: u64) {
        for ended in self.raising.poll() {
            let Ok((id, made, buildings, sources)) = ended else {
                continue;
            };
            if sources != self.sources[Kind::Vector as usize] {
                continue;
            }
            self.being_raised.remove(&id);
            // Built again for another distance, or on another zoom, they are up already
            let risen = self
                .buildings
                .iter()
                .filter(|(other, _)| overlap(**other, id))
                .map(|(_, built)| built.risen)
                .fold(0.0, f32::max);
            self.buildings.insert(
                id,
                Built {
                    made,
                    buildings: Arc::new(buildings),
                    risen,
                    used: frame,
                },
            );
        }
        for ended in self.described.asking.poll() {
            let Description { tiles, retry, .. } = &mut self.described;
            *tiles = ended.ok().flatten();
            if tiles.is_none() {
                retry.failures += 1;
                retry.at = now + RETRY_AFTER * f64::from(1u32 << retry.failures.min(RETRIES + 1));
            }
        }
        // A job that panicked ends with a failed tile: none lost
        for arrived in self.fetching.poll().into_iter().flatten() {
            if arrived.sources != self.sources[arrived.kind as usize] {
                continue;
            }
            let key = (arrived.kind, arrived.id);
            self.pending.remove(&key);
            match arrived.tile {
                Ok(decoded) => {
                    self.failed.remove(&key);
                    match decoded {
                        Decoded::Image(tile) => {
                            self.images.insert(arrived.id, (Arc::new(tile), frame));
                        }
                        Decoded::Vector(tile) => {
                            self.vectors.insert(arrived.id, (Arc::new(tile), frame));
                        }
                        Decoded::Trees(trees) => {
                            self.trees.insert(arrived.id, (Arc::new(trees), frame));
                        }
                        Decoded::Elevation(dem) => {
                            self.dems.insert(arrived.id, (Arc::new(dem), frame));
                            // Only the tiles it is sharper for than the one they were from: all
                            // of them at each arrival made a scan of the tiles seen, each of a
                            // whole elevation tile, a frame of a tenth of a second on the web
                            let sharper = arrived.id;
                            self.ranges.get_mut().retain(|id, range| {
                                !(within(*id, sharper) && range.from.z <= sharper.z)
                            });
                        }
                    }
                }
                // No vector tile where there is nothing to draw: the bare land
                Err(Failure::Missing) if arrived.kind == Kind::Vector => {
                    let empty = VectorTile {
                        drawing: Arc::new(Drawing::default()),
                        footprints: Some(Arc::new(Vec::new())),
                        trees: Arc::default(),
                    };
                    self.vectors.insert(arrived.id, (Arc::new(empty), frame));
                }
                Err(Failure::Missing) => {
                    self.missing.insert(key);
                }
                Err(Failure::Failed(_)) => {
                    let retry = self.failed.entry(key).or_insert(Retry {
                        failures: 0,
                        at: now,
                    });
                    retry.failures += 1;
                    retry.at = now + RETRY_AFTER * f64::from(1u32 << retry.failures.min(8));
                    if retry.failures > RETRIES {
                        self.failed.remove(&key);
                        self.missing.insert(key);
                    }
                }
            }
        }
    }

    /// A tile, or where the server hasn't it, its nearest ancestor not known to be missing: what
    /// is drawn in its place. Asked for in its stead, else a camera that came down at once, past
    /// the zooms between, would show the much coarser tile it left from (imagery that stops a
    /// zoom or two short of the view, as the rural land often does)
    fn nearest_had(&self, kind: Kind, id: TileId) -> TileId {
        let mut at = id;
        while self.missing.contains(&(kind, at)) {
            match at.parent() {
                Some(parent) => at = parent,
                None => break,
            }
        }
        at
    }

    /// Asks for a tile unless it is there, on its way, missing or waiting to be asked again;
    /// whether it is on its way
    fn request(&mut self, kind: Kind, id: TileId, server: &TileServer, now: f64) -> bool {
        let key = (kind, id);
        let there = match kind {
            Kind::Imagery => self.images.contains_key(&id),
            Kind::Vector => self.vectors.contains_key(&id),
            Kind::Elevation => self.dems.contains_key(&id),
            Kind::Trees => self.trees.contains_key(&id),
        };
        if there
            || self.missing.contains(&key)
            || self.failed.get(&key).is_some_and(|retry| retry.at > now)
        {
            return false;
        }
        if self.pending.contains(&key) {
            return true;
        }
        let Some(url) = self.address(kind, server, now).map(|tiles| id.url(tiles)) else {
            return false;
        };
        self.pending.insert(key);
        let zooms = building_zooms(server);
        let buildings = id.z == zooms.all || id.z == zooms.tall;
        let planted = self.planted;
        let (schema, sources) = (server.schema, self.sources[kind as usize]);
        let language = self.language.clone();
        let failed = move |message: String| Arrived {
            kind,
            id,
            tile: Err(Failure::Failed(message)),
            sources,
        };
        let fetching = self.platform.fetch(url);
        let platform = self.platform.clone();
        let fetched = async move {
            let bytes = fetching.await;
            let undecoded = || Failure::Failed("not a tile".to_owned());
            let raster = match kind {
                Kind::Imagery => Some(Raster::Imagery),
                Kind::Elevation => Some(Raster::Elevation),
                Kind::Vector | Kind::Trees => None,
            };
            let tile = match (bytes, raster) {
                (Err(failure), _) => Err(failure),
                (Ok(bytes), Some(raster)) => match platform.decode(raster, id, bytes).await {
                    Some(RasterTile::Image(tile)) => Ok(Decoded::Image(tile)),
                    Some(RasterTile::Elevation(dem)) => Ok(Decoded::Elevation(dem)),
                    None => Err(undecoded()),
                },
                (Ok(bytes), None) if kind == Kind::Trees => {
                    alone(&bytes).map(Decoded::Trees).ok_or_else(undecoded)
                }
                (Ok(bytes), None) => match schema.drawing(&bytes, &language) {
                    Some(drawing) => {
                        platform.pause().await;
                        let footprints =
                            buildings.then(|| Arc::new(schema.footprints(id, &bytes, 0.0)));
                        let trees = if buildings && planted {
                            schema.trees(id, &bytes)
                        } else {
                            Vec::new()
                        };
                        Ok(Decoded::Vector(VectorTile {
                            drawing: Arc::new(drawing),
                            footprints,
                            trees: Arc::new(trees),
                        }))
                    }
                    None => Err(undecoded()),
                },
            };
            Arrived {
                kind,
                id,
                tile,
                sources,
            }
        };
        self.fetching.spawn_or(fetched, failed);
        true
    }

    /// The address of the tiles of a server. Where only a description tells it, it is asked for
    /// first, and the tiles once it came.
    fn address<'a>(&'a mut self, kind: Kind, server: &'a TileServer, now: f64) -> Option<&'a str> {
        if kind != Kind::Vector || server.names_tiles() {
            return Some(&server.url);
        }
        let description = &mut self.described;
        if description.tiles.is_none()
            && !description.asking.is_busy()
            && description.retry.at <= now
        {
            let fetching = self.platform.fetch(server.url.clone());
            description
                .asking
                .spawn(async move { described(&fetching.await.ok()?) });
        }
        description.tiles.as_deref()
    }

    /// A frame when the next tile that failed is asked for again, or the description of the tiles
    fn retry_later(&self, now: f64) {
        let described = Some(self.described.retry.at).filter(|at| *at > now);
        if let Some(at) = self
            .failed
            .values()
            .map(|retry| retry.at)
            .chain(described)
            .min_by(f64::total_cmp)
        {
            self.platform
                .wake(std::time::Duration::from_secs_f64((at - now).max(0.1)));
        }
    }
}

/// The height at a place of the world on the surface of the terrains by the tile they cover,
/// the sharpest first, among the zooms of `zooms`, a bit each: as their triangles go, as the
/// land is drawn
fn surface(
    terrains: &HashMap<TileId, Arc<TileTerrain>>,
    zooms: u32,
    world: [f64; 2],
) -> Option<f32> {
    if terrains.is_empty() {
        return None;
    }
    // Across the antimeridian, on the world's square
    let world = [world[0].rem_euclid(1.0), world[1]];
    (0..=31u8)
        .rev()
        .filter(|z| zooms & 1 << z != 0)
        .find_map(|z| {
            let n = f64::from(1u32 << z);
            let last = (1u32 << z) - 1;
            let index = |v: f64| ((v * n).floor().max(0.0) as u32).min(last);
            let terrain = terrains.get(&TileId {
                z,
                x: index(world[0]),
                y: index(world[1]),
            })?;
            let TileId { z, x, y } = terrain.id;
            let n = f64::from(1u32 << z);
            let (u, v) = (world[0] * n - f64::from(x), world[1] * n - f64::from(y));
            Some(terrain.height_at_uv(u as f32, v as f32))
        })
}

/// The tile of a lower zoom that holds a tile; itself at its zoom or higher
/// The zooms of a server's buildings, up to its last
fn building_zooms(server: &TileServer) -> BuildingZooms {
    let zooms = server.schema.building_zooms();
    BuildingZooms {
        all: zooms.all.min(server.max_zoom),
        tall: zooms.tall.min(server.max_zoom),
    }
}

/// The tiles of a zoom that a tile holds
fn descendants(id: TileId, z: u8) -> impl Iterator<Item = TileId> {
    let down = z.saturating_sub(id.z);
    let side = 1u32 << down;
    (0..side * side).map(move |i| TileId {
        z: id.z + down,
        x: (id.x << down) + i % side,
        y: (id.y << down) + i / side,
    })
}

/// Whether two tiles cover some of the same land: one holds the other
fn overlap(a: TileId, b: TileId) -> bool {
    let (top, low) = if a.z <= b.z { (a, b) } else { (b, a) };
    ancestor(low, top.z) == top
}

fn ancestor(id: TileId, z: u8) -> TileId {
    let up = id.z.saturating_sub(z);
    TileId {
        z: id.z - up,
        x: id.x >> up,
        y: id.y >> up,
    }
}

/// The vector tile a part of the map is painted from: its own, or the last zoom's that holds it
fn source(id: TileId, server: &TileServer) -> TileId {
    ancestor(id, server.max_zoom)
}

/// Forgets the tiles used the longest ago, down to `kept`
fn forget<K: Copy + Eq + std::hash::Hash, T>(
    tiles: &mut HashMap<K, (T, u64)>,
    kept: usize,
    frame: u64,
) {
    if tiles.len() <= kept {
        return;
    }
    let mut by_use: Vec<(u64, K)> = tiles
        .iter()
        .filter(|(_, (_, used))| *used < frame)
        .map(|(id, (_, used))| (*used, *id))
        .collect();
    by_use.sort_unstable_by_key(|(used, _)| *used);
    for (_, id) in by_use.into_iter().take(tiles.len() - kept) {
        tiles.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::testing::Still;

    #[test]
    fn a_tile_is_within_itself_and_the_tiles_it_is_made_of() {
        let above = TileId { z: 3, x: 5, y: 2 };
        assert!(within(above, above));
        assert!(within(TileId { z: 5, x: 21, y: 11 }, above));
        assert!(!within(TileId { z: 5, x: 24, y: 11 }, above));
        assert!(!within(TileId { z: 2, x: 2, y: 1 }, above));
    }

    #[test]
    fn the_tiles_used_the_longest_ago_are_forgotten() {
        let id = |x: u32| TileId { z: 10, x, y: 0 };
        let mut tiles: HashMap<TileId, ((), u64)> =
            (0..10).map(|x| (id(x), ((), u64::from(x)))).collect();
        forget(&mut tiles, 4, 10);
        assert_eq!(tiles.len(), 4);
        assert!((6..10).all(|x| tiles.contains_key(&id(x))));
        forget(&mut tiles, 8, 10);
        assert_eq!(tiles.len(), 4);
    }

    #[test]
    fn the_tiles_drawn_now_are_kept_past_the_limit() {
        let id = |x: u32| TileId { z: 10, x, y: 0 };
        let mut tiles: HashMap<TileId, ((), u64)> = (0..10)
            .map(|x| (id(x), ((), if x < 6 { 7 } else { 3 })))
            .collect();
        forget(&mut tiles, 4, 7);
        assert_eq!(tiles.len(), 6);
        assert!((0..6).all(|x| tiles.contains_key(&id(x))));
    }

    #[test]
    fn a_tile_the_server_has_not_is_asked_for_as_its_nearest_ancestor() {
        let mut store = Store::new(Still::platform());
        let id = TileId {
            z: 19,
            x: 270000,
            y: 180000,
        };
        assert_eq!(store.nearest_had(Kind::Imagery, id), id);
        store.missing.insert((Kind::Imagery, id));
        store.missing.insert((Kind::Imagery, ancestor(id, 18)));
        assert_eq!(store.nearest_had(Kind::Imagery, id), ancestor(id, 17));
        // Another kind's missing tiles don't count
        assert_eq!(store.nearest_had(Kind::Elevation, id), id);
    }

    #[test]
    fn the_vector_tiles_are_asked_for_where_their_description_says() {
        let still = Still::shared();
        let mut store = Store::new(still.clone());
        let server = TileServer::new("https://t/planet", "");
        let id = TileId { z: 3, x: 2, y: 1 };
        let asked = || std::mem::take(&mut *still.asked.lock().unwrap());

        // One request for the description, none for a tile, and again a while after a failure
        store.request(Kind::Vector, id, &server, 0.0);
        store.request(Kind::Vector, id.parent().unwrap(), &server, 0.0);
        assert_eq!(asked(), ["https://t/planet"]);
        assert!(store.is_busy());
        still.run();
        store.receive(1.0, 1);
        assert!(!store.is_busy());
        store.request(Kind::Vector, id, &server, 1.0);
        assert!(asked().is_empty());
        still.woken.lock().unwrap().clear();
        store.retry_later(1.0);
        assert_eq!(still.woken.lock().unwrap().len(), 1);

        let json = br#"{"tiles": ["https://t/planet/v2/{z}/{x}/{y}.pbf"]}"#;
        let answer = ("https://t/planet".to_owned(), json.to_vec());
        still.answers.lock().unwrap().extend([answer]);
        store.request(Kind::Vector, id, &server, 10.0);
        assert_eq!(asked(), ["https://t/planet"]);
        still.run();
        store.receive(10.0, 2);
        store.request(Kind::Vector, id, &server, 10.0);
        assert_eq!(asked(), ["https://t/planet/v2/3/2/1.pbf"]);

        // Another server: its own description
        store.clear_vectors();
        store.request(
            Kind::Vector,
            id,
            &TileServer::new("https://u/map", ""),
            10.0,
        );
        assert_eq!(asked(), ["https://u/map"]);
    }

    #[test]
    fn a_tile_is_held_by_one_of_each_lower_zoom() {
        let id = TileId {
            z: 12,
            x: 2101,
            y: 1403,
        };
        assert_eq!(ancestor(id, 12), id);
        assert_eq!(ancestor(id, 15), id);
        assert_eq!(
            ancestor(id, 9),
            TileId {
                z: 9,
                x: 262,
                y: 175
            }
        );
    }

    #[test]
    fn the_buildings_of_a_tile_give_way_to_those_of_its_children_once_they_are_all_built() {
        let mut store = Store::new(Still::platform());
        let parent = TileId {
            z: 15,
            x: 16912,
            y: 11774,
        };
        let children: Vec<TileId> = descendants(parent, 16).collect();
        assert_eq!(children.len(), 4);
        assert!(children.iter().all(|child| overlap(*child, parent)));
        let built = |risen: f32| Built {
            made: Made {
                lowest: 0.0,
                planted: true,
                tinted: false,
            },
            buildings: Arc::new(Buildings::default()),
            risen,
            used: 0,
        };
        let standing = |store: &Store| {
            let mut ids: Vec<TileId> = store
                .buildings
                .iter()
                .filter(|(_, b)| store.standing().any(|s| std::ptr::eq(s, *b)))
                .map(|(id, _)| *id)
                .collect();
            ids.sort_by_key(|id| (id.z, id.x, id.y));
            ids
        };
        // The parent stands; its children are wanted in its place, three of them built: the
        // parent still stands, alone
        store.buildings.insert(parent, built(1.0));
        store.wanted = children.iter().copied().collect();
        for child in &children[..3] {
            store.buildings.insert(*child, built(1.0));
        }
        assert_eq!(standing(&store), vec![parent]);
        // The fourth built: the children stand, the parent no longer
        store.buildings.insert(children[3], built(1.0));
        let mut all = children.clone();
        all.sort_by_key(|id| (id.z, id.x, id.y));
        assert_eq!(standing(&store), all);
        // And back: the parent wanted, built again, in place of its children
        store.wanted = [parent].into();
        assert_eq!(standing(&store), vec![parent]);
        store.buildings.remove(&parent);
        assert_eq!(standing(&store), all);
    }

    #[test]
    fn the_land_takes_the_elevation_tile_with_a_pixel_a_cell_or_the_nearest_above() {
        let store = Store::new(Still::platform());
        let server = TileServer {
            tile_size: 256,
            max_zoom: 15,
            ..TileServer::new("", "")
        };
        let id = TileId {
            z: 16,
            x: 33000,
            y: 22000,
        };
        // 256 pixels for 32 cells: three zooms up
        let Heights::Want(dem) = store.heights(id, Some(&server), 32) else {
            panic!("no heights yet");
        };
        assert_eq!(dem, ancestor(id, 13));
        // Past the server's last zoom: its last
        let deep = TileId {
            z: 20,
            x: 33000 << 4,
            y: 22000 << 4,
        };
        let Heights::Want(dem) = store.heights(deep, Some(&server), 32) else {
            panic!("no heights yet");
        };
        assert_eq!(dem.z, 15);
        // Without elevation: at sea level at once
        // 256 pixels for 64 cells, as tiles of 256 pixels have: two zooms up
        let Heights::Want(dem) = store.heights(id, Some(&server), cells_for(256)) else {
            panic!("no heights yet");
        };
        assert_eq!(dem, ancestor(id, 14));
        assert!(matches!(store.heights(id, None, 32), Heights::Ready(None)));
    }

    #[test]
    fn a_part_of_the_map_drawn_from_an_ancestor_is_painted_at_its_own_zoom() {
        let mut store = Store::new(Still::platform());
        let server = TileServer {
            tile_size: 512,
            max_zoom: 14,
            ..TileServer::new("", "")
        };
        let sources = Sources {
            elevation: None,
            skin: Skin::Map(&server, Palette::Dark, 1.0),
        };
        let clip = TileId {
            z: 16,
            x: 33000,
            y: 22000,
        };
        // Only the vector tile two zooms above the clip's own source is there
        let loaded = ancestor(clip, 12);
        let vector = VectorTile {
            trees: Default::default(),
            drawing: Arc::new(Default::default()),
            footprints: None,
        };
        store.vectors.insert(loaded, (Arc::new(vector), 0));
        let piece = Piece {
            tile: ancestor(clip, 11),
            clip,
            copy: None,
        };
        let Some(Draped::Map(map)) = store.skin(piece, &sources, 1) else {
            panic!("no part of the map");
        };
        // The clip's own area at its zoom, from the sharpest vector tile there
        assert_eq!((map.id, map.source), (clip, loaded));
        // Once its own vector tile comes, painted from it
        let own = ancestor(clip, 14);
        let vector = VectorTile {
            trees: Default::default(),
            drawing: Arc::new(Default::default()),
            footprints: None,
        };
        store.vectors.insert(own, (Arc::new(vector), 0));
        let Some(Draped::Map(map)) = store.skin(piece, &sources, 2) else {
            panic!("no part of the map");
        };
        assert_eq!(map.source, own);
    }

    #[test]
    fn a_vector_tile_is_forgotten_with_what_is_painted_from_it() {
        let mut store = Store::new(Still::platform());
        let server = TileServer {
            max_zoom: 14,
            ..TileServer::new("", "")
        };
        let sources = Sources {
            elevation: None,
            skin: Skin::Map(&server, Palette::Dark, 1.0),
        };
        let drawing = Arc::new(Drawing::default());
        // Seen long ago, far from the view
        for x in 0..3 * VECTORS_KEPT as u32 {
            let id = TileId { z: 14, x, y: 0 };
            let vector = VectorTile {
                trees: Default::default(),
                drawing: drawing.clone(),
                footprints: None,
            };
            store.vectors.insert(id, (Arc::new(vector), 0));
            let piece = Piece {
                tile: id,
                clip: id,
                copy: None,
            };
            store.skin(piece, &sources, 0);
        }
        store.begin(0.0);
        store.begin(0.1);
        let local = Local::at_world([0.5, 0.5]);
        let sight = Sight {
            camera: &OrbitCamera::top([0.0; 3], 1000.0),
            size: [400, 400],
            local: &local,
            reach: 10_000.0,
            globe: 0.0,
            world_copies: false,
        };
        store.land(&sight, &sources);
        assert_eq!(store.vectors.len(), VECTORS_KEPT);
        // One of ours, and one for each tile and each part painted from it
        assert_eq!(Arc::strong_count(&drawing), 1 + 2 * VECTORS_KEPT);
    }

    #[test]
    fn trees_are_read_once_a_view_shows_them() {
        let mut store = Store::new(Still::platform());
        let empty = || VectorTile {
            trees: Default::default(),
            drawing: Arc::new(Default::default()),
            footprints: None,
        };
        let id = TileId { z: 14, x: 1, y: 1 };
        store.vectors.insert(id, (Arc::new(empty()), 0));
        // Tiles without any stay as they are
        store.plant(&TileServer::open_free_map(), None);
        assert!(!store.planted && store.vectors.contains_key(&id));
        // Those read without their trees are asked for again, once
        let server = TileServer::mapbox_streets("token");
        store.plant(&server, None);
        assert!(store.planted && store.vectors.is_empty());
        store.vectors.insert(id, (Arc::new(empty()), 0));
        store.plant(&server, None);
        assert!(store.vectors.contains_key(&id));
        // Another server may have none
        store.clear_vectors();
        store.plant(&TileServer::open_free_map(), None);
        assert!(!store.planted);
        // Those of tiles of their own go with any map
        store.plant(&TileServer::open_free_map(), Some(&server));
        assert!(store.planted);
    }
}
