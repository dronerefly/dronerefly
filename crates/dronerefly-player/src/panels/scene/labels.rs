//! The names of the map over the scene, kept steady as the view moves, as MapLibre places its
//! symbols:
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
//!   between, only the names shown are drawn again, where the view now has them: the others,
//!   thousands on a map seen from afar, cost nothing;
//! - among names of a kind, those shown are placed first, whatever their rank, so that they
//!   keep their room.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dronerefly_scene::camera::Lens;
use dronerefly_scene::geo::{Local, TileId};
use dronerefly_scene::globe::Globe;
use dronerefly_scene::vector::drawing::{Label, LabelKind};
use dronerefly_scene::vector::style::Palette;
use dronerefly_scene::OrbitCamera;
use egui::{Align2, Color32, FontId, Pos2, Rect};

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
/// Seconds between two placings of the names, as MapLibre does
const PLACING: f64 = 0.3;
/// The names kept laid out: past it, all are laid out again
const LAID_KEPT: usize = 20_000;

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
#[derive(Debug, Default)]
pub(super) struct Labels {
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

/// A name as laid out
#[derive(Debug)]
struct Letters {
    size: egui::Vec2,
    /// Where the middle of each is in the name, and its width
    letters: Vec<(char, f32, f32)>,
}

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
    letters: Option<Vec<(String, Pos2, f32)>>,
    covered: Option<Covered>,
    /// How much of it the fog leaves
    seen: f32,
    /// The point of the view it stands at, for the same name further along the road
    at: Pos2,
}

/// The view the names stand on
struct Sight<'a> {
    painter: &'a egui::Painter,
    rect: Rect,
    camera: &'a OrbitCamera,
    lens: Lens,
    globe: &'a Globe,
    height_at: &'a dyn Fn([f64; 2]) -> Option<f32>,
    fog: [f32; 2],
    laid: RefCell<Laid>,
}

/// A road on the view, for its name
struct Road {
    name: Rc<Letters>,
    /// The road point by point, on the land and on the view; none where it leaves the land or
    /// goes behind the camera
    places: Vec<Option<dronerefly_scene::math::Vec3>>,
    points: Vec<Option<Pos2>>,
}

impl Sight<'_> {
    /// How much of a place the fog leaves
    fn seen(&self, place: dronerefly_scene::math::Vec3) -> f32 {
        let middle = self.camera.target;
        let away = (f64::from(place[0]) - middle[0]).hypot(f64::from(place[1]) - middle[1]) as f32;
        1.0 - ((away - self.fog[0]) / (self.fog[1] - self.fog[0]).max(1.0)).clamp(0.0, 1.0)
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
        let galley =
            self.painter
                .layout_no_wrap(label.text.clone(), font(label.kind), Color32::WHITE);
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
        let letters = Rc::new(Letters {
            size: galley.size(),
            letters,
        });
        laid.entry(label.kind)
            .or_default()
            .insert(label.text.clone(), letters.clone());
        letters
    }

    fn project(&self, place: dronerefly_scene::math::Vec3) -> Option<Pos2> {
        self.globe
            .project_through(self.camera, &self.lens, place)
            .map(|[x, y]| self.rect.min + egui::vec2(x, y))
    }

    /// Where a name other than a road's stands
    fn name(&self, tile: TileId, label: &Label) -> Standing {
        let place = on_land(&self.globe.local, self.height_at, tile, label.at);
        let at = place.and_then(|place| self.project(place));
        let covered =
            at.map(|at| Covered::new(vec![Rect::from_center_size(at, self.laid(label).size)]));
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
            .map(|&point| on_land(&self.globe.local, self.height_at, tile, point))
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
        let placed = along(&road.points, segment, share).and_then(|(line, center)| {
            let placed = line.follow(center, &name.letters, name.size.x, name.size.y)?;
            Some((line.point(center), placed))
        });
        let seen = road
            .places
            .get(segment)
            .copied()
            .flatten()
            .map_or(0.0, |place| self.seen(place));
        let (at, letters) = match placed {
            Some((at, placed)) => (
                at,
                Some(
                    placed
                        .into_iter()
                        .map(|(letter, at, angle)| (letter.to_string(), at, angle))
                        .collect::<Vec<_>>(),
                ),
            ),
            None => (Pos2::ZERO, None),
        };
        let covered = letters.as_ref().map(|letters| {
            Covered::new(
                letters
                    .iter()
                    .map(|(_, at, _)| Rect::from_center_size(*at, egui::Vec2::splat(name.size.y)))
                    .collect(),
            )
        });
        Standing {
            letters,
            covered,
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
                None => Standing {
                    letters: None,
                    covered: None,
                    seen: 0.0,
                    at: Pos2::ZERO,
                },
            },
        }
    }
}

