//! Trees on the ground: those placed on the map one by one, each where it is, and others sown in the woods, where nobody places them. All are copies of one shape,
//! in groves small enough for the renderer to leave out those the view doesn't see.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::geo::{mercator_inverse, Local, TileId};
use crate::math::{self, Vec3};
use crate::mesh::Mesh;
use crate::vector::mvt::{Kind, Tile};
use crate::vector::schema::TileSchema;
use crate::vector::style::Paint;

/// A tree, as the renderer reads an instance
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Tree {
    /// Its foot, in meters in the frame of its set
    pub foot: Vec3,
    /// Meters
    pub height: f32,
    pub radius: f32,
    /// A number of its own from 0 to 1, for its color and the way it is turned
    pub own: f32,
    /// 0 for a tree at its place; for one sown, from [`SOWN`] to 1, the first to leave out from
    /// afar the higher
    pub rank: f32,
    /// Its crown's color, in sRGB, from the imagery under it; its last value 0 where that isn't
    /// known
    pub color: [u8; 4],
    /// 1 for a conifer, a cone of needles; 0 for a round crown of leaves
    pub needles: f32,
}

/// The least rank of a tree sown
pub const SOWN: f32 = 0.1;

/// Trees near each other, by rank
#[derive(Debug, Clone, PartialEq)]
pub struct Grove {
    /// Theirs among the set's
    pub range: Range<u32>,
    pub middle: Vec3,
    /// The meters around the middle they are all in, whole
    pub radius: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Trees {
    pub list: Vec<Tree>,
    pub groves: Vec<Grove>,
}

/// A tree of a tile, or a place for one in a wood: from its north-west corner, in shares of its
/// width
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: [f32; 2],
    /// Its own, the same on every zoom
    seed: u32,
    sown: bool,
    /// Whether the tiles tell it is a conifer; none of those sown in the woods is, unknown there
    needles: bool,
}

/// The kinds of conifers, for the trees whose leaves aren't told
const CONIFERS: [&str; 13] = [
    "cedar", "cypress", "fir", "hemlock", "juniper", "larch", "pine", "redwood", "sequoia",
    "spruce", "sugi", "thuja", "yew",
];

/// The meters between the trees of a wood
const WOOD: f64 = 8.0;
/// The meters around a tree where others crowd it, how many leave it round, and how many make it
/// as tall and narrow as in the middle of a wood
const CROWD: f64 = 12.0;
const CROWDED: (f32, f32) = (2.0, 5.0);
/// The meters around a road or a building where none is sown
const ROAD: f64 = 6.0;
/// About the meters across a grove
const GROVE: f64 = 160.0;
/// The zoom whose tiles the places in the woods are laid out over: the same on those it holds
const LAID: u8 = 14;
/// The meters of a cell of the mask of a tile's woods, about, and the most cells on a side
const CELL: f64 = 1.6;
const CELLS: f64 = 1024.0;

/// How much lighter than on the imagery the crowns are: their own shades, and those they cast on
/// each other, bring them back to it
const LIFT: f32 = 1.2;
/// The brightest value of the shade of a tree, dark whatever its color
const DARK: f32 = 72.0;
/// How much of what is brighter than that a wood without leaves loses: its trees are darker than
/// the ground seen between them
const PALE: f32 = 0.6;
/// How much a tree on bare earth looks like the leaves farther around it
const ALIKE: f32 = 0.7;
/// The meters of a cell of the leaves around the trees: they are looked for in two each way
const AROUND: f64 = 30.0;
const METERS_PER_DEGREE: f64 = 111_320.0;

