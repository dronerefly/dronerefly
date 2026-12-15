//! Where the names of the map stand over the scene, kept steady as the view moves, and what
//! the renderer draws of them. Each frame, [`Labels::place`] gives the names of a view and
//! [`Labels::write`] their letters, which [`crate::Renderer::write`] takes. The scene has no
//! font: its host gives what lays the names out and writes them ([`Lettering`]).
//!
//! - a road's name stands only at anchors fixed along its road in its tile, a step apart, so
//!   that it stays on the land as the view pans, rather than sliding along the part of the road
//!   on the screen;
//! - each name fades in and out over a quarter of a second, so that one losing its room to
//!   another for a frame doesn't blink;
//! - a name is known from one frame to the next by its text, its kind and its place, within a
//!   cell of the grid around, so that it keeps its state when its tile gives way to another of
//!   another zoom;
//! - where names go is settled again only every few tenths of a second, each keeping its room
//!   in between, so that the names don't trade places frame after frame as the view moves; in
//!   between, only the names shown are placed again, where the view now has them: the others,
//!   thousands on a map seen from afar, cost nothing;
//! - among names of a kind, those shown are placed first, whatever their rank, so that they
//!   keep their room.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::camera::{Lens, OrbitCamera};
use crate::geo::{Local, TileId};
use crate::globe::Globe;
use crate::math::Vec3;
use crate::vector::drawing::{Label, LabelKind};
use crate::vector::style::Palette;

mod lettering;

pub use lettering::{points, Atlas, Lettering, Letters, NameVertex, Names, Page};

/// Points kept clear around a name of the map
const LABEL_ROOM: f32 = 6.0;
/// Points between a road's name and the same name again along it
const SAME_ROAD: f32 = 320.0;
/// The most a road may turn under a name within the height of a letter, as on web maps: more
/// and its letters would run into one another
const MAX_TURN: f32 = std::f32::consts::FRAC_PI_4;
/// The step between the anchors of a road's name along its road, in shares of its tile
const ANCHOR_STEP: f32 = 1.0 / 16.0;
/// Seconds a name takes to fade in or out
const FADE: f32 = 0.25;
/// The grid a name's place is known on from one frame to the next: the tiles of this zoom
const CELL_ZOOM: i32 = 18;
/// Placings a name is remembered after it was last among the map's
const FORGET: u64 = 6;
/// Seconds between two placings of the names: often enough to follow the view, seldom enough
/// for the names not to trade places as it moves
const PLACING: f64 = 0.3;
/// The names kept laid out: past it, all are laid out again
const LAID_KEPT: usize = 20_000;
/// The side of a cell of the grid the names' room is kept in, in points: about a name's width
const TAKEN_CELL: f32 = 96.0;
/// How much of a name the fog must leave for it to take its room
const SEEN_LEAST: f32 = 0.15;

/// The view the names stand on
pub struct Sight<'a> {
    /// Where the view's top-left corner is on its host's surface, in points: the letters are
    /// drawn on the pixels of the surface
    pub origin: [f32; 2],
    /// The view's width and height, in points
    pub size: [f32; 2],
    /// Pixels per point: the names are laid out again when it changes
    pub scale: f32,
    pub camera: &'a OrbitCamera,
    /// The names stand on the globe as far as it is
    pub globe: &'a Globe,
    /// The height of the land at a place of the world's square, where it is known
    pub height_at: &'a dyn Fn([f64; 2]) -> Option<f32>,
    /// The two distances from the camera's target between which the names fade with the land
    pub fog: [f32; 2],
    /// The map's: the names are written in its colors
    pub palette: Palette,
}

/// A name to draw in this frame
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub kind: LabelKind,
    /// Its letters, each with its middle on the view, in points from its top-left corner, and
    /// its angle in radians; a name other than a road's in one piece
    pub letters: Vec<(String, [f32; 2], f32)>,
    /// From 0, gone, to 1, shown
    pub opacity: f32,
}

/// The names of a frame
#[derive(Debug, Default)]
pub struct Placed {
    /// In the order to draw them
    pub names: Vec<Written>,
    /// Whether to draw again: some are still fading, or wait to be placed
    pub again: bool,
}

/// A name as known from one frame to the next
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    kind: LabelKind,
    /// Its place's cell of the grid
    cell: [i64; 2],
}

#[derive(Debug, Clone, Copy)]
struct State {
    /// From 0, gone, to 1, shown
    opacity: f32,
    /// Whether it had its room in the last frame
    placed: bool,
    /// The last placing it was among the map's
    frame: u64,
}