impl Labels {
    /// Draws the names of the map, each over its place on the land: the ones that matter the
    /// most first, and none over another; the roads' last, each following its road letter by
    /// letter, again and again along a long one, where the road does not turn too sharply.
    /// They fade with the land toward the horizon, between the two distances of `fog` from the
    /// camera's target, on the globe as far as `globe` is. Each stands on the land at the
    /// height `height_at` gives for its place of the world's square, where it is known. Gives whether to draw again: some are still fading, or wait to be placed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        camera: &OrbitCamera,
        globe: &Globe,
        height_at: &dyn Fn([f64; 2]) -> Option<f32>,
        fog: [f32; 2],
        palette: Palette,
        labels: &[(TileId, Label)],
        now: f64,
    ) -> bool {
        let elapsed = self
            .time
            .map_or(0.0, |time| (now - time) as f32)
            .clamp(0.0, 0.1);
        self.time = Some(now);
        let step = elapsed / FADE;
        let scale = painter.ctx().pixels_per_point();
        if self.scale != scale {
            self.scale = scale;
            self.laid.clear();
        }
        let sight = Sight {
            painter,
            rect,
            camera,
            lens: camera.lens([rect.width(), rect.height()]),
            globe,
            height_at,
            fog,
            laid: RefCell::new(std::mem::take(&mut self.laid)),
        };
        if self.placed.is_some_and(|placed| now - placed < PLACING) {
            // Between two placings, each keeps where it stands, and no other comes
            for shown in &self.shown {
                let Some(state) = self.states.get_mut(&shown.key) else {
                    continue;
                };
                let stands = sight.shown(shown);
                let room = stands.covered.is_some() && state.placed && stands.seen > 0.0;
                state.fade(room, stands.letters.is_some(), step);
                let opacity = state.opacity * stands.seen;
                if let (Some(letters), true) = (&stands.letters, opacity > 0.0) {
                    write(painter, palette, &shown.label, letters, opacity);
                }
            }
            self.laid = sight.laid.into_inner();
            // Drawn again until the names are placed for where the view stopped
            return true;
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
                    stands: sight.name(*tile, label),
                });
                continue;
            }
            let Some(road) = sight.road(*tile, label) else {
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
                    stands: sight.along(&road, (segment, share)),
                });
            }
        }

        // Those shown first among names of a kind
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by_key(|&index| {
            let candidate = &candidates[index];
            (candidate.label.kind, !candidate.was, candidate.label.rank)
        });
        let mut taken: Vec<Covered> = Vec::new();
        let mut roads: Vec<(&str, Pos2)> = Vec::new();
        let mut fading = false;
        self.shown.clear();
        // A name once: tiles of two zooms over the same land both have it
        let mut done: std::collections::HashSet<&Key> = std::collections::HashSet::new();
        for index in order {
            let candidate = &candidates[index];
            if !done.insert(&candidate.key) {
                continue;
            }
            let stands = &candidate.stands;
            let room = stands.covered.as_ref().is_some_and(|covered| {
                stands.seen >= 0.15
                    && rect.contains_rect(covered.around)
                    && !taken.iter().any(|it| it.meets(covered))
                    && !(candidate.label.kind == LabelKind::Road
                        && roads.iter().any(|(text, other)| {
                            *text == candidate.label.text && other.distance(stands.at) < SAME_ROAD
                        }))
            });
            if room {
                if let Some(covered) = &stands.covered {
                    taken.push(Covered::new(covered.boxes.clone()));
                }
                if candidate.label.kind == LabelKind::Road {
                    roads.push((&candidate.label.text, stands.at));
                }
            }
            let frame = self.frame;
            let state = self.states.entry(candidate.key.clone()).or_insert(State {
                opacity: 0.0,
                placed: false,
                frame,
            });
            state.frame = frame;
            fading |= state.fade(room, stands.letters.is_some(), step);
            if state.placed || state.opacity > 0.0 {
                self.shown.push(Shown {
                    key: candidate.key.clone(),
                    tile: candidate.tile,
                    label: candidate.label.clone(),
                    anchor: candidate.anchor,
                });
            }
            let opacity = state.opacity * stands.seen;
            if let (Some(letters), true) = (&stands.letters, opacity > 0.0) {
                write(painter, palette, candidate.label, letters, opacity);
            }
        }
        // The names no longer among the map's are forgotten after a while
        let frame = self.frame;
        self.states
            .retain(|_, state| frame.saturating_sub(state.frame) <= FORGET);
        self.laid = sight.laid.into_inner();
        fading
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

