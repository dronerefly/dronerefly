//! The flights that are listed, on a map of the world seen from above: near each other they are one
//! mark with their count, until the view is near enough to tell them apart and to draw their tracks.
//! The land is flat here: from above, its heights would only move what stands on it.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::sync::Arc;

use dronerefly_flight_display::format::clock;
use dronerefly_flight_drawing::hands;
use dronerefly_flight_drawing::map::hands::Moves;
use dronerefly_flight_drawing::map::scene::{BEHIND, GROUND};
use dronerefly_library::{Bounds as Around, somewhere, track};
use dronerefly_map::cluster::{clusters, radius};
use dronerefly_map::geo::{Local, mercator, mercator_inverse};
use dronerefly_map::vector::style::Palette;
use dronerefly_map::{
    Drag, Drawn, Light, OrbitCamera, Projection, Projector, Servers, Sky, Style, TimeOfDay,
    View as MapView, Viewpoint, Viewport,
};
use dronerefly_map_text::{Face, Typeface};
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline};
use nsh_core::prelude::*;
use nsh_core::time::Instant;
use nsh_gpu::GpuViewExt;

use super::over::{glass, glass_button, sign};
use super::renderer::{MapRenderer, Shown};
use super::{INTER, language, moved, pinched, wheel_of, xy};
use crate::acts::Asked;
use crate::app::Tabs;
use crate::controls::button;
use crate::filter::{Filters, Lack, turn_lack};
use crate::fingers::{Fingers, Two, spread, two_fingers};
use crate::flights::Entry;
use crate::held::Held;
use crate::icons;
use crate::info::color_of;
use crate::list::{adds_one, count, mark, time_flown};
use crate::look::{ACCENT, Clicked, INK, bytes, hover, mono, small};
use crate::mapbox::Mapbox;
use crate::menu::floating;
use crate::panels::{painted, rect};
use crate::selection::Selection;
use crate::settings::settings;
use crate::tiles::{Bell, Host};

/// Milliseconds between the two presses of a double click, at most: more in the tests, whose presses
/// take a while on a slow computer
const DOUBLE: f64 = match cfg!(test) {
    true => 1500.0,
    false => hands::DOUBLE,
};
/// Room around the flights the view is fitted to, in points: that of the marks and the buttons
const PADDING: f32 = 72.0;
/// The least the view shows across when it is fitted, in meters: a flight and what is around it
const LEAST: f32 = 700.0;
/// Points between two marks, for neither to cover the other
const APART: f32 = 64.0;
/// A track narrower than this on the view, in points, would be hidden by its mark
const TRACK_FROM: f32 = 16.0;
/// Tracks drawn at once, and from how near: what a point covers, in meters
const TRACKS: usize = 200;
const TRACKS_FROM: f64 = 40.0;
/// How far from a mark or a track the pointer still is on it, in points
const NEAR: f32 = 5.0;
/// How far a press goes before it moves the map, in points
const SLACK: f32 = 4.0;
/// Meters: takeoffs all within them are one place, whose flights are listed
const PLACE: f64 = 200.0;
/// What a point covers when a place is seen near enough, in meters
const CLOSE: f64 = 6.0;
/// The longest step of the clock, so that nothing jumps after a wait
const LONGEST_STEP: f32 = 0.1;

/// How much the other flights show around one shown apart
const FAINT: f32 = 0.4;

const WHITE: u32 = 0xffffff;
const DARK: u32 = 0x16181d;
const NAMES: &str = "500 12px Inter, sans-serif";

type Flights = Rc<Vec<Rc<Entry>>>;

/// A flight that has a position
struct Placed {
    entry: Rc<Entry>,
    /// Its takeoff, latitude and longitude
    at: [f64; 2],
    track: OnceCell<Vec<[f64; 2]>>,
}

impl Placed {
    fn of(entry: &Rc<Entry>) -> Option<Placed> {
        Some(Placed {
            entry: entry.clone(),
            at: entry.row.takeoff.filter(|at| somewhere(*at))?,
            track: OnceCell::new(),
        })
    }

    fn world(&self) -> [f64; 2] {
        mercator(self.at[0], self.at[1]).into()
    }

    fn track(&self) -> &[[f64; 2]] {
        self.track.get_or_init(|| {
            let track = self.entry.row.track.as_deref().and_then(track::decode);
            track.unwrap_or_default()
        })
    }
}

/// Flights that took off near each other at some zoom, or one alone
#[derive(Clone, PartialEq)]
struct Group {
    at: [f64; 2],
    of: Flights,
    /// The place most of them are at
    name: Option<SharedString>,
}

/// A group on the view
#[derive(Clone, PartialEq)]
struct Mark {
    group: Group,
    at: [f32; 2],
    radius: f32,
    /// None of its flights is in the area they are listed in
    is_left_out: bool,
}

/// The track of a flight on the view
#[derive(Clone, PartialEq)]
struct Line {
    entry: Rc<Entry>,
    is_left_out: bool,
    points: Vec<[f32; 2]>,
}

/// What is over the land
#[derive(Clone, Default, PartialEq)]
struct Seen {
    marks: Vec<Mark>,
    lines: Vec<Line>,
    /// The land is a map, by day: what is right on it is dark
    pale: bool,
}

impl Seen {
    fn has(&self, id: usize) -> bool {
        let has = |mark: &Mark| mark.group.of.iter().any(|entry| entry.id == id);
        self.marks.iter().any(has) || self.lines.iter().any(|line| line.entry.id == id)
    }
}

/// The flights of a place, listed over the map
#[derive(Clone, PartialEq)]
struct Here {
    of: Flights,
    /// In the window
    at: Point<Points>,
}

/// What the flights shown are those of: the view goes to others at once
type Of = (Option<Held>, String, Filters);