/// A number from 0 to 1 that looks drawn at random, always the same for the same tree
fn scattered(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

/// The meters across a tile, at its middle
fn width(id: TileId) -> f64 {
    let n = f64::from(1u32 << id.z);
    let middle = (f64::from(id.y) + 0.5) / n;
    Local::at_world([0.5, middle]).meters() / n
}

/// The trees of a vector tile, then places for others in its woods, off its roads, waters and
/// buildings
pub fn places<S: TileSchema>(id: TileId, bytes: &[u8]) -> Vec<Place> {
    let Some(tile) = Tile::parse(bytes) else {
        return Vec::new();
    };
    let mut places = placed(&tile);
    let sown = sown::<S>(id, &tile);
    fill(id, &mut places, sown.into_iter());
    places
}

/// The trees of a tile of them alone; none if it isn't one
pub fn alone(bytes: &[u8]) -> Option<Vec<Place>> {
    Tile::parse(bytes).map(|tile| placed(&tile))
}

/// The trees of tiles of them alone that a tile holds, those of a zoom under its own or the one
/// it is in, and the places in that tile's woods where none of them stands
pub fn joined(id: TileId, alone: &[(TileId, Arc<Vec<Place>>)], places: &[Place]) -> Vec<Place> {
    let mut joined = Vec::new();
    for (of, trees) in alone {
        // From the corner of its own tile to this one's, in shares of this one's width
        let wide = 2f64.powi(i32::from(id.z) - i32::from(of.z));
        let from =
            [(of.x, id.x), (of.y, id.y)].map(|(of, id)| f64::from(of) * wide - f64::from(id));
        let inside = trees.iter().map(|place| Place {
            at: [0, 1].map(|k| (from[k] + f64::from(place.at[k]) * wide) as f32),
            ..*place
        });
        joined.extend(inside.filter(|place| place.at.iter().all(|v| (0.0..1.0).contains(v))));
    }
    fill(id, &mut joined, places.iter().copied());
    joined
}

/// Adds the places in the woods where no tree stands
fn fill(id: TileId, trees: &mut Vec<Place>, places: impl Iterator<Item = Place>) {
    let rows = rows(id);
    let cell = |at: [f32; 2]| at.map(|v| (v * rows as f32) as u32);
    let taken: HashSet<[u32; 2]> = trees.iter().map(|place| cell(place.at)).collect();
    trees.extend(places.filter(|place| place.sown && !taken.contains(&cell(place.at))));
}

/// The trees at their places: the points of the layer `tree`, those of the tile's margin left to
/// the next tile
fn placed(tile: &Tile) -> Vec<Place> {
    let Some(layer) = tile.layer("tree") else {
        return Vec::new();
    };
    let scale = 1.0 / layer.extent as f32;
    let (leaves, species) = (layer.key("leaf_type"), layer.key("type"));
    let points = layer
        .features
        .iter()
        .filter(|feature| feature.kind == Kind::Point)
        .flat_map(|feature| {
            let points = feature.paths().into_iter().flatten();
            let needles = match feature.text(layer, leaves) {
                Some(leaves) => leaves == "needleleaved",
                None => (feature.text(layer, species)).is_some_and(|of| CONIFERS.contains(&of)),
            };
            points.map(move |p| (feature.id, [p[0] * scale, p[1] * scale], needles))
        });
    points
        .filter(|(_, at, _)| at.iter().all(|v| (0.0..1.0).contains(v)))
        .enumerate()
        .map(|(k, (id, at, needles))| Place {
            at,
            seed: if id == 0 {
                k as u32
            } else {
                (id ^ (id >> 32)) as u32
            },
            sown: false,
            needles,
        })
        .collect()
}

/// The places on a side of a tile, those of the tile over it on the zoom they are laid out on
/// shared among the tiles it holds
fn rows(id: TileId) -> u32 {
    let down = id.z.saturating_sub(LAID);
    let over = TileId {
        z: id.z - down,
        x: id.x >> down,
        y: id.y >> down,
    };
    let shared = f64::from(1u32 << down);
    // Whole on every zoom down to the sixteenth, so that they are the same places
    let sixteenth = (width(over) / 4.0 / WOOD).round().max(1.0);
    (sixteenth * 4.0 / shared).round().max(1.0) as u32
}

fn sown<S: TileSchema>(id: TileId, tile: &Tile) -> Vec<Place> {
    let across = width(id);
    let side = (across / CELL).clamp(1.0, CELLS) as usize;
    let mut mask = Mask::new(side);
    let mut woods = false;
    // The woods first, then what is cut out of them
    for cut in [false, true] {
        if cut && !woods {
            return Vec::new();
        }
        for layer in &tile.layers {
            if !S::role(layer.name).painted {
                continue;
            }
            let keys = S::keys(layer);
            let scale = side as f32 / layer.extent as f32;
            for feature in &layer.features {
                let paint = S::paint(layer, &keys, feature);
                let wood = paint == Some(Paint::Wood) && S::wooded(layer, &keys, feature);
                let cuts = matches!(
                    paint,
                    Some(
                        Paint::Water
                            | Paint::River
                            | Paint::Building
                            | Paint::Path
                            | Paint::Track
                            | Paint::Service
                            | Paint::Minor
                            | Paint::Major
                            | Paint::Motorway
                            | Paint::Rail
                    )
                );
                let wanted = if cut { cuts } else { wood };
                if !wanted {
                    continue;
                }
                woods |= wood;
                let paths: Vec<Vec<[f32; 2]>> = feature
                    .paths()
                    .into_iter()
                    .map(|path| path.iter().map(|p| [p[0] * scale, p[1] * scale]).collect())
                    .collect();
                if feature.kind == Kind::Polygon {
                    mask.fill(&paths, wood);
                } else {
                    let around = match paint {
                        Some(Paint::Path | Paint::Track) => ROAD * 0.5,
                        Some(Paint::Motorway) => ROAD * 2.0,
                        _ => ROAD,
                    };
                    let around = (around / across * side as f64) as f32;
                    paths.iter().for_each(|path| mask.stroke(path, around));
                }
            }
        }
    }
    let rows = rows(id);
    let mut places = Vec::new();
    for y in 0..rows {
        for x in 0..rows {
            // Of the place on the whole map: the same from a tile of another zoom
            let (east, south) = (id.x * rows + x, id.y * rows + y);
            let seed = east.wrapping_mul(0x9e37_79b1) ^ south.wrapping_mul(0x85eb_ca77);
            // Off the middle of its cell, as much as keeps two apart
            let off = |k: u32| 0.5 + (scattered(seed ^ k) - 0.5) * 0.8;
            let at = [
                (x as f32 + off(0x5555)) / rows as f32,
                (y as f32 + off(0xaaaa)) / rows as f32,
            ];
            if mask.at(at) {
                places.push(Place {
                    at,
                    seed,
                    sown: true,
                    needles: false,
                });
            }
        }
    }
    places
}

/// The cells of a tile where trees may be sown
struct Mask {
    side: usize,
    cells: Vec<bool>,
}

impl Mask {
    fn new(side: usize) -> Mask {
        Mask {
            side,
            cells: vec![false; side * side],
        }
    }

    /// The cell at a place, in shares of the tile's width
    fn at(&self, at: [f32; 2]) -> bool {
        let [x, y] = at.map(|v| ((v * self.side as f32) as usize).min(self.side - 1));
        self.cells[y * self.side + x]
    }

    /// Sets the cells whose middle is in a polygon, its holes left out
    fn fill(&mut self, rings: &[Vec<[f32; 2]>], to: bool) {
        let side = self.side;
        let mut crossed: Vec<Vec<f32>> = vec![Vec::new(); side];
        for ring in rings {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let (low, high) = if a[1] <= b[1] { (*a, b) } else { (b, *a) };
                let first = (low[1] - 0.5).ceil().max(0.0) as usize;
                let mut row = first;
                while row < side && (row as f32 + 0.5) < high[1] {
                    let t = (row as f32 + 0.5 - low[1]) / (high[1] - low[1]);
                    crossed[row].push(low[0] + (high[0] - low[0]) * t);
                    row += 1;
                }
            }
        }
        for (row, crossed) in crossed.iter_mut().enumerate() {
            crossed.sort_by(f32::total_cmp);
            for pair in crossed.as_chunks::<2>().0 {
                let cell = |x: f32| (x - 0.5).ceil().clamp(0.0, side as f32) as usize;
                self.cells[row * side + cell(pair[0])..row * side + cell(pair[1])].fill(to);
            }
        }
    }

    /// Clears the cells around a line
    fn stroke(&mut self, path: &[[f32; 2]], around: f32) {
        let side = self.side;
        for pair in path.windows(2) {
            let way = [pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]];
            let steps = (way[0].hypot(way[1]) / around.max(1.0)).ceil().max(1.0);
            for step in 0..=steps as u32 {
                let t = step as f32 / steps;
                let at = [pair[0][0] + way[0] * t, pair[0][1] + way[1] * t];
                let range = |v: f32| {
                    let clamp = |v: f32| v.clamp(0.0, side as f32) as usize;
                    clamp(v - around)..clamp(v + around + 1.0)
                };
                for y in range(at[1]) {
                    for x in range(at[0]) {
                        let far = (x as f32 + 0.5 - at[0]).hypot(y as f32 + 0.5 - at[1]);
                        if far <= around {
                            self.cells[y * side + x] = false;
                        }
                    }
                }
            }
        }
    }
}