impl State {
    /// A frame later: with its room or without, toward shown or gone; `stands` unless it is
    /// off the view, gone at once then, as nothing shows it fade. Gives whether it still fades.
    fn fade(&mut self, room: bool, stands: bool, step: f32) -> bool {
        self.placed = room;
        self.opacity = match (stands, room) {
            (false, _) => 0.0,
            (true, true) => (self.opacity + step).min(1.0),
            (true, false) => (self.opacity - step).max(0.0),
        };
        self.opacity > 0.0 && self.opacity < 1.0
    }
}

/// The names of the map between frames
#[derive(Debug)]
pub struct Labels {
    lettering: Rc<dyn Lettering>,
    /// Names this view among those its lettering writes for
    id: u64,
    states: HashMap<Key, State>,
    /// The names shown at the last placing, or still fading: all there is to draw until the
    /// next one
    shown: Vec<Shown>,
    /// The names laid out, by their kind and their text, for the pixels per point they were
    /// laid out for: a name is placed by its size, thousands of them at a time, but only now
    /// and then, and laying them out again each time would take most of it
    laid: Laid,
    scale: f32,
    /// How many times the names were placed
    frame: u64,
    /// When the last frame was drawn, in seconds
    time: Option<f64>,
    /// When the names were last placed, in seconds
    placed: Option<f64>,
}

type Laid = HashMap<LabelKind, HashMap<String, Rc<Letters>>>;

/// A name shown, with what tells where it stands in any frame
#[derive(Debug)]
struct Shown {
    key: Key,
    tile: TileId,
    label: Label,
    /// A road's name: the segment of its road it is on, and how far along it
    anchor: Option<(usize, f32)>,
}

/// A name as it would stand in this frame
struct Candidate<'a> {
    key: Key,
    tile: TileId,
    label: &'a Label,
    anchor: Option<(usize, f32)>,
    /// Whether it had its room in the last frame
    was: bool,
    stands: Standing,
}

/// Where a name stands on the view
struct Standing {
    /// Its letters, each with its middle and its angle; none where it can't stand, off the
    /// view or behind the camera
    letters: Option<Vec<(String, [f32; 2], f32)>>,
    covered: Option<Covered>,
    /// How much of it the fog leaves
    seen: f32,
    /// The point of the view it stands at, for the same name further along the road
    at: [f32; 2],
}

impl Standing {
    const NOWHERE: Standing = Standing {
        letters: None,
        covered: None,
        seen: 0.0,
        at: [0.0, 0.0],
    };
}

/// The view as the names are placed on it in a frame
struct Viewing<'a> {
    sight: &'a Sight<'a>,
    lettering: Rc<dyn Lettering>,
    id: u64,
    lens: Lens,
    laid: RefCell<Laid>,
}

/// A road on the view, for its name
struct Road {
    name: Rc<Letters>,
    /// The road point by point, on the land and on the view; none where it leaves the land or
    /// goes behind the camera
    places: Vec<Option<Vec3>>,
    points: Vec<Option<[f32; 2]>>,
}