pub struct Atlas {
    view: RefCell<MapView>,
    shown: Arc<Shown>,
    moves: RefCell<Moves>,
    viewport: Cell<Viewport>,
    flights: RefCell<Vec<Placed>>,
    /// Those near each other at the zoom of the view, by how near
    groups: RefCell<Option<(f64, Vec<Group>)>>,
    of: RefCell<Option<Of>>,
    /// Where the next frame goes, on the world's square
    fit: RefCell<Option<Vec<[f64; 2]>>>,
    /// The user went elsewhere than over all the flights
    away: Cell<bool>,
    seen: Signal<Rc<Seen>>,
    /// The flights under the pointer, and where they are on the view
    over: Signal<Option<(Flights, [f32; 2])>>,
    here: Signal<Option<Here>>,
    /// What the view shows of the world
    bounds: Cell<Around>,
    /// The flights are only listed where they took off there
    area: Cell<Option<Around>>,
    /// How many flights are in sight, when others aren't: they may be listed alone
    offer: Signal<Option<usize>>,
    /// Flights with a position, and those without
    counts: Signal<(usize, usize)>,
    credits: Signal<String>,
    /// Meters a point covers
    scale: Cell<f64>,
    /// The flight a press picked, and when in milliseconds: another press at once opens it
    pressed: Cell<Option<(usize, f64)>>,
    /// The one selected, of those at the same point
    picked: Selection,
    /// Whether it is seen: it stays as it was meanwhile
    shows: Memo<bool>,
    asked: Cell<bool>,
    owner: Owner,
    made: Instant,
    last: Cell<Option<Instant>>,
}

impl Atlas {
    /// The map of the flights listed, which it follows
    pub fn new(tabs: &Rc<Tabs>) -> Rc<Atlas> {
        let bell = Arc::new(Bell::default());
        let servers = Servers {
            elevation: None,
            trees: None,
            ..settings().mapbox.with_untracked(Mapbox::servers)
        };
        let lettering = Typeface::new(vec![Face::new(INTER).axis(*b"wght", 400.0)]);
        let mut view = MapView::new(Host::shared(bell.clone()), lettering, servers);
        view.set_language(untracked(language));
        view.set_flat(true);
        // The globe would hide the flights of its other side
        view.set_projection(Projection::Mercator);
        view.show_buildings(false);
        let (tab, overview) = (tabs.shown, settings().overview);
        let shows = computed(move || tab.get().is_none() && overview.with(|on| on.map));
        let atlas = Rc::new(Atlas {
            shows,
            pressed: Cell::new(None),
            picked: tabs.picked,
            view: RefCell::new(view),
            shown: Arc::default(),
            moves: RefCell::default(),
            viewport: Cell::new(Viewport {
                size: [0.0; 2],
                ..Viewport::default()
            }),
            flights: RefCell::default(),
            groups: RefCell::default(),
            of: RefCell::default(),
            fit: RefCell::default(),
            away: Cell::new(false),
            seen: signal(Rc::default()),
            over: signal(None),
            here: signal(None),
            bounds: Cell::new(Around::WORLD),
            area: Cell::new(None),
            offer: signal(None),
            counts: signal((0, 0)),
            credits: signal(String::new()),
            scale: Cell::new(f64::INFINITY),
            asked: Cell::new(false),
            owner: Owner::current(),
            made: Instant::now(),
            last: Cell::new(None),
        });
        let (narrowed, filters) = (atlas.clone(), tabs.shelf.filters);
        effect(move || {
            narrowed.area.set(filters.with(|filters| filters.area));
            untracked(|| narrowed.request_frame());
        });
        let (of, shelf) = (atlas.clone(), tabs.shelf.clone());
        effect(move || {
            let found = shelf.around.get();
            untracked(|| {
                // Those of the trash have no place on it
                if !shelf.trash.get() {
                    // Not from under the user who chose what is in sight
                    let filters = Filters {
                        area: None,
                        ..shelf.filters.get()
                    };
                    of.take(&found, (shelf.held(), shelf.search.get(), filters));
                }
            });
        });
        let drawn = atlas.clone();
        effect(move || {
            let _ = (settings().overview.get(), dark(), shows.get());
            untracked(|| drawn.request_frame());
        });
        let (served, mapbox) = (atlas.clone(), settings().mapbox);
        effect(move || {
            let Servers {
                imagery, vector, ..
            } = mapbox.with(Mapbox::servers);
            let mut view = served.view.borrow_mut();
            view.set_imagery(imagery);
            view.set_vector(vector);
            drop(view);
            untracked(|| served.request_frame());
        });
        // Several selected in the list come in sight
        let (sought, picked) = (atlas.clone(), tabs.picked);
        effect(move || {
            let ids = picked.ids();
            untracked(|| sought.seek(&ids));
        });
        let rung = atlas.clone();
        spawn(async move {
            loop {
                bell.due(timer).await;
                rung.request_frame();
            }
        });
        atlas
    }

    fn take(self: &Rc<Self>, found: &[Rc<Entry>], of: Of) {
        let mut flights: Vec<Placed> = found.iter().filter_map(Placed::of).collect();
        // Always in the same order: the same flights make the same groups
        flights.sort_by_key(|flight| flight.entry.id);
        self.counts
            .set((flights.len(), found.len() - flights.len()));
        let places = |flights: &[Placed]| flights.iter().map(|one| one.at).collect::<Vec<_>>();
        let went = places(&flights) != places(&self.flights.borrow());
        let others = self.of.replace(Some(of.clone())) != Some(of);
        self.flights.replace(flights);
        self.groups.take();
        // Not from under the user who looks at some of them, for one more
        if others || (went && !self.away.get()) {
            self.fit();
            let flights = self.flights.borrow();
            let listed = flights.iter().filter(|one| self.lists(one.at));
            let places: Vec<_> = listed.map(Placed::world).collect();
            if !places.is_empty() {
                self.fit.replace(Some(places));
            }
        }
        self.request_frame();
    }

    /// Whether the flights that took off there are listed
    fn lists(&self, takeoff: [f64; 2]) -> bool {
        self.area.get().is_none_or(|area| area.contains(takeoff))
    }

    /// Lists only the flights in sight
    fn list_these(&self, tabs: &Tabs) {
        let area = Some(self.bounds.get());
        self.offer.set(None);
        let mut filters = tabs.shelf.filters.get_untracked();
        // Those in sight have one
        filters.lacking.retain(|lack| *lack != Lack::Position);
        tabs.shelf.filter(Filters { area, ..filters });
    }