fn font(kind: LabelKind) -> FontId {
    let points = match kind {
        LabelKind::City => 15.0,
        LabelKind::Town => 13.0,
        LabelKind::Village => 12.0,
        LabelKind::Suburb | LabelKind::Water | LabelKind::Peak => 11.0,
        LabelKind::Road => 10.5,
    };
    FontId::proportional(points)
}

/// Writes a name, letter by letter, each turned around its middle, with the color of the land
/// around its letters: read on roads and water alike
fn write(
    painter: &egui::Painter,
    palette: Palette,
    label: &Label,
    letters: &[(String, Pos2, f32)],
    opacity: f32,
) {
    let (ink, around) = palette.label(label.kind == LabelKind::Water);
    let color = |[r, g, b, _]: [u8; 4]| Color32::from_rgb(r, g, b).gamma_multiply(opacity);
    let (ink, around) = (color(ink), color(around));
    let font = font(label.kind);
    for (text, at, angle) in letters {
        if text.trim().is_empty() {
            continue;
        }
        // In any color: each copy has its own, and a name that fades is laid out once
        let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
        let copy = |offset: (f32, f32), color: Color32| {
            let corner = *at - galley.size() / 2.0 + egui::vec2(offset.0, offset.1);
            painter.add(
                egui::epaint::TextShape::new(corner, galley.clone(), color)
                    .with_override_text_color(color)
                    .with_angle_and_anchor(*angle, Align2::CENTER_CENTER),
            );
        };
        for offset in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            copy(offset, around);
        }
        copy((0.0, 0.0), ink);
    }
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