/// How crowded each tree of a tile is by the others, from 0 for one alone or in a row to 1 in the
/// middle of a wood. By the tile's edges, those past them are guessed as many as on this side.
fn crowding(id: TileId, places: &[Place]) -> Vec<f32> {
    let reach = (CROWD / width(id)) as f32;
    let cell = |at: [f32; 2]| at.map(|v| (v / reach) as i32);
    let mut cells: HashMap<[i32; 2], Vec<[f32; 2]>> = HashMap::new();
    for place in places {
        cells.entry(cell(place.at)).or_default().push(place.at);
    }
    let crowded = |place: &Place| {
        let ([x, y], at) = (cell(place.at), place.at);
        let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| [x + i, y + j]));
        let near = around
            .filter_map(|cell| cells.get(&cell))
            .flatten()
            .filter(|other| (other[0] - at[0]).hypot(other[1] - at[1]) < reach)
            .count() as f32
            - 1.0;
        let inside = |v: f32| (0.5 + v.min(1.0 - v) / reach / 2.0).min(1.0);
        let near = near / (inside(at[0]) * inside(at[1]));
        let t = ((near - CROWDED.0) / (CROWDED.1 - CROWDED.0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    places.iter().map(crowded).collect()
}

/// The mean color of the imagery over a crown; its last value 0 where it isn't known
fn seen_color(
    color_at: &dyn Fn(f64, f64) -> Option<[u8; 3]>,
    (lat, lon): (f64, f64),
    radius: f32,
) -> [u8; 4] {
    // Half a crown away from its middle, in degrees
    let north = f64::from(radius) * 0.5 / METERS_PER_DEGREE;
    let east = north / lat.to_radians().cos().max(0.01);
    let around = [
        (0.0, 0.0),
        (north, 0.0),
        (-north, 0.0),
        (0.0, east),
        (0.0, -east),
    ];
    let seen: Vec<[u8; 3]> = around
        .iter()
        .filter_map(|(up, right)| color_at(lat + up, lon + right))
        .collect();
    mean(&seen).map_or([0; 4], |[r, g, b]| [r, g, b, 255.0].map(|v| v as u8))
}

fn mean(colors: &[[u8; 3]]) -> Option<[f32; 3]> {
    let count = colors.len() as f32;
    (!colors.is_empty())
        .then(|| [0, 1, 2].map(|k| colors.iter().map(|c| f32::from(c[k])).sum::<f32>() / count))
}

/// How much the color of a tree from the imagery may be one of leaves, from 0 to 1: dark, or in a
/// wood not brown nor pale, as where it was cut, and in a street green or yellow, not gray nor
/// blue, as a road, a roof or a car seen where a tree is told to be. Little by little in a wood,
/// where a tree unlike the next would show.
fn leafy(tree: &Tree) -> f32 {
    let [red, green, blue, known] = tree.color;
    let [r, g, b] = [red, green, blue].map(f32::from);
    let brightest = r.max(g).max(b);
    if known == 0 {
        0.0
    } else if tree.rank > 0.0 {
        let dark = 1.0 - smoothstep(DARK - 12.0, DARK + 12.0, brightest);
        // The greener, the lighter it may be: pale and gray, it is earth between the trees
        let pale = smoothstep(95.0, 145.0, g - 2.0 * (g - r).max(0.0));
        let green = smoothstep(-14.0, 2.0, g - r) * (1.0 - pale);
        dark.max(green)
    } else {
        let green = g < 190.0 && g > b * 1.08 && g > r * 0.92;
        f32::from(u8::from(brightest < DARK || green))
    }
}

/// The leaves around each place of a tile, in cells: the sum of their colors, by how much each is
/// one, the sum of that, and how many trees there are
struct Foliage {
    side: usize,
    cells: Vec<[f32; 5]>,
}

impl Foliage {
    /// In cells as wide as those meters, about
    fn new(id: TileId, trees: &[([f32; 2], Tree)], cell: f64) -> Foliage {
        let side = (width(id) / cell).ceil().clamp(1.0, 256.0) as usize;
        let mut cells = vec![[0.0; 5]; side * side];
        for (at, tree) in trees {
            let [x, y] = at.map(|v| ((v * side as f32) as usize).min(side - 1));
            let leafy = leafy(tree);
            let [r, g, b, _] = tree.color.map(|v| f32::from(v) * leafy);
            add(&mut cells[y * side + x], [r, g, b, leafy, 1.0], 1.0);
        }
        // Spread over the cells around, along one side then the other
        for step in [1, side] {
            let mut spread = vec![[0.0; 5]; cells.len()];
            for (at, sum) in spread.iter_mut().enumerate() {
                let along = (at / step % side) as i32;
                for (k, part) in (-2..=2).zip([1.0, 4.0, 6.0, 4.0, 1.0]) {
                    if (0..side as i32).contains(&(along + k)) {
                        let from = at as i32 + k * step as i32;
                        add(sum, cells[from as usize], part / 16.0);
                    }
                }
            }
            cells = spread;
        }
        Foliage { side, cells }
    }

    /// The mean color of the leaves around a place, and their share of the trees
    fn around(&self, at: [f32; 2]) -> Option<([f32; 3], f32)> {
        let last = self.side - 1;
        let [(x, right), (y, down)] = at.map(|v| {
            let v = (v * self.side as f32 - 0.5).clamp(0.0, last as f32);
            (v as usize, v.fract())
        });
        let mut sum = [0.0; 5];
        for (y, part) in [(y, 1.0 - down), ((y + 1).min(last), down)] {
            add(
                &mut sum,
                self.cells[y * self.side + x],
                part * (1.0 - right),
            );
            add(
                &mut sum,
                self.cells[y * self.side + (x + 1).min(last)],
                part * right,
            );
        }
        shared(sum)
    }

    /// Those of the whole tile
    fn whole(&self) -> Option<([f32; 3], f32)> {
        let mut sum = [0.0; 5];
        self.cells.iter().for_each(|&cell| add(&mut sum, cell, 1.0));
        shared(sum)
    }
}

fn add(sum: &mut [f32; 5], more: [f32; 5], part: f32) {
    (sum.iter_mut().zip(more)).for_each(|(sum, more)| *sum += more * part);
}

fn shared([r, g, b, leafy, trees]: [f32; 5]) -> Option<([f32; 3], f32)> {
    (leafy > 0.01).then(|| ([r, g, b].map(|v| v / leafy), leafy / trees))
}

/// From 0 up to `low` to 1 from `high` on
fn smoothstep(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mixed(from: [f32; 3], to: [f32; 3], share: f32) -> [f32; 3] {
    [0, 1, 2].map(|k: usize| from[k] + (to[k] - from[k]) * share)
}

/// A color a little lighter or darker, yellower or bluer, by the tree's own number: as it is in
/// the mean
fn varied(color: [f32; 3], own: f32) -> [f32; 3] {
    let light = 0.87 + 0.26 * (own * 7.13).fract();
    let (warm, cool) = ([1.05, 1.01, 0.95], [0.95, 0.99, 1.05]);
    [0, 1, 2].map(|k: usize| color[k] * light * (warm[k] + (cool[k] - warm[k]) * own))
}

/// Brings the colors of the trees of a tile together: each halfway to the mean of the leaves
/// around, those that don't look like leaves at it. As much lighter as the light of the scene and
/// its shadows darken them. A wood with few leaves around, in winter, is as it is seen, not as
/// pale as its ground; a tree of the streets takes those of the whole tile, or is unknown. All
/// of it little by little from a place to the next, for no line to show between them.
fn settle(id: TileId, trees: &mut [([f32; 2], Tree)]) {
    let foliage = Foliage::new(id, trees, AROUND);
    let farther = Foliage::new(id, trees, 2.0 * AROUND);
    let enough = |share: f32| smoothstep(0.02, 0.3, share);
    let tile = foliage.whole().filter(|(_, share)| *share >= 0.25);
    for (at, tree) in trees {
        let leafy = leafy(tree);
        let [r, g, b, known] = tree.color;
        let own = [r, g, b].map(f32::from);
        let around = foliage.around(*at);
        let color = if tree.rank > 0.0 && known > 0 {
            let brightest = own.into_iter().fold(1.0, f32::max);
            let over = (brightest - DARK).max(0.0) * (1.0 - leafy);
            let dimmed = own.map(|v| v * (1.0 - PALE * over / brightest));
            // Nor as red as the earth
            let [red, green, blue] = dimmed;
            let seen = mixed([red.min(green * 1.04), green, blue], dimmed, leafy);
            // Among trees with leaves, more like them than like the earth under it
            let seen = farther.around(*at).map_or(seen, |(mean, share)| {
                mixed(seen, mean, enough(share) * ALIKE * (1.0 - leafy))
            });
            around.map_or(seen, |(mean, share)| {
                mixed(seen, mean, enough(share) * (1.0 - 0.5 * leafy))
            })
        } else {
            let mean = match (around, tile) {
                (Some((mean, share)), Some((tile, _))) => Some(mixed(tile, mean, enough(share))),
                (around, tile) => around
                    .filter(|(_, share)| *share >= 0.25)
                    .or(tile)
                    .map(|of| of.0),
            };
            let Some(mean) = mean else {
                tree.color = [0; 4];
                continue;
            };
            mixed(mean, own, 0.5 * leafy)
        };
        // Needles are darker than the leaves around them
        let lift = LIFT * (1.0 - 0.2 * tree.needles);
        let [r, g, b] = varied(color, tree.own).map(|v| (v * lift).min(255.0) as u8);
        tree.color = [r, g, b, 255];
    }
}

impl Trees {
    /// The trees of a tile, in a frame, on the land, in its colors seen from above where they are
    /// known
    pub fn new(
        id: TileId,
        origin: &Local,
        places: &[Place],
        height_at: &dyn Fn(f64, f64) -> f32,
        color_at: &dyn Fn(f64, f64) -> Option<[u8; 3]>,
    ) -> Trees {
        let n = f64::from(1u32 << id.z);
        let side = (width(id) / GROVE).round().clamp(1.0, 16.0) as usize;
        let mut grown: Vec<([f32; 2], Tree)> = Vec::with_capacity(places.len());
        for (&place, crowded) in places.iter().zip(crowding(id, places)) {
            let Place {
                at,
                seed,
                sown,
                needles,
            } = place;
            let (lat, lon) = mercator_inverse(
                (f64::from(id.x) + f64::from(at[0])) / n,
                (f64::from(id.y) + f64::from(at[1])) / n,
            );
            let [east, north] = origin.to_local(lat, lon);
            let [own, tall, wide, rank] =
                [1, 2, 3, 4].map(|k: u32| scattered(seed ^ k.wrapping_mul(0x0101_4957)));
            // Alone, round, as wide as it is high allows; crowded, they grow up to the light, tall
            // and narrow, their crowns touching
            let mix = |alone: f32, among: f32| alone + (among - alone) * crowded;
            let (height, radius) = if needles {
                let height = mix(8.0 + 7.0 * tall, 13.0 + 9.0 * tall);
                (height, height * (0.18 + 0.06 * wide))
            } else {
                let round = mix(6.0 + 5.0 * tall, 12.0 + 8.0 * tall);
                let radius = mix(
                    round * (0.28 + 0.1 * wide),
                    WOOD as f32 * (0.44 + 0.18 * wide),
                );
                (round, radius)
            };
            let tree = Tree {
                foot: [east as f32, north as f32, height_at(lat, lon)],
                height,
                radius,
                own,
                rank: if sown {
                    SOWN + (1.0 - SOWN) * rank
                } else {
                    0.0
                },
                color: seen_color(color_at, (lat, lon), radius),
                needles: f32::from(u8::from(needles)),
            };
            grown.push((at, tree));
        }
        settle(id, &mut grown);
        let mut groves: Vec<Vec<Tree>> = vec![Vec::new(); side * side];
        for (at, tree) in grown {
            let grove = at.map(|v| ((v * side as f32) as usize).min(side - 1));
            groves[grove[1] * side + grove[0]].push(tree);
        }
        let mut trees = Trees::default();
        for mut grove in groves {
            if grove.is_empty() {
                continue;
            }
            grove.sort_by(|a, b| a.rank.total_cmp(&b.rank));
            let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for tree in &grove {
                for k in 0..3 {
                    let (under, over) = if k == 2 {
                        (0.0, tree.height)
                    } else {
                        (tree.radius, tree.radius)
                    };
                    low[k] = low[k].min(tree.foot[k] - under);
                    high[k] = high[k].max(tree.foot[k] + over);
                }
            }
            let first = trees.list.len() as u32;
            trees.list.extend(&grove);
            trees.groves.push(Grove {
                range: first..trees.list.len() as u32,
                middle: math::scale(math::add(low, high), 0.5),
                radius: math::length(math::sub(high, low)) / 2.0,
            });
        }
        trees
    }
}

/// How the trees fade away from the camera's target, for a camera that far from it: the meters
/// from which they get smaller and where none is left, the meters from which those of the woods
/// are fewer, and their size, from 0 to 1, as they turn into specks
pub fn fade(distance: f32) -> [f32; 4] {
    let end = (distance * 3.0).clamp(800.0, FARTHEST);
    let seen = 1.0 - ((distance - 1800.0) / 900.0).clamp(0.0, 1.0);
    [end * 0.75, end, (end * 0.3).max(distance), seen]
}

/// The meters from the camera's target past which there is no tree
pub const FARTHEST: f32 = 2500.0;
/// The share of the woods' trees left the farthest away
pub const FEWEST: f32 = 0.35;

/// A vertex of the shape of the trees: a height of 1 and a crown of radius 1
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TreeVertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// 1 on the trunk, 0 on the crown
    pub trunk: f32,
}

/// The shape of the trees, finer and finer: a round crown, a little uneven, on a trunk but for
/// the coarsest. Each is a range of the triangles' indices.
pub fn shapes() -> (Mesh<TreeVertex>, [Range<u32>; 3]) {
    let mut mesh = Mesh::default();
    let ranges = [0, 1, 2].map(|fineness| {
        let first = mesh.indices.len() as u32;
        if fineness > 0 {
            trunk(&mut mesh);
        }
        crown(&mut mesh, fineness);
        first..mesh.indices.len() as u32
    });
    (mesh, ranges)
}

fn trunk(mesh: &mut Mesh<TreeVertex>) {
    const SIDES: u32 = 5;
    let first = mesh.vertices.len() as u32;
    for side in 0..SIDES {
        let (s, c) = (side as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        for (z, radius) in [(-0.1, 0.1), (0.4, 0.06)] {
            mesh.vertices.push(TreeVertex {
                position: [c * radius, s * radius, z],
                normal: [c, s, 0.0],
                trunk: 1.0,
            });
        }
        let (a, b) = (first + side * 2, first + (side + 1) % SIDES * 2);
        mesh.indices.extend([a, b, b + 1, a, b + 1, a + 1]);
    }
}

fn crown(mesh: &mut Mesh<TreeVertex>, fineness: u32) {
    // An icosahedron, each of its triangles cut in four as many times
    let g = (1.0 + 5f32.sqrt()) / 2.0;
    let mut points: Vec<Vec3> = [
        [-1.0, g, 0.0],
        [1.0, g, 0.0],
        [-1.0, -g, 0.0],
        [1.0, -g, 0.0],
        [0.0, -1.0, g],
        [0.0, 1.0, g],
        [0.0, -1.0, -g],
        [0.0, 1.0, -g],
        [g, 0.0, -1.0],
        [g, 0.0, 1.0],
        [-g, 0.0, -1.0],
        [-g, 0.0, 1.0],
    ]
    .map(math::normalize)
    .to_vec();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..fineness {
        let mut middles = std::collections::HashMap::new();
        let mut finer = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces {
            let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(p, q)| {
                *middles.entry((p.min(q), p.max(q))).or_insert_with(|| {
                    points.push(math::normalize(math::add(points[p], points[q])));
                    points.len() - 1
                })
            });
            finer.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        faces = finer;
    }
    let first = mesh.vertices.len() as u32;
    mesh.vertices.extend(points.iter().map(|&[x, y, z]| {
        // Uneven, and wider low than high
        let uneven = 1.0
            + 0.09 * (3.1 * x + 1.3).sin() * (2.7 * y + 0.4).cos()
            + 0.07 * (4.3 * z + 2.0 * x).sin();
        let wide = uneven * (1.0 - 0.14 * z);
        TreeVertex {
            position: [x * wide, y * wide, 0.6 + 0.4 * z * uneven.min(1.0)],
            normal: [x, y, z],
            trunk: 0.0,
        }
    }));
    mesh.indices
        .extend(faces.iter().flatten().map(|&point| first + point as u32));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::schema::MapboxStreets;

    const TILE: TileId = TileId {
        z: 14,
        x: 8268,
        y: 5774,
    };

    fn origin() -> Local {
        let n = f64::from(1u32 << TILE.z);
        Local::at_world([(f64::from(TILE.x) + 0.5) / n, (f64::from(TILE.y) + 0.5) / n])
    }

    /// The bytes of a message's field: a number, or some bytes
    fn number(field: u8, value: u64) -> Vec<u8> {
        let mut bytes = vec![field << 3];
        varint(&mut bytes, value);
        bytes
    }

    fn message(field: u8, content: &[u8]) -> Vec<u8> {
        let mut bytes = vec![field << 3 | 2];
        varint(&mut bytes, content.len() as u64);
        bytes.extend(content);
        bytes
    }

    fn varint(bytes: &mut Vec<u8>, mut value: u64) {
        while value > 127 {
            bytes.push(value as u8 | 128);
            value >>= 7;
        }
        bytes.push(value as u8);
    }

    /// A tile with trees at some points of its grid of 4096, and a wood all over it
    fn tile(points: &[[i32; 2]], wood: bool) -> Vec<u8> {
        let packed = |values: &[u32]| {
            let mut bytes = Vec::new();
            values
                .iter()
                .for_each(|v| varint(&mut bytes, u64::from(*v)));
            message(4, &bytes)
        };
        let turned = |v: i32| ((v << 1) ^ (v >> 31)) as u32;
        let layer = |name: &str, content: Vec<u8>| {
            message(3, &[message(1, name.as_bytes()), content].concat())
        };
        let trees = points.iter().enumerate().flat_map(|(k, p)| {
            let at = packed(&[9, turned(p[0]), turned(p[1])]);
            message(2, &[number(1, k as u64 + 1), number(3, 1), at].concat())
        });
        let mut bytes = layer("tree", trees.collect());
        if wood {
            let to = turned(4096);
            let back = turned(-4096);
            let square = packed(&[9, 0, 0, 26, to, 0, 0, to, back, 0, 15]);
            let feature = message(2, &[message(2, &[0, 0]), number(3, 3), square].concat());
            let class = [message(3, b"class"), message(4, &message(1, b"wood"))].concat();
            bytes.extend(layer("landuse", [feature, class].concat()));
        }
        bytes
    }

    #[test]
    fn trees_stand_at_their_places() {
        // The last in the margin: the next tile's
        let bytes = tile(&[[2048, 2048], [100, 4000], [4100, 50]], false);
        let places = places::<MapboxStreets>(TILE, &bytes);
        let trees = Trees::new(TILE, &origin(), &places, &|_, _| 150.0, &|_, _| None);
        assert_eq!(trees.list.len(), 2);
        let near = |tree: &&Tree| tree.foot[0].hypot(tree.foot[1]) < 0.5;
        let middle = trees.list.iter().find(near).unwrap();
        assert_eq!((middle.foot[2], middle.rank), (150.0, 0.0));
        // Each in one grove, inside it
        let grown: usize = trees.groves.iter().map(|grove| grove.range.len()).sum();
        assert_eq!(grown, trees.list.len());
        for grove in &trees.groves {
            for tree in &trees.list[grove.range.start as usize..grove.range.end as usize] {
                assert!(math::length(math::sub(tree.foot, grove.middle)) <= grove.radius);
            }
        }
    }

    #[test]
    fn a_wood_is_sown_around_its_trees_the_same_on_every_zoom() {
        let bytes = tile(&[], true);
        let whole = places::<MapboxStreets>(TILE, &bytes);
        let rows = rows(TILE);
        assert!(whole.len() as u32 >= rows * rows * 99 / 100);
        // The one placed takes the place of the one sown there
        let at = whole[whole.len() / 2].at.map(|v| (v * 4096.0) as i32);
        let one = places::<MapboxStreets>(TILE, &tile(&[at], true));
        assert_eq!(one.len(), whole.len());
        // Those of a tile it holds are among its own
        let child = TileId {
            z: 16,
            x: TILE.x * 4 + 1,
            y: TILE.y * 4 + 2,
        };
        let seeds: HashSet<u32> = whole.iter().map(|place| place.seed).collect();
        let under = places::<MapboxStreets>(child, &bytes);
        let same = under.iter().filter(|p| seeds.contains(&p.seed)).count();
        assert!(under.len() > 1000, "{}", under.len());
        assert!(same * 100 > under.len() * 95, "{same} of {}", under.len());
        for grove in &Trees::new(TILE, &origin(), &whole, &|_, _| 0.0, &|_, _| None).groves {
            assert!(grove.radius < 160.0);
        }
    }

    #[test]
    fn crowded_trees_are_tall_and_narrow_and_no_two_alike() {
        let slim = |tree: &Tree| tree.height / tree.radius;
        let grown = |bytes: &[u8]| {
            let places = places::<MapboxStreets>(TILE, bytes);
            Trees::new(TILE, &origin(), &places, &|_, _| 0.0, &|_, _| {
                Some([60, 80, 50])
            })
            .list
        };
        // A row stays round: about three times as high as their radius
        let row = grown(&tile(&[[1000, 1000], [1030, 1000], [1060, 1000]], false));
        assert!(row.iter().all(|tree| slim(tree) < 3.7));
        // A wood, up to the edges of the tile
        let wood = grown(&tile(&[], true));
        let mean = |of: &dyn Fn(&Tree) -> f32| wood.iter().map(of).sum::<f32>() / wood.len() as f32;
        assert!(mean(&slim) > 3.5, "{}", mean(&slim));
        let round = wood.iter().filter(|tree| slim(tree) < 2.5).count();
        assert!(round * 50 < wood.len(), "{round} of {}", wood.len());
        // In the color they are seen in, in the mean
        for (k, seen) in [60.0, 80.0, 50.0].into_iter().enumerate() {
            let mean = mean(&|tree| f32::from(tree.color[k])) / LIFT;
            assert!((mean / seen - 1.0).abs() < 0.03, "{mean} for {seen}");
        }
        assert!(wood[0].color != wood[1].color && wood[0].height != wood[1].height);
    }

    #[test]
    fn conifers_are_told_by_their_leaves_or_their_kind() {
        use crate::vector::mvt::testing::{tile, Tag, Written};
        let tree = |x: i64, tags| Written {
            kind: 1,
            paths: vec![vec![[x, 2000]]],
            tags,
        };
        let bytes = tile(
            "tree",
            4096,
            &[
                tree(500, vec![("leaf_type", Tag::Text("needleleaved"))]),
                tree(1000, vec![("leaf_type", Tag::Text("broadleaved"))]),
                tree(1500, vec![("type", Tag::Text("spruce"))]),
                tree(2000, vec![("type", Tag::Text("oak"))]),
                tree(2500, vec![]),
            ],
        );
        let places = alone(&bytes).unwrap();
        let needles: Vec<bool> = places.iter().map(|place| place.needles).collect();
        assert_eq!(needles, [true, false, true, false, false]);
        let trees = Trees::new(TILE, &origin(), &places, &|_, _| 0.0, &|_, _| None);
        for tree in &trees.list {
            assert_eq!(tree.needles > 0.0, tree.height / tree.radius > 4.0);
        }
    }

    #[test]
    fn trees_of_their_own_tiles_join_the_woods() {
        let woods = places::<MapboxStreets>(TILE, &tile(&[[10, 10]], true));
        let own = Arc::new(alone(&tile(&[[1000, 1000], [3000, 3000]], false)).unwrap());
        // In place of those of the map's tile, and of those sown there
        let all = joined(TILE, &[(TILE, own.clone())], &woods);
        assert_eq!(all.iter().filter(|place| !place.sown).count(), 2);
        assert!((woods.len() - 1..=woods.len() + 1).contains(&all.len()));
        // A tile under theirs has the one it holds, at the same place
        let child = TileId {
            z: 15,
            x: TILE.x * 2 + 1,
            y: TILE.y * 2 + 1,
        };
        let under = joined(child, &[(TILE, own.clone())], &[]);
        assert_eq!(under.len(), 1);
        assert!((under[0].at[0] - 952.0 / 2048.0).abs() < 1e-3);
        assert_eq!(under[0].seed, own[1].seed);
        // And one over them has those of all the tiles it holds, each in its quarter
        let over = joined(TILE, &[(child, own.clone())], &[]);
        assert_eq!(over.len(), 2);
        assert!((over[0].at[0] - (0.5 + 1000.0 / 8192.0)).abs() < 1e-3);
    }

    #[test]
    fn a_wood_leaves_its_clearings_and_its_roads() {
        let square = |from: f32, to: f32| vec![[from, from], [to, from], [to, to], [from, to]];
        let mut mask = Mask::new(1024);
        mask.fill(&[square(100.0, 500.0), square(200.0, 300.0)], true);
        let at = |mask: &Mask, x: usize, y: usize| mask.cells[y * mask.side + x];
        assert!(at(&mask, 150, 150) && at(&mask, 499, 499) && at(&mask, 100, 100));
        assert!(!at(&mask, 250, 250) && !at(&mask, 500, 499) && !at(&mask, 50, 150));
        mask.stroke(&[[0.0, 400.0], [1023.0, 400.0]], 4.0);
        assert!(!at(&mask, 150, 402) && at(&mask, 150, 406));
    }

    #[test]
    fn trees_take_the_colors_of_the_imagery_under_them() {
        let at = [[1000, 1000], [1010, 1000], [1020, 1000], [3000, 3000]];
        let places = places::<MapboxStreets>(TILE, &tile(&at, false));
        // Two greens and a road in the north-west, only roads in the south-east
        let edge = |x: f64| (f64::from(TILE.x) + x / 4096.0) / 16384.0 * 360.0 - 180.0;
        let color = |_: f64, lon: f64| {
            Some(match lon {
                lon if lon < edge(1005.0) => [60, 90, 40],
                lon if lon < edge(1015.0) => [80, 110, 60],
                _ => [120, 120, 125],
            })
        };
        let trees = Trees::new(TILE, &origin(), &places, &|_, _| 0.0, &color);
        // Those on the roads as the leaves around, the one far from them as those of the tile
        assert_eq!(trees.list.len(), 4);
        for tree in &trees.list {
            assert!(tree.color[3] > 0 && leafy(tree) > 0.0, "{:?}", tree.color);
        }
        // Alike, not the same
        assert!(trees.list[0].color != trees.list[1].color);
    }

    #[test]
    fn no_line_shows_in_a_wood_that_gets_brown_little_by_little() {
        let places = places::<MapboxStreets>(TILE, &tile(&[], true));
        // From green in the west to a pale brown in the east
        let west = f64::from(TILE.x) / 16384.0 * 360.0 - 180.0;
        let color = |_: f64, lon: f64| {
            let share = ((lon - west) / 360.0 * 16384.0) as f32;
            Some(mixed([60.0, 85.0, 45.0], [170.0, 145.0, 110.0], share).map(|v| v as u8))
        };
        let trees = Trees::new(TILE, &origin(), &places, &|_, _| 0.0, &color);
        let wide = width(TILE) as f32;
        // The mean green of each band from the west, a hundredth of the tile wide
        let mut bands = [(0.0, 0.0); 100];
        for tree in &trees.list {
            let band = ((tree.foot[0] / wide + 0.5) * 100.0).clamp(0.0, 99.0) as usize;
            bands[band].0 += f32::from(tree.color[1]);
            bands[band].1 += 1.0;
        }
        let greens = bands.map(|(sum, count)| sum / count);
        for (at, pair) in greens.windows(2).enumerate() {
            assert!((pair[1] - pair[0]).abs() < 6.0, "{pair:?} at {at}");
        }
    }

    #[test]
    fn trees_on_a_strip_of_bare_earth_look_like_those_beside_it() {
        let places = places::<MapboxStreets>(TILE, &tile(&[], true));
        let west = f64::from(TILE.x) / 16384.0 * 360.0 - 180.0;
        let wide = width(TILE) as f32;
        // 25 meters of pale earth from north to south, in the middle of a dark wood
        let color = |_: f64, lon: f64| {
            let east = ((lon - west) / 360.0 * 16384.0 - 0.5) as f32 * wide;
            Some(match east.abs() < 12.5 {
                true => [165, 150, 135],
                false => [45, 60, 40],
            })
        };
        let trees = Trees::new(TILE, &origin(), &places, &|_, _| 0.0, &color);
        let green = |from: f32, to: f32| {
            let there = |tree: &&Tree| (from..to).contains(&tree.foot[0].abs());
            let greens = trees.list.iter().filter(there);
            let greens: Vec<f32> = greens.map(|tree| f32::from(tree.color[1])).collect();
            greens.iter().sum::<f32>() / greens.len() as f32
        };
        let (on, beside) = (green(0.0, 10.0), green(30.0, 80.0));
        assert!(on < beside * 1.2, "{on} by {beside}");
    }

    #[test]
    fn the_shapes_are_one_high_and_face_out() {
        let (mesh, ranges) = shapes();
        assert_eq!(ranges.clone().map(|range| range.len() / 3), [20, 90, 330]);
        for face in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[face[k] as usize]);
            let out = math::cross(
                math::sub(b.position, a.position),
                math::sub(c.position, a.position),
            );
            assert!(math::dot(out, a.normal) > 0.0);
        }
        let top = mesh
            .vertices
            .iter()
            .map(|v| v.position[2])
            .fold(0.0, f32::max);
        assert!((0.9..=1.01).contains(&top), "{top}");
    }
}