    /// Whether some flights are in sight and others not, unless those are the ones listed
    fn offered(&self) -> Option<usize> {
        let (flights, bounds) = (self.flights.borrow(), self.bounds.get());
        let is_seen = |one: &&Placed| bounds.contains(one.at);
        let seen = flights.iter().filter(is_seen).count();
        let is_listed = || {
            let mut flights = flights.iter();
            flights.all(|one| self.lists(one.at) == bounds.contains(one.at))
        };
        let some = self.away.get() && seen > 0 && seen < flights.len();
        (some && !is_listed()).then_some(seen)
    }

    /// Goes over all the flights
    fn fit(self: &Rc<Self>) {
        self.away.set(false);
        self.offer.set(None);
        let flights = self.flights.borrow();
        let places: Vec<_> = flights.iter().map(Placed::world).collect();
        self.fit
            .replace(Some(places).filter(|places| !places.is_empty()));
        self.request_frame();
    }

    /// Goes over these flights, unless one of them is seen already
    fn seek(self: &Rc<Self>, ids: &[usize]) {
        let flights = self.flights.borrow();
        let sought = flights.iter().filter(|one| ids.contains(&one.entry.id));
        let places: Vec<_> = sought.map(Placed::world).collect();
        let is_seen = self.seen.with_untracked(|seen| {
            let mut marks = seen.marks.iter();
            marks.any(|mark| mark.group.of.iter().any(|one| ids.contains(&one.id)))
        });
        if !places.is_empty() && !is_seen {
            self.fit.replace(Some(places));
            self.away.set(true);
            self.request_frame();
        }
    }

    fn zoom(self: &Rc<Self>, factor: f32, at: Option<[f32; 2]>) {
        self.gesture(|moves| moves.zoom(factor, at));
    }

    fn gesture(self: &Rc<Self>, change: impl FnOnce(&mut Moves)) {
        self.away.set(true);
        self.here.set(None);
        change(&mut self.moves.borrow_mut());
        self.request_frame();
    }

    fn request_frame(self: &Rc<Self>) {
        if !self.asked.replace(true) {
            let atlas = self.clone();
            self.owner
                .run(|| request_animation_frame(move |now| atlas.draw(now)));
        }
    }

    fn draw(self: &Rc<Self>, now: Instant) {
        self.asked.set(false);
        let viewport = self.viewport.get();
        let size = viewport.size;
        if size[0] < 1.0 || size[1] < 1.0 || !self.shows.get_untracked() {
            return;
        }
        let last = self.last.replace(Some(now));
        let dt = last.map_or(0.0, |last| {
            now.saturating_duration_since(last)
                .as_secs_f32()
                .min(LONGEST_STEP)
        });
        let gestures = (self.moves.borrow_mut()).take(self.made.elapsed().as_secs_f64(), dt);

        let mut view = self.view.borrow_mut();
        let local = view.begin(&gestures, &viewport, Local::default);
        let farthest = view.farthest();
        let to = self.fit.take();
        let to = to.and_then(|places| OrbitCamera::over(&local, &places, size, PADDING, LEAST));
        let to = to.map(|mut camera| {
            camera.distance = camera.distance.min(farthest);
            camera
        });
        match to {
            Some(camera) if view.camera().is_some() => view.fly_to(camera),
            camera => {
                let [east, north] = local.to_local(0.0, 0.0);
                let world = OrbitCamera::top([east, north, 0.0], farthest);
                view.start(|_| camera.unwrap_or(world));
            }
        }
        view.advance(&Viewpoint::Free);

        let (drawn, dark) = untracked(|| (settings().overview.get().drawn, dark()));
        let palette = match dark {
            true => Palette::Dark,
            false => Palette::Light,
        };
        view.paint(drawn.then_some(palette));
        let light = match drawn && dark {
            true => Light::of(TimeOfDay::Night, None),
            false => Light::default(),
        };
        let frame = view.frame(Style {
            background: bytes(BEHIND),
            sky: (!drawn).then_some(Sky {
                stars: viewport.scale,
            }),
            ground: bytes(GROUND),
            light,
            windows: false,
            shadows: false,
            trees: false,
        });
        let credits: Vec<&str> = view.servers().iter().map(|one| &*one.credit).collect();
        self.credits.set(credits.join(", "));
        let again = view.is_moving();
        if let Some(camera) = view.camera() {
            let local = view.local();
            let center = local.to_world(camera.target[0], camera.target[1]);
            let across = f64::from(camera.meters_per_point(size[1])) / local.meters();
            let half = size.map(|side| f64::from(side) * across / 2.0);
            self.bounds.set(around(center, half));
        }
        drop(view);
        if let Some(Drawn {
            frame,
            names,
            projector,
        }) = frame
        {
            self.shown.show(frame, names);
            let pale = drawn && !dark;
            self.seen.set(Rc::new(self.seen(&projector, size, pale)));
            self.point();
        }
        match again {
            true => self.request_frame(),
            false => {
                self.last.set(None);
                self.offer.set(self.offered());
            }
        }
    }

    /// The flights near each other at the zoom of the view. By levels of it: they stay as they
    /// are within one.
    fn grouped(&self, world_per_point: f64) -> Vec<Group> {
        let near = radius(world_per_point, APART);
        let mut groups = self.groups.borrow_mut();
        if let Some((_, groups)) = groups.as_ref().filter(|(of, _)| *of == near) {
            return groups.clone();
        }
        let flights = self.flights.borrow();
        let places: Vec<_> = flights.iter().map(Placed::world).collect();
        let made = clusters(&places, near).into_iter().map(|cluster| {
            let [x, y] = cluster.at;
            let of = cluster.members.iter().map(|at| flights[*at].entry.clone());
            let of: Vec<_> = of.collect();
            Group {
                at: match cluster.members[..] {
                    [one] => flights[one].at,
                    _ => mercator_inverse(x, y).into(),
                },
                name: name(&of),
                of: Rc::new(of),
            }
        });
        let made: Vec<Group> = made.collect();
        *groups = Some((near, made.clone()));
        made
    }