impl Viewing<'_> {
    /// How much of a place the fog leaves
    fn seen(&self, place: Vec3) -> f32 {
        let middle = self.sight.camera.target;
        let fog = self.sight.fog;
        let away = (f64::from(place[0]) - middle[0]).hypot(f64::from(place[1]) - middle[1]) as f32;
        1.0 - ((away - fog[0]) / (fog[1] - fog[0]).max(1.0)).clamp(0.0, 1.0)
    }

    /// A name laid out, once
    fn laid(&self, label: &Label) -> Rc<Letters> {
        let mut laid = self.laid.borrow_mut();
        if let Some(letters) = laid.get(&label.kind).and_then(|of| of.get(&label.text)) {
            return letters.clone();
        }
        if laid.values().map(HashMap::len).sum::<usize>() >= LAID_KEPT {
            laid.clear();
        }
        let letters = Rc::new(self.lettering.measure(
            self.id,
            self.sight.scale,
            &label.text,
            label.kind,
        ));
        laid.entry(label.kind)
            .or_default()
            .insert(label.text.clone(), letters.clone());
        letters
    }

    fn project(&self, place: Vec3) -> Option<[f32; 2]> {
        self.sight
            .globe
            .project_through(self.sight.camera, &self.lens, place)
    }

    fn on_land(&self, tile: TileId, at: [f32; 2]) -> Option<Vec3> {
        on_land(&self.sight.globe.local, self.sight.height_at, tile, at)
    }

    /// Where a name other than a road's stands
    fn name(&self, tile: TileId, label: &Label) -> Standing {
        let place = self.on_land(tile, label.at);
        let at = place.and_then(|place| self.project(place));
        let covered = at.map(|at| Covered::new(vec![Bounds::around(at, self.laid(label).size)]));
        Standing {
            letters: at.map(|at| vec![(label.text.clone(), at, 0.0)]),
            covered,
            seen: place.map_or(0.0, |place| self.seen(place)),
            at: at.unwrap_or_default(),
        }
    }

    /// The road of a name on the view; none for a name without letters
    fn road(&self, tile: TileId, label: &Label) -> Option<Road> {
        let name = self.laid(label);
        if name.letters.is_empty() {
            return None;
        }
        let places: Vec<_> = label
            .path
            .iter()
            .map(|&point| self.on_land(tile, point))
            .collect();
        let points = places
            .iter()
            .map(|place| place.and_then(|place| self.project(place)))
            .collect();
        Some(Road {
            name,
            places,
            points,
        })
    }

    /// Where the name of a road stands at one of its anchors: on a segment of the road, that
    /// far along it
    fn along(&self, road: &Road, (segment, share): (usize, f32)) -> Standing {
        let name = &road.name;
        let [width, height] = name.size;
        let placed = along(&road.points, segment, share).and_then(|(line, center)| {
            let placed = line.follow(center, &name.letters, width, height)?;
            Some((line.point(center), placed))
        });
        let seen = road
            .places
            .get(segment)
            .copied()
            .flatten()
            .map_or(0.0, |place| self.seen(place));
        let Some((at, placed)) = placed else {
            return Standing {
                seen,
                ..Standing::NOWHERE
            };
        };
        let letters: Vec<_> = placed
            .into_iter()
            .map(|(letter, at, angle)| (letter.to_string(), at, angle))
            .collect();
        let covered = Covered::new(
            letters
                .iter()
                .map(|(_, at, _)| Bounds::around(*at, [height, height]))
                .collect(),
        );
        Standing {
            letters: Some(letters),
            covered: Some(covered),
            seen,
            at,
        }
    }

    /// Where a name shown stands now
    fn shown(&self, shown: &Shown) -> Standing {
        match shown.anchor {
            None => self.name(shown.tile, &shown.label),
            Some(anchor) => match self.road(shown.tile, &shown.label) {
                Some(road) => self.along(&road, anchor),
                None => Standing::NOWHERE,
            },
        }
    }
}

impl Drop for Labels {
    fn drop(&mut self) {
        self.lettering.forget(self.id);
    }
}