/// Where a road's name may stand along its line in its tile, as MapLibre's anchors: a step
/// apart from half a step in, those in the tile only, from the middle of the line outward; a
/// line shorter than a step has one, at its middle. Each as the segment it is on, how far along
/// it, and the point.
fn anchors(path: &[[f32; 2]]) -> Vec<(usize, f32, [f32; 2])> {
    if path.len() < 2 {
        return Vec::new();
    }
    let lengths: Vec<f32> = path
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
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
                    let (a, b) = (path[segment], path[segment + 1]);
                    let point = [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share];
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
fn along(points: &[Option<Pos2>], segment: usize, share: f32) -> Option<(Line, f32)> {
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
    let run: Vec<Pos2> = points[first..=last].iter().flatten().copied().collect();
    let before: f32 = run[..=segment - first]
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum();
    let center = before + a.distance(*b) * share;
    Some((Line::new(run), center))
}

/// What a name covers on the view: a box per letter for a name that follows a road, and the
/// box around them all
struct Covered {
    around: Rect,
    boxes: Vec<Rect>,
}

impl Covered {
    fn new(boxes: Vec<Rect>) -> Self {
        let around = boxes
            .iter()
            .fold(Rect::NOTHING, |around, each| around.union(*each));
        Self { around, boxes }
    }

    fn meets(&self, other: &Covered) -> bool {
        self.around.expand(LABEL_ROOM).intersects(other.around)
            && self.boxes.iter().any(|mine| {
                let mine = mine.expand(LABEL_ROOM);
                other.boxes.iter().any(|theirs| mine.intersects(*theirs))
            })
    }
}

/// Where a point of a tile, 0 to 1 from its north-west corner, is in the frame of the view: on
/// the land; none where its height isn't known
fn on_land(
    local: &Local,
    height_at: &dyn Fn([f64; 2]) -> Option<f32>,
    tile: TileId,
    at: [f32; 2],
) -> Option<dronerefly_scene::math::Vec3> {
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
    points: Vec<Pos2>,
    along: Vec<f32>,
}

impl Line {
    fn new(mut points: Vec<Pos2>) -> Self {
        points.dedup();
        let mut along = Vec::with_capacity(points.len());
        let mut length = 0.0;
        for (index, point) in points.iter().enumerate() {
            if index > 0 {
                length += points[index - 1].distance(*point);
            }
            along.push(length);
        }
        Self { points, along }
    }

    fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// The point that far along the line
    fn point(&self, at: f32) -> Pos2 {
        let next = self.along.partition_point(|&along| along < at).max(1);
        let Some(&to) = self.points.get(next) else {
            return self.points.last().copied().unwrap_or_default();
        };
        let (from, start) = (self.points[next - 1], self.along[next - 1]);
        from + (to - from) * ((at - start) / (self.along[next] - start)).clamp(0.0, 1.0)
    }

    /// Whether the line turns too sharply for letters of that height between two distances
    /// along it: more than `MAX_TURN` in all within the height of a letter
    fn turns(&self, from: f32, to: f32, height: f32) -> bool {
        let angle = |a: Pos2, b: Pos2| (b.y - a.y).atan2(b.x - a.x);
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
    ) -> Option<Vec<(char, Pos2, f32)>> {
        let (from, to) = (center - width / 2.0, center + width / 2.0);
        if from < 0.0 || to > self.length() || self.turns(from, to, height) {
            return None;
        }
        // Written back along the line when the line goes to the left there
        let back = self.point(to).x < self.point(from).x;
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
                    let angle = (right.y - left.y).atan2(right.x - left.x);
                    (letter, self.point(at(middle)), angle)
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let arc: Vec<Pos2> = (0..=30)
            .map(|step| {
                let angle = step as f32 / 30.0 * std::f32::consts::FRAC_PI_2;
                Pos2::new(100.0 * angle.sin(), 100.0 - 100.0 * angle.cos())
            })
            .collect();
        let line = Line::new(arc);
        let center = line.length() / 2.0;
        let placed = line.follow(center, &letters(), 50.0, 12.0).unwrap();
        assert_eq!(placed.len(), 5);
        // Each letter on the circle, and turned more than the one before
        for (_, at, _) in &placed {
            assert!((at.distance(Pos2::new(0.0, 100.0)) - 100.0).abs() < 0.5);
        }
        assert!(placed.windows(2).all(|pair| pair[1].2 > pair[0].2));
        let middle = placed[2].2;
        assert!((middle - std::f32::consts::FRAC_PI_4).abs() < 0.05);
        // No room at the ends of the line
        assert!(line.follow(10.0, &letters(), 50.0, 12.0).is_none());
    }

    #[test]
    fn a_name_reads_from_left_to_right_and_not_around_a_sharp_corner() {
        let west = Line::new(vec![Pos2::new(200.0, 0.0), Pos2::new(0.0, 0.0)]);
        let placed = west.follow(100.0, &letters(), 50.0, 12.0).unwrap();
        assert!(placed.windows(2).all(|pair| pair[1].1.x > pair[0].1.x));
        assert!(placed.iter().all(|(_, _, angle)| angle.abs() < 1e-3));
        // A right angle under the name
        let corner = Line::new(vec![
            Pos2::new(0.0, 0.0),
            Pos2::new(100.0, 0.0),
            Pos2::new(100.0, 100.0),
        ]);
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
        let mut labels = Labels::default();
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
            Some(Pos2::new(0.0, 0.0)),
            Some(Pos2::new(100.0, 0.0)),
            Some(Pos2::new(100.0, 50.0)),
            None,
        ];
        let (line, center) = along(&points, 2, 0.5).unwrap();
        assert!((line.length() - 150.0).abs() < 1e-3);
        assert!((center - 125.0).abs() < 1e-3);
        assert!(along(&points, 3, 0.5).is_none());
        assert!(along(&points, 0, 0.5).is_none());
    }
}