    fn seen(&self, projector: &Projector, [w, h]: [f32; 2], pale: bool) -> Seen {
        let world_per_point = projector.world_per_point();
        let place = |[lat, lon]: [f64; 2]| projector.place(lat, lon, 0.0);
        let within = |[x, y]: [f32; 2], room: f32| {
            (-room..=w + room).contains(&x) && (-room..=h + room).contains(&y)
        };
        let marks = self.grouped(world_per_point).into_iter();
        let marks = marks.filter_map(|group| {
            let radius = size_of(group.of.len());
            let at = place(group.at).filter(|at| within(*at, radius + 20.0))?;
            let mut takeoffs = group.of.iter().filter_map(|one| one.row.takeoff);
            Some(Mark {
                is_left_out: !takeoffs.any(|at| self.lists(at)),
                group,
                at,
                radius,
            })
        });
        let mut marks: Vec<Mark> = marks.collect();
        // The largest are drawn last, over the others
        marks.sort_by_key(|mark| mark.group.of.len());

        self.scale.set(world_per_point * projector.local().meters());
        let mut lines = Vec::new();
        if self.scale.get() < TRACKS_FROM {
            let flights = self.flights.borrow();
            // One may start out of the view and go through it
            let near = flights
                .iter()
                .filter(|flight| place(flight.at).is_some_and(|at| within(at, w.max(h))));
            lines.extend(near.take(TRACKS).filter_map(|flight| {
                let points: Option<Vec<_>> = flight.track().iter().map(|at| place(*at)).collect();
                let points = points.filter(|points| points.len() > 1)?;
                (across(&points) >= TRACK_FROM).then(|| Line {
                    entry: flight.entry.clone(),
                    is_left_out: !self.lists(flight.at),
                    points,
                })
            }));
        }
        Seen { marks, lines, pale }
    }

    /// What is at a point of the view, the nearest first, and where to tell it: flights, or
    /// several of a mark
    fn all_at(&self, at: [f32; 2]) -> Vec<(Flights, [f32; 2])> {
        let seen = self.seen.get_untracked();
        let marks = seen.marks.iter().rev();
        let marks = marks.filter(|mark| far(mark.at, at) <= mark.radius + NEAR);
        let mut all: Vec<_> = marks
            .map(|mark| {
                (
                    mark.group.of.clone(),
                    [mark.at[0], mark.at[1] - mark.radius],
                )
            })
            .collect();
        let mut lines: Vec<_> = (seen.lines.iter())
            .map(|line| (line, line.far(at)))
            .filter(|(_, far)| *far <= NEAR)
            .collect();
        lines.sort_by(|(_, a), (_, b)| a.total_cmp(b));
        for (line, _) in lines {
            // Its mark may be there too
            let is_there = |(of, _): &(Flights, _)| of.len() == 1 && of[0].id == line.entry.id;
            if !all.iter().any(is_there) {
                all.push((Rc::new(vec![line.entry.clone()]), at));
            }
        }
        all
    }

    /// Whether a card at the bottom would hide a flight, or some of it
    fn is_low(&self, id: usize) -> bool {
        const CARD: [f32; 2] = [200.0, 96.0];
        let [w, h] = self.viewport.get().size;
        let is_under = |[x, y]: [f32; 2]| (x - w / 2.0).abs() < CARD[0] && y > h - CARD[1];
        self.seen.with(|seen| {
            let is_it = |mark: &&Mark| mark.group.of.iter().any(|entry| entry.id == id);
            let line = seen.lines.iter().find(|line| line.entry.id == id);
            seen.marks
                .iter()
                .filter(is_it)
                .any(|mark| is_under(mark.at))
                || line.is_some_and(|line| line.points.iter().any(|point| is_under(*point)))
        })
    }

    /// The one selected stays the one told among those at a point, else the nearest is
    fn at(&self, at: [f32; 2]) -> Option<(Flights, [f32; 2])> {
        let mut all = self.all_at(at);
        let ids = untracked(|| self.picked.ids());
        let picked = all.iter().position(|(of, _)| is_one_of(of, &ids));
        (!all.is_empty()).then(|| all.swap_remove(picked.unwrap_or(0)))
    }

    /// Looks again at what is under the pointer
    fn point(&self) {
        let pointer = self.moves.borrow().pointer();
        let over = pointer.and_then(|at| self.at(at));
        let same = self.over.with_untracked(|before| match (before, &over) {
            (Some((before, was)), Some((now, is))) => {
                was == is
                    && before
                        .iter()
                        .map(|one| one.id)
                        .eq(now.iter().map(|one| one.id))
            }
            (None, None) => true,
            _ => false,
        });
        if !same {
            self.over.set(over);
        }
    }

    /// A press on the map: it selects a flight, the next one of those there if it already was, and
    /// goes nearer to several until they are told apart. Two presses open the flight.
    fn press(self: &Rc<Self>, tabs: &Rc<Tabs>, event: &ResponderEvent) {
        self.here.set(None);
        let mut all = self.all_at(xy(event.location));
        let before = self.pressed.take();
        if let Some((id, when)) = before
            && event.timestamp - when < DOUBLE
            && let Some((of, _)) = all.iter().find(|(of, _)| is_one_of(of, &[id]))
        {
            return tabs.open(&of[0], true);
        }
        if all.is_empty() {
            return tabs.picked.clear();
        }
        let ids = untracked(|| tabs.picked.ids());
        let picked = all.iter().position(|(of, _)| is_one_of(of, &ids));
        let next = picked.map_or(0, |at| (at + 1) % all.len());
        let (of, _) = all.swap_remove(next);
        if let [entry] = of.as_slice() {
            if adds_one(event.modifiers) {
                return tabs.picked.toggle(entry.id);
            }
            self.pressed.set(Some((entry.id, event.timestamp)));
            tabs.picked.only(entry.id);
            tabs.sought.set(Some(entry.id));
            return self.point();
        }
        let places: Vec<_> = of.iter().filter_map(|entry| entry.row.takeoff).collect();
        if is_place(&places) && self.scale.get() < CLOSE {
            let at = event.page;
            return self.here.set(Some(Here { of, at }));
        }
        let places = places.iter().map(|[lat, lon]| mercator(*lat, *lon).into());
        self.fit.replace(Some(places.collect()));
        self.away.set(true);
        self.request_frame();
    }
}