impl Labels {
    /// The names of a view, written by what its host gives
    pub fn new(lettering: impl Lettering + 'static) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            lettering: Rc::new(lettering),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            states: HashMap::new(),
            shown: Vec::new(),
            laid: Laid::new(),
            scale: 0.0,
            frame: 0,
            time: None,
            placed: None,
        }
    }

    /// The names placed in a frame as the renderer draws them, on the view they were placed
    /// on: letter by letter, each turned around its middle, with the color of the land around
    /// it, so that it reads on roads and water alike
    pub fn write(&self, sight: &Sight, placed: &Placed) -> Names {
        let page = Page {
            origin: sight.origin,
            size: sight.size,
            scale: sight.scale,
            palette: sight.palette,
        };
        self.lettering.write(self.id, &page, &placed.names)
    }

    /// Where the names of the map stand in this frame, `now` in seconds, each over its place
    /// on the land: the ones that matter the most first, and none over another; the roads'
    /// last, each following its road letter by letter, again and again along a long one,
    /// where the road does not turn too sharply. They fade with the land toward the horizon.
    pub fn place(&mut self, sight: &Sight, labels: &[(TileId, Label)], now: f64) -> Placed {
        let elapsed = self
            .time
            .map_or(0.0, |time| (now - time) as f32)
            .clamp(0.0, 0.1);
        self.time = Some(now);
        let step = elapsed / FADE;
        if self.scale != sight.scale {
            self.scale = sight.scale;
            self.laid.clear();
        }
        self.lettering.begin(self.id, sight.palette);
        let viewing = Viewing {
            sight,
            lettering: self.lettering.clone(),
            id: self.id,
            lens: sight.camera.lens(sight.size),
            laid: RefCell::new(std::mem::take(&mut self.laid)),
        };
        let mut names = Vec::new();
        let mut write = |kind: LabelKind, stands: &Standing, opacity: f32| {
            if let (Some(letters), true) = (&stands.letters, opacity > 0.0) {
                names.push(Written {
                    kind,
                    letters: letters.clone(),
                    opacity,
                });
            }
        };
        if self.placed.is_some_and(|placed| now - placed < PLACING) {
            // Between two placings, each keeps where it stands, and no other comes
            for shown in &self.shown {
                let Some(state) = self.states.get_mut(&shown.key) else {
                    continue;
                };
                let stands = viewing.shown(shown);
                let room = stands.covered.is_some() && state.placed && stands.seen > 0.0;
                state.fade(room, stands.letters.is_some(), step);
                let opacity = state.opacity * stands.seen;
                write(shown.label.kind, &stands, opacity);
            }
            self.laid = viewing.laid.into_inner();
            // Drawn again until the names are placed for where the view stopped
            return Placed { names, again: true };
        }
        self.placed = Some(now);
        self.frame += 1;

        let mut order: Vec<&(TileId, Label)> = labels.iter().collect();
        order.sort_by_key(|(_, label)| (label.kind, label.rank));
        let mut candidates: Vec<Candidate> = Vec::new();
        for (tile, label) in order {
            if label.kind != LabelKind::Road {
                // In its own tile only: a tile's edge holds its neighbors' names too
                if !inside(label.at) {
                    continue;
                }
                let (key, was) = self.key(&label.text, label.kind, cell(*tile, label.at));
                candidates.push(Candidate {
                    was,
                    key,
                    tile: *tile,
                    label,
                    anchor: None,
                    stands: viewing.name(*tile, label),
                });
                continue;
            }
            let Some(road) = viewing.road(*tile, label) else {
                continue;
            };
            for (segment, share, point) in anchors(&label.path) {
                let (key, was) = self.key(&label.text, label.kind, cell(*tile, point));
                candidates.push(Candidate {
                    was,
                    key,
                    tile: *tile,
                    label,
                    anchor: Some((segment, share)),
                    stands: viewing.along(&road, (segment, share)),
                });
            }
        }

        // Those shown first among names of a kind
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by_key(|&index| {
            let candidate = &candidates[index];
            (candidate.label.kind, !candidate.was, candidate.label.rank)
        });
        let view = Bounds {
            min: [0.0, 0.0],
            max: sight.size,
        };
        let mut taken = Taken::new(sight.size);
        // Where each road's name already stands, by its text
        let mut roads: HashMap<&str, Vec<[f32; 2]>> = HashMap::new();
        let mut again = false;
        self.shown.clear();
        // A name once: tiles of two zooms over the same land both have it
        let mut done: HashSet<&Key> = HashSet::new();
        for index in order {
            let candidate = &candidates[index];
            if !done.insert(&candidate.key) {
                continue;
            }
            let stands = &candidate.stands;
            let road = candidate.label.kind == LabelKind::Road;
            let room = stands.covered.as_ref().is_some_and(|covered| {
                stands.seen >= SEEN_LEAST
                    && view.holds(&covered.around)
                    && !taken.meets(covered)
                    && !(road
                        && roads
                            .get(candidate.label.text.as_str())
                            .is_some_and(|others| {
                                others
                                    .iter()
                                    .any(|other| distance(*other, stands.at) < SAME_ROAD)
                            }))
            });
            if room {
                if let Some(covered) = &stands.covered {
                    taken.take(Covered::new(covered.boxes.clone()));
                }
                if road {
                    roads
                        .entry(candidate.label.text.as_str())
                        .or_default()
                        .push(stands.at);
                }
            }
            let frame = self.frame;
            let state = self.states.entry(candidate.key.clone()).or_insert(State {
                opacity: 0.0,
                placed: false,
                frame,
            });
            state.frame = frame;
            again |= state.fade(room, stands.letters.is_some(), step);
            if state.placed || state.opacity > 0.0 {
                self.shown.push(Shown {
                    key: candidate.key.clone(),
                    tile: candidate.tile,
                    label: candidate.label.clone(),
                    anchor: candidate.anchor,
                });
            }
            let opacity = state.opacity * stands.seen;
            write(candidate.label.kind, stands, opacity);
        }
        // The names no longer among the map's are forgotten after a while
        let frame = self.frame;
        self.states
            .retain(|_, state| frame.saturating_sub(state.frame) <= FORGET);
        self.laid = viewing.laid.into_inner();
        Placed { names, again }
    }

    /// The name known at the last placings with this text and kind, in its cell or one around
    /// it, not yet taken at this one; else a new one. A road's name in its own cell only: its
    /// anchors are a cell or so apart, and fixed in their tile. With whether it had its room in
    /// the last frame.
    fn key(&mut self, text: &str, kind: LabelKind, cell: [i64; 2]) -> (Key, bool) {
        let frame = self.frame;
        let around: &[i64] = if kind == LabelKind::Road {
            &[0]
        } else {
            &[0, -1, 1]
        };
        let mut key = Key {
            text: text.to_owned(),
            kind,
            cell,
        };
        for &dy in around {
            for &dx in around {
                key.cell = [cell[0] + dx, cell[1] + dy];
                if let Some(state) = self.states.get_mut(&key) {
                    if state.frame < frame {
                        // Taken at this placing
                        state.frame = frame;
                        return (key, state.placed);
                    }
                }
            }
        }
        key.cell = cell;
        let was = self.states.get(&key).is_some_and(|state| state.placed);
        (key, was)
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// The point a share of the way from `a` to `b`
fn lerp(a: [f32; 2], b: [f32; 2], share: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share]
}