impl Line {
    /// How far a point is from it
    fn far(&self, at: [f32; 2]) -> f32 {
        let parts = self.points.windows(2);
        parts.fold(f32::INFINITY, |least, part| {
            least.min(from_segment(at, part[0], part[1]))
        })
    }
}

/// Whether it is a flight alone, among these
fn is_one_of(of: &[Rc<Entry>], ids: &[usize]) -> bool {
    matches!(of, [entry] if ids.contains(&entry.id))
}

/// The part of the world within `half` of a center, both on its square
fn around([x, y]: [f64; 2], [wide, high]: [f64; 2]) -> Around {
    let edge = |y: f64| mercator_inverse(0.0, y.clamp(0.0, 1.0)).0;
    let side = |x: f64| x.rem_euclid(1.0) * 360.0 - 180.0;
    let (west, east) = match wide < 0.5 {
        true => (side(x - wide), side(x + wide)),
        false => (-180.0, 180.0),
    };
    Around {
        south: edge(y + high),
        west,
        north: edge(y - high),
        east,
    }
}

fn size_of(flights: usize) -> f32 {
    match flights {
        1 => 6.5,
        // Two of them never cover each other
        n => (11.0 + 1.5 * (n as f32).sqrt()).min(APART / 2.0),
    }
}

fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

fn from_segment(at: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let [dx, dy] = moved(from, to);
    let [px, py] = moved(from, at);
    let along = (px * dx + py * dy) / (dx * dx + dy * dy).max(1e-6);
    let along = along.clamp(0.0, 1.0);
    far(at, [from[0] + dx * along, from[1] + dy * along])
}

/// The longer side of the box around points
fn across(points: &[[f32; 2]]) -> f32 {
    let side = |axis: usize| {
        let values = points.iter().map(|point| point[axis]);
        let least = values.clone().fold(f32::INFINITY, f32::min);
        values.fold(f32::NEG_INFINITY, f32::max) - least
    };
    side(0).max(side(1))
}

/// Whether takeoffs are at one place, as a field is
fn is_place(takeoffs: &[[f64; 2]]) -> bool {
    const DEGREE: f64 = 111_195.0;
    Around::around(takeoffs).is_some_and(|around| {
        let north = (around.north - around.south) * DEGREE;
        let east = (around.east - around.west).rem_euclid(360.0);
        north.hypot(east * DEGREE * around.south.to_radians().cos()) <= PLACE
    })
}

/// The town most of the flights are at
fn name(of: &[Rc<Entry>]) -> Option<SharedString> {
    let mut towns: HashMap<&str, usize> = HashMap::new();
    for entry in of {
        let place = entry.row.place.as_deref().unwrap_or_default();
        let town = place.split(',').next().unwrap_or_default().trim();
        if !town.is_empty() {
            *towns.entry(town).or_default() += 1;
        }
    }
    let most = towns
        .into_iter()
        .max_by_key(|(town, n)| (*n, std::cmp::Reverse(*town)));
    most.map(|(town, _)| town.to_owned().into())
}

/// What the flights under the pointer are
fn told(of: &[Rc<Entry>]) -> String {
    let [entry] = of else {
        return count(of.len());
    };
    let told = [
        Some(entry.title.to_string()),
        entry.start("%-d %b %Y"),
        entry.air_time().map(time_flown),
    ];
    told.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// The map of the flights, with what lies over it
pub fn atlas(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>) -> View {
    let (credits, seen) = (atlas.credits, atlas.seen);
    let pale = computed(move || seen.with(|seen| seen.pale));
    let ink = move || match pale.get() {
        true => rgb(DARK).to_hsla(),
        false => rgb(WHITE).to_hsla(),
    };
    let (counts, filters, shelf) = (atlas.counts, tabs.shelf.filters, tabs.shelf.clone());
    let told = selected(tabs);
    let in_area = move || filters.with(|filters| filters.area.is_some());
    let without = move || match counts.get() {
        // Those listed in an area all have one
        _ if in_area() || told.with(Option::is_some) => None,
        (_, 0) => None,
        // They are all listed already
        (0, _) => Some(("None of these flights have a position".to_owned(), false)),
        (_, n) => Some((format!("{} without position", count(n)), true)),
    };
    let over = atlas.over;
    let failed = signal(false);
    let of = move || {
        let over = over.with_untracked(|over| over.as_ref().map(|(of, _)| of.to_vec()));
        over.map(|of| Asked { of, trash: false })
    };
    let acted = tabs
        .acts
        .menu(tabs, surface(atlas, tabs, failed), signal(false), of);
    view()
        .test_id("atlas")
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .bg(rgb(BEHIND))
        .child(acted.size_full())
        .child(marks(atlas, tabs))
        .child(buttons(atlas))
        .child(only_these(atlas, tabs))
        .child(dynamic(move || {
            let (says, lists_them) = without()?;
            let shelf = shelf.clone();
            let told = view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .h(px(28.0))
                .px(px(10.0));
            let told = match lists_them {
                true => told
                    .hover(|s| s.bg(hover()))
                    .label(format!("Show {says}"))
                    .on_click(move || turn_lack(&shelf, Lack::Position))
                    .child(sign(icons::FILTER))
                    .child(small(says).text_color(INK)),
                false => told.child(small(says)),
            };
            let place = glass().left(px(10.0)).bottom(px(10.0));
            Some(place.overflow_hidden().child(told))
        }))
        .child(
            text(move || credits.get())
                .absolute()
                .right(px(8.0))
                .bottom(px(3.0))
                .number_of_lines(1u32)
                .text_size(px(10.0))
                .line_height(px(13.0))
                .text_color(move || ink().opacity(0.8)),
        )
        .child(card(atlas, tabs, told))
        .child(listed(atlas, tabs))
        .child(super::missing::missing(failed))
}

/// The flight selected, when it is alone and has a place on the map
fn selected(tabs: &Tabs) -> Memo<Option<Rc<Entry>>> {
    let (picked, rows) = (tabs.picked, tabs.shelf.rows);
    computed(move || {
        let ids = picked.ids();
        let [id] = ids.as_slice() else {
            return None;
        };
        let entry = rows.with(|rows| rows.get(id).cloned())?;
        entry.row.takeoff.is_some_and(somewhere).then_some(entry)
    })
}

/// What the flight selected is, at the bottom of the map: beside its track, it would hide it
fn card(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>, told: Memo<Option<Rc<Entry>>>) -> View {
    let (shows, picked, dialogs) = (atlas.shows, tabs.picked, tabs.dialogs);
    let any = computed(move || shows.get() && !dialogs.shows() && !picked.ids().is_empty());
    // Whether one is selected or several
    effect(move || {
        if any.get() {
            on_key("escape", move |_| picked.clear());
        }
    });
    let (tabs, atlas) = (tabs.clone(), atlas.clone());
    // Where it was when it was selected: the card doesn't move with the map
    let on_top = computed(move || {
        told.with(|told| {
            told.as_ref()
                .is_some_and(|told| untracked(|| atlas.is_low(told.id)))
        })
    });
    view()
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
        // Under the button that lists the flights in sight
        .pt(px(50.0))
        .pb(px(24.0))
        .items_center()
        .justify_end()
        .style_when(move || on_top.get(), |s| s.justify_start())
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let entry = told.get()?;
            let (opened, tabs) = (entry.clone(), tabs.clone());
            let time = entry.air_time().map(clock);
            let card = glass()
                .relative()
                .test_id("picked")
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .w(px(380.0))
                .max_w(percentage(0.94))
                .pl(px(14.0))
                .pr(px(10.0))
                .py(px(9.0))
                .child(mark(&entry, 40.0))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            text(entry.title.clone())
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1u32),
                        )
                        .child(small(entry.subtitle(true)).number_of_lines(1u32)),
                )
                .children(time.map(|time| mono(time).flex_none()))
                .child(button("Open", true, move || tabs.open(&opened, false)));
            Some(card)
        }))
}

/// The GPU view, and the user's moves on it
fn surface(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>, failed: Signal<bool>) -> View {
    let shown = atlas.shown.clone();
    let (sized, wheel, pinch, hovered) =
        (atlas.clone(), atlas.clone(), atlas.clone(), atlas.clone());
    let (dragged, released, left, tabs) =
        (atlas.clone(), atlas.clone(), atlas.clone(), tabs.clone());
    let over = atlas.over;
    // How far a drag went at its last event, once it is one
    let went = Rc::new(Cell::new(None::<[f32; 2]>));
    let (start, end, lost) = (went.clone(), went.clone(), went.clone());
    let (pinched_by, stopped, rescaled) = (atlas.clone(), atlas.clone(), atlas.clone());
    let pressed = atlas.clone();
    let fingers = Fingers::default();
    let held = went.clone();
    let surface = two_fingers(view(), &fingers, move |from, _| {
        // No press from here on
        held.set(held.get().or(Some([0.0; 2])));
        let (atlas, mut last) = (pinched_by.clone(), from);
        Box::new(move |now| {
            let scale = spread(last, now);
            let middle = |[a, b]: Two| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let (before, at) = (middle(last), middle(now));
            last = now;
            atlas.zoom(1.0 / scale, Some(at));
            atlas.gesture(|moves| moves.drag(Drag::Pan, moved(before, at)));
        })
    });
    // A window goes to another screen without a change of its size
    effect(move || {
        let scale = pixel_ratio();
        let viewport = rescaled.viewport.get();
        rescaled.viewport.set(Viewport { scale, ..viewport });
        rescaled.request_frame();
    });
    surface
        .test_id("land")
        .size_full()
        .cursor(move || match over.with(Option::is_some) {
            true => Cursor::Pointer,
            false => Cursor::Default,
        })
        .on_layout(move |bounds: &Bounds<Points>| {
            sized.viewport.set(Viewport {
                origin: [0.0; 2],
                size: [bounds.size.width.0, bounds.size.height.0],
                scale: pixel_ratio(),
            });
            sized.request_frame();
        })
        .on_wheel(move |event: &WheelEvent| {
            wheel.zoom(wheel_of(event), Some(xy(event.position)));
        })
        .on_pinch(fingers.on_touchpad(move |event: &PinchEvent| {
            pinch.zoom(pinched(event.delta.0), Some(xy(event.position)));
        }))
        .on_mouse_move(move |event: &MouseEvent| {
            hovered.moves.borrow_mut().point(Some(xy(event.position)));
            hovered.point();
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            left.moves.borrow_mut().point(None);
            left.point();
        })
        .claim_touches(TouchClaim::on_start())
        .on_responder_grant(move |_: &ResponderEvent| {
            start.set(None);
            pressed.gesture(Moves::stop);
            // The keys are no more for the search
            dismiss_keyboard();
        })
        .on_responder_move(move |event: &ResponderEvent| {
            let by = xy(event.gesture.delta);
            let last = went.get();
            if last.is_none() && by[0].hypot(by[1]) < SLACK {
                return;
            }
            went.set(Some(by));
            if fingers.are_two() {
                return;
            }
            let more = moved(last.unwrap_or_default(), by);
            dragged.gesture(|moves| moves.drag(Drag::Pan, more));
        })
        .on_responder_terminate(move |_: &ResponderEvent| {
            if lost.take().is_some() {
                stopped.gesture(Moves::release);
            }
        })
        .on_responder_release(move |event: &ResponderEvent| match end.take() {
            Some(_) => released.gesture(Moves::release),
            None => released.press(&tabs, event),
        })
        .child(
            gpu_view()
                .renderer(move || MapRenderer::new(shown.clone()))
                .on_error(move |_: &GpuViewErrorEvent| failed.set(true))
                .size_full(),
        )
}