/// Whether a point of a tile is in it, rather than in the edge it shares with its neighbors
fn inside(at: [f32; 2]) -> bool {
    (0.0..1.0).contains(&at[0]) && (0.0..1.0).contains(&at[1])
}

/// The cell of the grid a point of a tile is in
fn cell(tile: TileId, at: [f32; 2]) -> [i64; 2] {
    let scale = 2f64.powi(CELL_ZOOM - i32::from(tile.z));
    [
        ((f64::from(tile.x) + f64::from(at[0])) * scale).floor() as i64,
        ((f64::from(tile.y) + f64::from(at[1])) * scale).floor() as i64,
    ]
}

/// Where a road's name may stand along its line in its tile: a step
/// apart from half a step in, those in the tile only, from the middle of the line outward; a
/// line shorter than a step has one, at its middle. Each as the segment it is on, how far along
/// it, and the point.
fn anchors(path: &[[f32; 2]]) -> Vec<(usize, f32, [f32; 2])> {
    if path.len() < 2 {
        return Vec::new();
    }
    let lengths: Vec<f32> = path
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .collect();
    let total: f32 = lengths.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let mut distances: Vec<f32> = Vec::new();
    let mut at = ANCHOR_STEP / 2.0;
    while at < total {
        distances.push(at);
        at += ANCHOR_STEP;
    }
    if distances.is_empty() {
        distances.push(total / 2.0);
    }
    distances.sort_by(|a, b| (a - total / 2.0).abs().total_cmp(&(b - total / 2.0).abs()));
    distances
        .into_iter()
        .filter_map(|distance| {
            let mut start = 0.0;
            for (segment, &length) in lengths.iter().enumerate() {
                if distance <= start + length && length > 0.0 {
                    let share = (distance - start) / length;
                    let point = lerp(path[segment], path[segment + 1], share);
                    return inside(point).then_some((segment, share, point));
                }
                start += length;
            }
            None
        })
        .collect()
}

/// The part of the road on the view that holds a point of a segment, and how far along it the
/// point is; none where the segment isn't on the view
fn along(points: &[Option<[f32; 2]>], segment: usize, share: f32) -> Option<(Line, f32)> {
    let (a, b) = (
        points.get(segment)?.as_ref()?,
        points.get(segment + 1)?.as_ref()?,
    );
    let mut first = segment;
    while first > 0 && points[first - 1].is_some() {
        first -= 1;
    }
    let mut last = segment + 1;
    while last + 1 < points.len() && points[last + 1].is_some() {
        last += 1;
    }
    let run: Vec<[f32; 2]> = points[first..=last].iter().flatten().copied().collect();
    let before: f32 = run[..=segment - first]
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum();
    let center = before + distance(*a, *b) * share;
    Some((Line::new(run), center))
}

/// A box of the view, in points
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    min: [f32; 2],
    max: [f32; 2],
}

impl Bounds {
    /// A box of a size around its middle
    fn around(middle: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            min: [middle[0] - size[0] / 2.0, middle[1] - size[1] / 2.0],
            max: [middle[0] + size[0] / 2.0, middle[1] + size[1] / 2.0],
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    fn expand(self, by: f32) -> Self {
        Self {
            min: [self.min[0] - by, self.min[1] - by],
            max: [self.max[0] + by, self.max[1] + by],
        }
    }

    fn intersects(&self, other: &Self) -> bool {
        self.min[0] <= other.max[0]
            && other.min[0] <= self.max[0]
            && self.min[1] <= other.max[1]
            && other.min[1] <= self.max[1]
    }

    /// Whether the other box is all inside this one
    fn holds(&self, other: &Self) -> bool {
        self.min[0] <= other.min[0]
            && self.min[1] <= other.min[1]
            && other.max[0] <= self.max[0]
            && other.max[1] <= self.max[1]
    }
}

/// What a name covers on the view: a box per letter for a name that follows a road, and the
/// box around them all
struct Covered {
    around: Bounds,
    boxes: Vec<Bounds>,
}

impl Covered {
    fn new(boxes: Vec<Bounds>) -> Self {
        let around = boxes
            .iter()
            .copied()
            .reduce(Bounds::union)
            .unwrap_or(Bounds {
                min: [f32::INFINITY; 2],
                max: [f32::NEG_INFINITY; 2],
            });
        Self { around, boxes }
    }