/// The marks and the tracks of the flights, and what is under the pointer
fn marks(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>) -> View {
    let (seen, over, picked) = (atlas.seen, atlas.over, tabs.picked);
    let pointed = tabs.pointed;
    painted(move |w, _| {
        let seen = seen.get();
        let edge = match seen.pale {
            true => rgb(WHITE).to_hsla(),
            false => rgb(DARK).to_hsla().opacity(0.6),
        };
        // Those shown apart from the others: the one under the pointer, else those selected
        let apart = match over.with(|over| over.as_ref().map(|(of, _)| of.clone())) {
            Some(of) if of.len() == 1 => vec![of[0].id],
            _ => match pointed.get().filter(|id| seen.has(*id)) {
                Some(id) => vec![id],
                None => picked.ids().to_vec(),
            },
        };
        let is_any = apart.iter().any(|id| seen.has(*id));
        let is_apart = |entry: &Entry| is_any && apart.contains(&entry.id);
        let alpha = |is_left_out: bool| match (is_any, is_left_out) {
            (true, _) => FAINT,
            (false, true) => 0.45,
            (false, false) => 1.0,
        };
        let mut p = Painter::new();
        let (over_all, under): (Vec<_>, Vec<_>) =
            seen.lines.iter().partition(|line| is_apart(&line.entry));
        for line in under {
            p = p.global_alpha(alpha(line.is_left_out) * 0.85);
            p = path(p.stroke_color(color(edge)).line_width(3.6), line);
            p = path(p.stroke_color(ink_of(&line.entry)).line_width(1.8), line);
        }
        for line in over_all {
            p = p.global_alpha(1.0);
            p = path(p.stroke_color(color(rgb(WHITE))).line_width(5.6), line);
            p = path(p.stroke_color(ink_of(&line.entry)).line_width(3.0), line);
        }
        let (over_all, under): (Vec<_>, Vec<_>) =
            (seen.marks.iter()).partition(|mark| mark.group.of.iter().any(|entry| is_apart(entry)));
        for mark in under {
            // They are small beside the tracks
            p = p.global_alpha(alpha(mark.is_left_out).max(0.45));
            p = marked(p, mark, false);
        }
        for mark in over_all {
            p = marked(p.global_alpha(1.0), mark, true);
        }
        p = named(p.global_alpha(1.0), &seen.marks, seen.pale);
        over.with(|over| match over {
            Some((of, at)) => tip(p, &told(of), *at, w),
            None => p,
        })
    })
    .pointer_events(PointerEvents::None)
}

fn ink_of(entry: &Entry) -> Hsla {
    match color_of(entry) {
        Some(of) => color(rgb(of)),
        None => color(ACCENT),
    }
}

fn path(p: Painter, line: &Line) -> Painter {
    let points = line.points.iter().enumerate();
    points
        .fold(p.begin_path(), |p, (index, [x, y])| match index {
            0 => p.move_to(*x, *y),
            _ => p.line_to(*x, *y),
        })
        .stroke()
}

fn marked(p: Painter, mark: &Mark, is_picked: bool) -> Painter {
    let [x, y] = mark.at;
    let p = match mark.group.of.as_slice() {
        [entry] => p.fill_color(ink_of(entry)),
        _ if is_picked => p.fill_color(color(ACCENT)),
        _ => p.fill_color(color(rgb(DARK))),
    };
    let p = p
        .stroke_color(color(rgb(WHITE)))
        .line_width(if is_picked { 2.5 } else { 1.5 })
        .begin_path()
        .arc(x, y, mark.radius, 0.0, TAU)
        .fill()
        .stroke();
    match mark.group.of.len() {
        1 => p,
        n => p
            .fill_color(color(rgb(WHITE)))
            .font("500 12px Geist Mono, monospace")
            .text_align(CanvasTextAlign::Center)
            .text_baseline(CanvasTextBaseline::Middle)
            .fill_text(&n.to_string(), x, y + 0.5),
    }
}

/// The towns under the marks of several flights, the largest first, none over another
fn named(p: Painter, marks: &[Mark], pale: bool) -> Painter {
    let (ink, edge) = if pale { (DARK, WHITE) } else { (WHITE, DARK) };
    let mut taken: Vec<[f32; 4]> = Vec::new();
    let p = p
        .font(NAMES)
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle);
    marks.iter().rev().fold(p, |p, mark| {
        let Some(name) = mark
            .group
            .name
            .as_ref()
            .filter(|_| mark.group.of.len() > 1 && !mark.is_left_out)
        else {
            return p;
        };
        let (x, y) = (mark.at[0], mark.at[1] + mark.radius + 11.0);
        let half = measure_text(NAMES, name).0 / 2.0 + 4.0;
        let place = [x - half, y - 9.0, x + half, y + 9.0];
        let meets =
            |[l, t, r, b]: [f32; 4]| l < place[2] && place[0] < r && t < place[3] && place[1] < b;
        let covers = |other: &Mark| {
            let ([x, y], r) = (other.at, other.radius);
            meets([x - r, y - r, x + r, y + r])
        };
        if taken.iter().any(|other| meets(*other)) || marks.iter().any(covers) {
            return p;
        }
        taken.push(place);
        // An edge, for it to be read on any land
        let around = [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];
        let p = p.fill_color(color(rgb(edge).to_hsla().opacity(0.7)));
        let p = around
            .into_iter()
            .fold(p, |p, [dx, dy]| p.fill_text(name, x + dx, y + dy));
        p.fill_color(color(rgb(ink))).fill_text(name, x, y)
    })
}

fn tip(p: Painter, told: &str, [x, y]: [f32; 2], w: f32) -> Painter {
    let wide = measure_text(NAMES, told).0 + 16.0;
    let left = (x - wide / 2.0).min(w - wide - 6.0).max(6.0);
    // Under it where there is no room over it
    let top = if y > 36.0 { y - 32.0 } else { y + 24.0 };
    p.fill_color(color(rgb(DARK)))
        .begin_path()
        .round_rect(rect(left, top, wide, 24.0), px(6.0))
        .fill()
        .fill_color(color(rgb(WHITE)))
        .font(NAMES)
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_text(told, left + wide / 2.0, top + 12.5)
}