    fn meets(&self, other: &Covered) -> bool {
        self.around.expand(LABEL_ROOM).intersects(&other.around)
            && self.boxes.iter().any(|mine| {
                let mine = mine.expand(LABEL_ROOM);
                other.boxes.iter().any(|theirs| mine.intersects(theirs))
            })
    }
}

/// The room the names placed so far have taken on the view, kept by the cells of a grid they
/// reach: a name is checked against those near it only, not against all of
/// them, thousands on a map seen from afar
struct Taken {
    columns: usize,
    rows: usize,
    /// The names that reach each cell, row by row
    cells: Vec<Vec<u32>>,
    names: Vec<Covered>,
}

impl Taken {
    /// Over a view of that size, in points
    fn new(size: [f32; 2]) -> Self {
        let count = |side: f32| (side / TAKEN_CELL).ceil().max(1.0) as usize;
        let (columns, rows) = (count(size[0]), count(size[1]));
        Self {
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
            names: Vec::new(),
        }
    }

    /// The cells a box reaches, those at the edges standing for what is past them
    fn reached(&self, bounds: &Bounds) -> impl Iterator<Item = usize> {
        let index =
            |at: f32, count: usize| ((at / TAKEN_CELL).floor().max(0.0) as usize).min(count - 1);
        let (left, right) = (
            index(bounds.min[0], self.columns),
            index(bounds.max[0], self.columns),
        );
        let (top, bottom) = (
            index(bounds.min[1], self.rows),
            index(bounds.max[1], self.rows),
        );
        let columns = self.columns;
        (top..=bottom).flat_map(move |row| (left..=right).map(move |column| row * columns + column))
    }

    /// Whether a name would stand in the room of one placed
    fn meets(&self, covered: &Covered) -> bool {
        self.reached(&covered.around.expand(LABEL_ROOM))
            .any(|cell| {
                self.cells[cell]
                    .iter()
                    .any(|&name| self.names[name as usize].meets(covered))
            })
    }

    fn take(&mut self, covered: Covered) {
        let name = self.names.len() as u32;
        for cell in self.reached(&covered.around) {
            self.cells[cell].push(name);
        }
        self.names.push(covered);
    }
}

/// Where a point of a tile, 0 to 1 from its north-west corner, is in the frame of the view: on
/// the land; none where its height isn't known
fn on_land(
    local: &Local,
    height_at: &dyn Fn([f64; 2]) -> Option<f32>,
    tile: TileId,
    at: [f32; 2],
) -> Option<Vec3> {
    let tiles = f64::from(1u32 << tile.z);
    let world = [
        (f64::from(tile.x) + f64::from(at[0])) / tiles,
        (f64::from(tile.y) + f64::from(at[1])) / tiles,
    ];
    let height = height_at(world)?;
    let [east, north] = local.from_world(local.nearest(world));
    Some([east as f32, north as f32, height])
}

/// A line of the view that a name follows, with how far along it each of its points is
struct Line {
    points: Vec<[f32; 2]>,
    along: Vec<f32>,
}

impl Line {
    fn new(mut points: Vec<[f32; 2]>) -> Self {
        points.dedup();
        let mut along = Vec::with_capacity(points.len());
        let mut length = 0.0;
        for (index, point) in points.iter().enumerate() {
            if index > 0 {
                length += distance(points[index - 1], *point);
            }
            along.push(length);
        }
        Self { points, along }
    }

    fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// The point that far along the line
    fn point(&self, at: f32) -> [f32; 2] {
        let next = self.along.partition_point(|&along| along < at).max(1);
        let Some(&to) = self.points.get(next) else {
            return self.points.last().copied().unwrap_or_default();
        };
        let (from, start) = (self.points[next - 1], self.along[next - 1]);
        lerp(
            from,
            to,
            ((at - start) / (self.along[next] - start)).clamp(0.0, 1.0),
        )
    }

    /// Whether the line turns too sharply for letters of that height between two distances
    /// along it: more than `MAX_TURN` in all within the height of a letter
    fn turns(&self, from: f32, to: f32, height: f32) -> bool {
        let angle = |a: [f32; 2], b: [f32; 2]| (b[1] - a[1]).atan2(b[0] - a[0]);
        // Each corner of the line there: where, and by how much it turns
        let corners: Vec<(f32, f32)> = (1..self.points.len().saturating_sub(1))
            .filter(|&index| self.along[index] > from && self.along[index] < to)
            .map(|index| {
                let turn = angle(self.points[index], self.points[index + 1])
                    - angle(self.points[index - 1], self.points[index]);
                let turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                (self.along[index], turn.abs())
            })
            .collect();
        corners.iter().enumerate().any(|(first, (start, _))| {
            let within: f32 = corners[first..]
                .iter()
                .take_while(|(at, _)| at - start <= height)
                .map(|(_, turn)| turn)
                .sum();
            within > MAX_TURN
        })
    }