/// Lists the flights in sight alone, once some aren't
fn only_these(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>) -> View {
    let (atlas, tabs) = (atlas.clone(), tabs.clone());
    view()
        .absolute()
        .top(px(10.0))
        .left_0()
        .right_0()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let name = match atlas.offer.get()? {
                1 => "Show only this flight".to_owned(),
                n => format!("Show only these {n} flights"),
            };
            let (atlas, tabs) = (atlas.clone(), tabs.clone());
            let button = view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .h(px(30.0))
                .px(px(12.0))
                .hover(|s| s.bg(hover()))
                .label(name.clone())
                .on_click(move || atlas.list_these(&tabs))
                .child(sign(icons::FILTER))
                .child(small(name).text_color(INK).font_weight(FontWeight::MEDIUM));
            Some(glass().relative().overflow_hidden().child(button))
        }))
}

fn buttons(atlas: &Rc<Atlas>) -> View {
    let act = |act: fn(&Rc<Atlas>)| {
        let atlas = atlas.clone();
        move || act(&atlas)
    };
    let single = || glass().relative().overflow_hidden();
    view()
        .absolute()
        .right(px(10.0))
        .top(px(10.0))
        .gap(px(6.0))
        .child(
            single()
                .child(
                    glass_button("Zoom in")
                        .on_click(act(|atlas| atlas.zoom(0.6, None)))
                        .child(sign(icons::PLUS)),
                )
                .child(
                    glass_button("Zoom out")
                        .on_click(act(|atlas| atlas.zoom(1.0 / 0.6, None)))
                        .child(sign(icons::MINUS)),
                ),
        )
        .child(
            single().child(
                glass_button("Fit all flights")
                    .on_click(act(Atlas::fit))
                    .child(sign(icons::FIT)),
            ),
        )
        .child(
            single().child(
                glass_button("Toggle satellite")
                    .on_click(|| {
                        let overview = settings().overview;
                        overview.update(|overview| overview.drawn = !overview.drawn);
                    })
                    .child(sign(icons::LAYERS)),
            ),
        )
}

/// The flights that took off at the place pressed, to open one of them
fn listed(atlas: &Rc<Atlas>, tabs: &Rc<Tabs>) -> AnyElement {
    let (here, pointed, tabs) = (atlas.here, tabs.pointed, tabs.clone());
    dynamic(move || {
        let Here { of, at } = here.get()?;
        on_key("escape", move |_| here.set(None));
        cleanup(move || pointed.set(None));
        let rows = of.iter().map(|entry| {
            let (opened, tabs) = (entry.clone(), tabs.clone());
            let (id, pointed) = (entry.id, tabs.pointed);
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .h(px(44.0))
                .px(px(12.0))
                .label(entry.title.clone())
                .hover(|s| s.bg(hover()))
                .on_mouse_enter(move |_: &MouseEvent| pointed.set(Some(id)))
                .on_mouse_leave(move |_: &MouseEvent| pointed.set(None))
                .on_click(move || {
                    here.set(None);
                    tabs.open(&opened, false);
                })
                .child(mark(entry, 36.0))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(text(entry.title.clone()).number_of_lines(1u32))
                        .child(small(entry.subtitle(true)).number_of_lines(1u32)),
                )
        });
        let list = floating(view())
            .test_id("here")
            .w(px(270.0))
            .max_h(px(320.0))
            .py(px(5.0))
            .child(
                small(format!("{} here", count(of.len())))
                    .px(px(12.0))
                    .py(px(5.0)),
            )
            .child(
                scroll()
                    .flex_shrink_1()
                    .child(view().children(rows.collect::<Vec<_>>())),
            );
        let list = overlay()
            .anchor_point(move || at)
            .placement(Placement::Right)
            .align(Align::Start)
            .on_press_outside(move |_: &Point<Points>| here.set(None))
            .child(list);
        Some(list.into_element())
    })
    .into_element()
}

#[cfg(test)]
mod tests {
    use dronerefly_library::FlightRow;

    use super::*;

    fn at(place: &str) -> Rc<Entry> {
        let row = FlightRow {
            place: Some(place.to_owned()),
            ..FlightRow::default()
        };
        Rc::new(Entry::new(0, row))
    }

    #[test]
    fn a_mark_has_the_town_most_of_its_flights_are_at() {
        let of = [
            at("Boulder, Colorado"),
            at("Lyons, Colorado"),
            at("Boulder, United States"),
            at(""),
        ];
        assert_eq!(name(&of).as_deref(), Some("Boulder"));
        assert_eq!(name(&of[3..]), None);
        // As many of each: always the same one
        assert_eq!(name(&of[..2]), name(&[of[1].clone(), of[0].clone()]));
    }

    #[test]
    fn a_field_is_one_place_and_two_towns_are_not() {
        assert!(is_place(&[[45.0, 7.0], [45.001, 7.001]]));
        assert!(!is_place(&[[45.0, 7.0], [45.0, 7.01]]));
        // On both sides of the antimeridian
        assert!(is_place(&[[10.0, 179.9999], [10.0, -179.9999]]));
        assert!(!is_place(&[]));
    }

    #[test]
    fn what_is_in_sight_goes_across_the_antimeridian() {
        // The whole world, however wide the view
        let world = around([0.5, 0.5], [0.8, 0.8]);
        assert_eq!((world.west, world.east), (-180.0, 180.0));
        assert!(world.contains([80.0, 179.0]) && world.contains([-80.0, -179.0]));
        // Over Fiji
        let fiji = around([0.999, 0.55], [0.01, 0.01]);
        assert!(fiji.west > fiji.east);
        assert!(fiji.contains([-17.7, 178.0]) && fiji.contains([-17.7, -179.0]));
        assert!(!fiji.contains([-17.7, 170.0]) && !fiji.contains([17.7, 178.0]));
    }

    #[test]
    fn marks_never_cover_each_other() {
        assert!(size_of(1) < size_of(2) && size_of(2) < size_of(50));
        assert!(size_of(100_000) * 2.0 <= APART);
    }

    #[test]
    fn a_track_is_near_all_along() {
        let (from, to) = ([0.0, 0.0], [100.0, 0.0]);
        assert_eq!(from_segment([50.0, 4.0], from, to), 4.0);
        assert_eq!(from_segment([-3.0, 4.0], from, to), 5.0);
        assert_eq!(from_segment([3.0, 4.0], from, from), 5.0);
    }
}