    /// Each letter of a name written along the line around a distance along it: the letter,
    /// where its middle is and its angle. The name reads from left to right whichever way the
    /// line goes. None where the line turns too sharply under it.
    fn follow(
        &self,
        center: f32,
        letters: &[(char, f32, f32)],
        width: f32,
        height: f32,
    ) -> Option<Vec<(char, [f32; 2], f32)>> {
        let (from, to) = (center - width / 2.0, center + width / 2.0);
        if from < 0.0 || to > self.length() || self.turns(from, to, height) {
            return None;
        }
        // Written back along the line when the line goes to the left there
        let back = self.point(to)[0] < self.point(from)[0];
        let at = |inside: f32| if back { to - inside } else { from + inside };
        Some(
            letters
                .iter()
                .map(|&(letter, middle, advance)| {
                    // Its angle: the line's from one side of the letter to the other
                    let (left, right) = (
                        self.point(at(middle - advance / 2.0)),
                        self.point(at(middle + advance / 2.0)),
                    );
                    let angle = (right[1] - left[1]).atan2(right[0] - left[0]);
                    (letter, self.point(at(middle)), angle)
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes nothing, each letter as wide as the name is high
    #[derive(Debug)]
    struct Blank;

    impl Lettering for Blank {
        fn begin(&self, _: u64, _: Palette) {}

        fn measure(&self, _: u64, _: f32, text: &str, kind: LabelKind) -> Letters {
            let side = points(kind);
            let letters = text.chars().enumerate();
            Letters {
                size: [side * text.chars().count() as f32, side],
                letters: letters
                    .map(|(nth, letter)| (letter, side * (nth as f32 + 0.5), side))
                    .collect(),
            }
        }

        fn write(&self, _: u64, _: &Page, _: &[Written]) -> Names {
            Names::default()
        }

        fn forget(&self, _: u64) {}
    }

    /// Letters 10 wide, of a name 50 wide
    fn letters() -> Vec<(char, f32, f32)> {
        "abcde"
            .chars()
            .enumerate()
            .map(|(index, letter)| (letter, 5.0 + 10.0 * index as f32, 10.0))
            .collect()
    }

    #[test]
    fn a_name_follows_the_curve_of_its_road() {
        // A quarter of a circle of radius 100, turning from east to south (y down)
        let arc: Vec<[f32; 2]> = (0..=30)
            .map(|step| {
                let angle = step as f32 / 30.0 * std::f32::consts::FRAC_PI_2;
                [100.0 * angle.sin(), 100.0 - 100.0 * angle.cos()]
            })
            .collect();
        let line = Line::new(arc);
        let center = line.length() / 2.0;
        let placed = line.follow(center, &letters(), 50.0, 12.0).unwrap();
        assert_eq!(placed.len(), 5);
        // Each letter on the circle, and turned more than the one before
        for (_, at, _) in &placed {
            assert!((distance(*at, [0.0, 100.0]) - 100.0).abs() < 0.5);
        }
        assert!(placed.windows(2).all(|pair| pair[1].2 > pair[0].2));
        let middle = placed[2].2;
        assert!((middle - std::f32::consts::FRAC_PI_4).abs() < 0.05);
        // No room at the ends of the line
        assert!(line.follow(10.0, &letters(), 50.0, 12.0).is_none());
    }

    #[test]
    fn a_name_reads_from_left_to_right_and_not_around_a_sharp_corner() {
        let west = Line::new(vec![[200.0, 0.0], [0.0, 0.0]]);
        let placed = west.follow(100.0, &letters(), 50.0, 12.0).unwrap();
        assert!(placed.windows(2).all(|pair| pair[1].1[0] > pair[0].1[0]));
        assert!(placed.iter().all(|(_, _, angle)| angle.abs() < 1e-3));
        // A right angle under the name
        let corner = Line::new(vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]]);
        assert!(corner.follow(100.0, &letters(), 50.0, 12.0).is_none());
        assert!(corner.follow(40.0, &letters(), 50.0, 12.0).is_some());
    }

    #[test]
    fn a_roads_anchors_stand_a_step_apart_in_its_tile_from_its_middle_outward() {
        // Across the tile and past its east edge, by half a tile
        let path = [[0.25, 0.5], [1.5, 0.5]];
        let placed = anchors(&path);
        let xs: Vec<f32> = placed.iter().map(|(_, _, p)| p[0]).collect();
        // From a quarter of a tile in, a step apart, up to the edge
        assert!(xs.iter().all(|&x| (0.25..1.0).contains(&x)));
        assert_eq!(xs.len(), 12);
        let mut sorted = xs.clone();
        sorted.sort_by(f32::total_cmp);
        assert!((sorted[0] - (0.25 + ANCHOR_STEP / 2.0)).abs() < 1e-5);
        assert!(sorted
            .windows(2)
            .all(|w| (w[1] - w[0] - ANCHOR_STEP).abs() < 1e-5));
        // The nearest the middle of the line first, though out of the tile
        assert!(xs[0] > xs[xs.len() - 1]);
        // A short line: one, at its middle
        let short = anchors(&[[0.5, 0.5], [0.52, 0.5]]);
        assert_eq!(short.len(), 1);
        assert!((short[0].2[0] - 0.51).abs() < 1e-5);
        // The same anchors whatever the view: they are of the tile alone
        assert_eq!(anchors(&path), placed);
    }

    #[test]
    fn a_name_keeps_its_state_from_a_tile_to_another_of_another_zoom() {
        let mut labels = Labels::new(Blank);
        let tile = TileId {
            z: 14,
            x: 13000,
            y: 7000,
        };
        labels.frame = 1;
        let (key, was) = labels.key("Pingshan", LabelKind::Town, cell(tile, [0.5, 0.5]));
        assert!(!was);
        labels.states.insert(
            key.clone(),
            State {
                opacity: 1.0,
                placed: true,
                frame: 1,
            },
        );
        // The next placing, from the tile's parent, a little off: the same name, with its room
        labels.frame = 2;
        let parent = tile.parent().unwrap();
        let again = labels.key("Pingshan", LabelKind::Town, cell(parent, [0.2503, 0.2501]));
        assert_eq!(again, (key.clone(), true));
        // Another name in the same place is another
        let (other, was) = labels.key("Kuichong", LabelKind::Town, cell(tile, [0.5, 0.5]));
        assert_ne!(other, key);
        assert!(!was);
    }

    #[test]
    fn a_road_on_the_view_gives_how_far_along_it_a_point_is() {
        let points = [
            None,
            Some([0.0, 0.0]),
            Some([100.0, 0.0]),
            Some([100.0, 50.0]),
            None,
        ];
        let (line, center) = along(&points, 2, 0.5).unwrap();
        assert!((line.length() - 150.0).abs() < 1e-3);
        assert!((center - 125.0).abs() < 1e-3);
        assert!(along(&points, 3, 0.5).is_none());
        assert!(along(&points, 0, 0.5).is_none());
    }

    #[test]
    fn the_grid_finds_the_names_met_as_checking_them_all_does() {
        // Names of many sizes all over a view and past its edges, some along a slanted road
        let mut seed = 7u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let size = [900.0, 500.0];
        let mut taken = Taken::new(size);
        let mut all: Vec<Covered> = Vec::new();
        let (mut met, mut free) = (0, 0);
        for index in 0..3000 {
            let at = [random() * 1100.0 - 100.0, random() * 700.0 - 100.0];
            let boxes = if index % 3 == 0 {
                (0..8)
                    .map(|letter| {
                        let along = letter as f32 * 9.0;
                        Bounds::around([at[0] + along, at[1] + along * 0.6], [12.0, 12.0])
                    })
                    .collect()
            } else {
                vec![Bounds::around(
                    at,
                    [20.0 + random() * 160.0, 11.0 + random() * 6.0],
                )]
            };
            let covered = Covered::new(boxes);
            let expected = all.iter().any(|it| it.meets(&covered));
            assert_eq!(taken.meets(&covered), expected, "name {index}");
            if expected {
                met += 1;
            } else {
                free += 1;
                all.push(Covered::new(covered.boxes.clone()));
                taken.take(covered);
            }
        }
        // Both happen, many times
        assert!(met > 500 && free > 100, "{met} met, {free} free");
    }

    #[test]
    fn boxes_meet_within_the_room_kept_around_a_name() {
        let a = Covered::new(vec![Bounds::around([0.0, 0.0], [10.0, 10.0])]);
        let near = Covered::new(vec![Bounds::around([14.0, 0.0], [10.0, 10.0])]);
        let far = Covered::new(vec![Bounds::around([30.0, 0.0], [10.0, 10.0])]);
        assert!(a.meets(&near));
        assert!(!a.meets(&far));
        let view = Bounds {
            min: [0.0, 0.0],
            max: [100.0, 100.0],
        };
        assert!(view.holds(&Bounds::around([50.0, 50.0], [20.0, 20.0])));
        assert!(!view.holds(&a.around));
    }
}
