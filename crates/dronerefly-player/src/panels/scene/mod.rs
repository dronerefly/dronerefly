//! The map's scene: the land around the camera from elevation tiles, with aerial imagery or the
//! map painted from vector tiles draped on it, the buildings near where it looks, the track at
//! its height and the aircraft as it was turned, drawn by `dronerefly-map` into an image of its
//! own. As on web maps, the tiles are chosen from the camera each frame, fetched as the view
//! needs them, the nearest first, and forgotten once no longer seen: the view starts over the
//! flight and goes anywhere, the land fading into the background toward the horizon. The
//! camera is the map's view's (`dronerefly_map::View`), moved by what the user does here: a
//! drag pans, the wheel or a pinch zooms toward the pointer, and a drag with Shift, Ctrl or
//! Cmd, or with the right button, turns and tilts, never under the land. This scene sets the
//! cameras of the flight on it. The follow camera stays on the aircraft and turns with it:
//! there a drag turns and tilts; the FPV camera is the aircraft's, a drag looking around from
//! its place until it is let go, when the view turns back to where the camera looked. The map
//! in 2D is the same scene with the camera tilted all the way up, looking straight down: as it
//! nears the top the buildings sink into the ground and the curtain under the track fades. The
//! user tilts to it and away from it as to any tilt.
//!
//! The scene is measured as the 2D map is, in Web Mercator, in meters at the scale of where the
//! camera looks: its frame is set there again each frame, the land, the buildings and the track
//! each in a frame of their own placed in it, and heights are above the sea. The tiles are the
//! world's, not the flight's: they stay from one flight to the next.
//!
//! The land's heights are those of its tiles, as drawn: the curtain's foot, the home point and
//! the names stand on the land drawn there, else on the tiles kept along the track, and are
//! placed again as it changes. The flight shows once the land at its takeoff came, which its
//! heights are above; the map shows from the first frame.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use dronerefly_flight_map::{Flown, Look, Photos, Pose, Shot};
use dronerefly_map::camera::{LOWEST, TOP};
use dronerefly_map::geo::Local;
use dronerefly_map::globe::{self, Globe};
use dronerefly_map::math;
use dronerefly_map::store::{Skin, Sources, Store};
use dronerefly_map::tiles::Sight;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::view::{ease_in_out, FLAT, NEAREST, SWITCH};
use dronerefly_map::{
    Frame, Gestures, Grip, LineLayer, LineShown, Model, ModelLayer, OrbitCamera, PathPoint,
    SymbolLayer, View,
};
use dronerefly_map_wgpu::Renderer;
use dronerefly_model::FlightLog;
use egui::{CursorIcon, Pos2, Rect, Sense, Ui};

use super::map::{Basemap, MapCamera, TileServer};
use crate::theme;

mod captures;
mod gestures;
mod labels;
mod look;
mod overlay;
pub(crate) mod platform;
mod traffic;

/// How far the land goes from the camera's target before it is gone into the background, in
/// times the camera's distance, and in meters at the least and at the most; and where it
/// starts to fade, in shares of that and in times the distance at the least: never in view from
/// the top
const HORIZON: (f32, f32, f32) = (14.0, 4000.0, 100_000_000.0);
const FADE: (f32, f32) = (0.3, 1.2);
/// Seconds the follow camera takes to turn most of the way to the aircraft's heading: it
/// follows the turns without the jitter of the heading
const TURN_LAG: f32 = 0.5;
/// The farthest the follow camera starts from the aircraft, in meters
const FOLLOW_DISTANCE: f32 = 200.0;
/// Meters ahead of the aircraft the FPV camera looks at, and its tilt down where the log has no
/// gimbal; its steepest tilt down, short of the top, where the scene would flatten as a 2D map
const FPV_AHEAD: f32 = 100.0;
/// The field of view on the height of the view: a drag of the view's height turns it by as much
const FOV_PER_POINT: f32 = dronerefly_map::FOV_Y;
const FPV_PITCH: f32 = 0.1;
const FPV_STEEPEST: f32 = TOP - 2.0 * FLAT;
/// Meters the FPV camera keeps above the land under it, where the aircraft would be under it
const FPV_CLEARANCE: f32 = 1.5;
/// Seconds the FPV view takes to turn most of the way back to the aircraft's camera once let go
const FPV_BACK: f32 = 0.12;
/// Meters the pilot stands behind the takeoff, against the aircraft's heading there, and the
/// height of their eyes above the land
const PILOT_BACK: f32 = 8.0;
const PILOT_EYES: f32 = 1.7;
/// The aircraft's width from the pilot's eyes, in meters: as wide as a folding DJI aircraft
/// with its propellers, seen at its size
const AIRCRAFT_WIDTH: f32 = 0.45;
/// Radians under the top where the curtain starts to fade and the flight to sink onto the land
const FLATTEN: f32 = 0.25;
/// Photos sunk toward the land: the photos, how high they stand, from 0 to 1, and as drawn
type Sunk = (Arc<[Shot]>, f32, Arc<[Shot]>);

/// A height above the sea as drawn `risen` from the `floor` under it, from 0 on it to 1 at it
fn sink(height: f32, floor: f32, risen: f32) -> f32 {
    floor + (height - floor) * risen
}

/// How flat the scene is drawn for a tilt: 0 as it stands, 1 from the top, as a 2D map
fn flatness(pitch: f32) -> f32 {
    let t = ((pitch - (TOP - FLATTEN)) / (FLATTEN - FLAT)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Seconds the buildings take to rise from the ground, or to sink into it
const RISE: f32 = 0.8;
/// The meters per point at the target beyond which the buildings are specks, sunk and not
/// fetched: about the zoom 13 of web maps in middle latitudes, 3.8 km away in a view 640 points
/// high, looking straight down
const BUILDINGS_SCALE: f32 = 5.0;

/// How far the buildings have risen, from how far into their rise they are: fast, then slowing
/// down to their heights
fn rise(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The 3D view's state between frames
pub struct SceneView {
    /// Names its image in the renderer
    id: u64,
    elevation: Option<TileServer>,
    imagery: Option<TileServer>,
    /// The vector tiles, for the buildings
    vector: Option<TileServer>,
    /// Whether the buildings are shown, and how far they have risen since they were shown, or sunk
    /// since they were hidden, from 0 to 1
    pub show_buildings: bool,
    risen: f32,
    /// Whether the view is near enough for the buildings, as last drawn
    buildings_near: bool,
    /// What the land is painted with
    pub basemap: Basemap,
    /// The tiles of the land around the camera, and its buildings, each with how far it has
    /// risen since it came, from 0 to 1
    store: Store,
    /// The flight opened, and its layer over the map: none without a position
    opened: Option<Arc<FlightLog>>,
    flight: Option<Flown>,
    /// Whether the user moved the camera since the flight was opened: else it flies to the
    /// flight once it is drawn
    moved: bool,
    /// Whether the flight was opened with the map, nothing shown before it: the camera is set
    /// on it at once, rather than flying there from where the map was
    opening: bool,
    /// The map's view: its camera, and what moves it
    map: View,
    /// How the camera moves with the aircraft, and the mode its camera was last set for
    pub mode: MapCamera,
    applied: MapCamera,
    /// The follow camera's heading, smoothed, and how far the user turned it from there
    heading: Option<f32>,
    offset: f32,
    /// The names of the map, as they were in the last frames
    labels: dronerefly_map::labels::Labels,
    /// Whether the camera is asked to go to the whole track
    fit: bool,
    /// How much the track, its curtain and the aircraft show, from 0 to 1: they fade out on
    /// the way into the aircraft's camera, and in on the way out
    outside: f32,
    /// How much the curtain under the track shows, from 0 to 1: it fades out on the way to
    /// the pilot's place, where it would stand between the pilot and the aircraft
    curtained: f32,
    /// In the FPV, how far a drag turned the view from the aircraft's camera, right and down,
    /// in radians: back to none once let go
    look: [f32; 2],
    /// The photos as last drawn sunk toward the land
    sunk_shots: Option<Sunk>,
    /// The flight's models, in the theme's colors they were made in
    models: Look,
}

impl SceneView {
    pub fn new(
        ctx: &egui::Context,
        elevation: Option<TileServer>,
        imagery: Option<TileServer>,
        vector: Option<TileServer>,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        SceneView {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            elevation,
            imagery,
            vector,
            show_buildings: true,
            risen: 1.0,
            buildings_near: true,
            basemap: Basemap::default(),
            store: Store::new(platform::ViewerPlatform::of(ctx)),
            opened: None,
            flight: None,
            moved: false,
            opening: false,
            map: View::new(),
            mode: MapCamera::default(),
            applied: MapCamera::default(),
            heading: None,
            offset: 0.0,
            labels: dronerefly_map::labels::Labels::new(labels::typeface()),
            fit: false,
            outside: 1.0,
            sunk_shots: None,
            models: Look::new(look::colors()),
            curtained: 1.0,
            look: [0.0; 2],
        }
    }

    /// The photos sunk toward the land under them as the flight is, `risen` from 0 on it to 1
    /// at their heights: the same ones while they stand as high, so that the scene is drawn
    /// again only as they move
    fn sunk_shots(&mut self, shots: Arc<[Shot]>, risen: f32) -> Arc<[Shot]> {
        if risen >= 1.0 {
            self.sunk_shots = None;
            return shots;
        }
        if let Some((of, at, sunk)) = &self.sunk_shots {
            if Arc::ptr_eq(of, &shots) && *at == risen {
                return sunk.clone();
            }
        }
        let sunk: Arc<[Shot]> = shots
            .iter()
            .map(|shot| Shot {
                position: [
                    shot.position[0],
                    shot.position[1],
                    sink(shot.position[2], shot.floor, risen),
                ],
                ..*shot
            })
            .collect();
        self.sunk_shots = Some((shots, risen, sunk.clone()));
        sunk
    }

    /// Whether the camera looks straight down, as a 2D map, or is going there
    pub(super) fn is_flat(&self) -> bool {
        self.map.is_flat()
    }

    /// Straight down and north up as a 2D map, or tilted, at once. The FPV and pilot cameras
    /// are someone's eyes: 2D leaves them for the free one.
    pub(super) fn set_flat(&mut self, flat: bool) {
        self.map.set_flat(flat);
        if flat && self.mode.from_eyes() {
            self.mode = MapCamera::Free;
        }
    }

    /// To 2D or to 3D, the camera tilting from where it is: to the top and north up, or down
    /// from the top. The FPV and pilot cameras are someone's eyes: 2D leaves them for the free
    /// one.
    pub(super) fn glide_flat(&mut self, flat: bool) {
        self.map.glide_flat(flat);
        if flat && self.mode.from_eyes() {
            self.mode = MapCamera::Free;
        }
    }

    /// Where the camera looks, in radians clockwise from the north
    pub(super) fn heading(&self) -> Option<f32> {
        self.map.heading()
    }

    /// The camera turning north up, as tilted as it is. The follow and FPV cameras turn with
    /// the aircraft: north up leaves them for the free one.
    pub(super) fn face_north(&mut self) {
        if self.map.camera().is_none() {
            return;
        }
        self.mode = MapCamera::Free;
        self.map.face_north();
    }

    /// Nearer for a factor below 1, further above, as the zoom buttons of web maps: in a short
    /// glide, from where the last step goes when steps come one after the other
    pub(super) fn zoom_by(&mut self, factor: f32) {
        self.map.zoom_by(factor);
    }

    /// The imagery draped on the land
    pub(super) fn imagery(&self) -> Option<&TileServer> {
        self.imagery.as_ref()
    }

    /// Another imagery, or none: its tiles come as the view needs them
    pub(super) fn set_imagery(&mut self, imagery: Option<TileServer>) {
        if imagery != self.imagery {
            self.imagery = imagery;
            self.store.clear_imagery();
        }
    }

    /// Other vector tiles, or none: the map and the buildings made of them again as they come
    pub(super) fn set_vector(&mut self, vector: Option<TileServer>) {
        if vector != self.vector {
            self.vector = vector;
            self.store.clear_vectors();
        }
    }

    /// The vector tiles of the map and the buildings
    pub(super) fn vector(&self) -> Option<&TileServer> {
        self.vector.as_ref()
    }

    /// Whether the ground of the flight, tiles or buildings are on their way
    pub fn is_loading(&self) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|flight| flight.takeoff().is_none())
            || self.store.is_busy()
            || self.is_moving()
            || self.map.is_gliding()
            || self.map.is_flying()
            || self.fit
    }

    /// Whether the buildings stand: shown, at any tilt; they rise and
    /// sink only as they are switched
    fn buildings_up(&self) -> bool {
        self.show_buildings
    }

    /// Whether buildings are rising or sinking
    fn is_moving(&self) -> bool {
        let up = self.buildings_up();
        let target = if up { 1.0 } else { 0.0 };
        self.risen != target
            || up
                && self.store.standing().any(|built| {
                    // Rising near, sinking from too high
                    if self.buildings_near {
                        built.risen < 1.0
                    } else {
                        built.risen > 0.0
                    }
                })
    }

    /// Back to the view of the whole track, in 2D or tilted as it was, the camera free again:
    /// flying there from where it is
    pub fn reset_camera(&mut self) {
        self.map.hold();
        self.fit = self.map.camera().is_some();
        self.mode = MapCamera::Free;
    }

    /// Whether the land can be painted as a map: with vector tiles to paint it from
    pub(super) fn has_map(&self) -> bool {
        self.vector.is_some()
    }

    /// Whether the land is painted as a map: asked for, with vector tiles to paint it from
    fn is_map(&self) -> bool {
        self.basemap == Basemap::Map && self.vector.is_some()
    }

    /// The servers whose tiles the scene shows, for their credits: the imagery unless the land
    /// is a map, and the vector tiles once the map or buildings come from them
    pub fn servers(&self) -> Vec<&TileServer> {
        let map = self.is_map();
        let vector = self.vector.as_ref().filter(|_| self.store.has_vectors());
        self.imagery
            .iter()
            .filter(|_| !map)
            .chain(self.elevation.iter())
            .chain(vector)
            .collect()
    }
}

/// Gives the 3D view its renderer, with the render state of egui's wgpu backend
pub fn install_renderer(render_state: &egui_wgpu::RenderState) {
    let renderer = Renderer::new(
        &render_state.device,
        &render_state.queue,
        render_state.target_format,
    );
    render_state
        .renderer
        .write()
        .callback_resources
        .insert(renderer);
}

/// What the 3D view is given each frame
pub struct Input<'a> {
    /// The flight over the map; none: the map alone
    pub flight: Option<&'a Arc<FlightLog>>,
    /// The track's points, and a key that changes with them
    pub path: &'a dyn Fn() -> Vec<PathPoint>,
    pub path_key: u64,
    pub playhead: f64,
    /// Whether the playhead moves on its own
    pub playing: bool,
    /// How much of the track is drawn, and can be picked
    pub shown: LineShown,
    /// The nearby obstacles around the aircraft, their distances in these units; none hidden
    pub obstacles: Option<crate::units::Units>,
    /// The manned aircraft around, their values in these units; none hidden
    pub traffic: Option<crate::units::Units>,
    /// The camera at the playhead: its pinhole on the aircraft, and a badge by it while it
    /// records, with the time it has been recording
    pub camera: bool,
    /// The photos taken, as pinholes near and as marks on the track from far
    pub photos: bool,
}

/// Draws the scene in `rect`: the map, and the flight over it when there is one; gives the time
/// of the track's point the user clicked
#[profiling::function]
pub fn ui(ui: &mut Ui, view: &mut SceneView, rect: Rect, input: &Input) -> Option<f64> {
    let same = match (&view.opened, input.flight) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !same {
        // Another flight: the camera flies to it once it is placed; closed, the map stays
        view.opened = input.flight.cloned();
        view.flight = input.flight.and_then(Flown::of);
        view.moved = false;
        view.opening = view.map.camera().is_none();
        view.store.forget_along();
    }
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter().with_clip_rect(rect);
    // The flight out of the view while it is drawn, back after
    let mut flight = view.flight.take();
    let gestures = gestures::read(ui, &response, rect);
    let on = On {
        rect,
        response: &response,
        painter: &painter,
    };
    let picked = draw(ui, view, flight.as_mut(), input, &gestures, &on);
    view.flight = flight;
    picked
}

/// Where the scene is drawn in the host's frame
struct On<'a> {
    rect: Rect,
    response: &'a egui::Response,
    painter: &'a egui::Painter,
}

/// Draws the map and the flight over it; gives the time of the track's point the user clicked.
/// The camera moves from `gestures` alone: egui is asked nothing of what the user did but what
/// was clicked, once all is drawn.
fn draw(
    ui: &mut Ui,
    view: &mut SceneView,
    mut flight: Option<&mut Flown>,
    input: &Input,
    gestures: &Gestures,
    on: &On,
) -> Option<f64> {
    let On {
        rect,
        response,
        painter,
    } = *on;
    let (now, dt) = (gestures.now, gestures.dt);
    // Whether something still moves by itself: the view is to be drawn again
    let mut again = false;
    view.store.begin(now);
    // The land along the track, whatever the view; once the takeoff's came, the flight is
    // drawn, and the camera flies to it, unless the user moved it
    let placed = flight.as_mut().is_some_and(|flight| {
        profiling::scope!("keep_land");
        flight.keep_land(
            &mut view.store,
            view.elevation.as_ref(),
            input.path_key,
            input.path,
        )
    });
    if placed && view.map.camera().is_some() && !view.moved {
        view.fit = true;
    }
    let track = flight.as_mut().map(|flight| {
        profiling::scope!("track");
        flight.track(&view.store, input.path_key, input.path)
    });
    let shots = flight
        .as_mut()
        .zip(track.as_ref())
        .filter(|_| input.photos)
        .map(|(flight, track)| flight.shots(&view.store, track))
        .filter(|shots| !shots.is_empty());
    let flight = flight.map(|flight| &*flight);
    // As on web maps: a drag pans, and turns and tilts with a modifier or another button, up to
    // the top where the map is in 2D. Locked on the aircraft, the camera doesn't pan: every
    // drag turns it around the aircraft.
    let free = view.mode == MapCamera::Free;
    // In the aircraft's place, or the pilot's: a drag looks around from there
    let fpv = view.mode == MapCamera::Fpv;
    let eyes = view.mode.from_eyes();
    let grip = match (eyes, free) {
        (true, _) => Grip::Eyes,
        (false, true) => Grip::Free,
        (false, false) => Grip::Held,
    };
    let size = rect.size();
    // A new camera in the flight's frame, or around 0° north and 0° east without one; else the
    // frame where the camera looks
    let local = view.map.begin(gestures, grip, [size.x, size.y], || {
        flight.map_or_else(Local::default, Flown::local)
    });
    let farthest = view.map.farthest();
    let store = &view.store;
    // The land at a place of the world, and under a point of the view: none where it isn't
    // there yet
    let land = |world: [f64; 2]| store.land_at(world);
    let land_under = |east: f64, north: f64| store.land_at(local.to_world(east, north));
    // The whole track, or the flight's area until it is drawn: tilted, or straight down where
    // the map is in 2D. Without a flight, the whole world straight down.
    let whole = || match (flight, &track) {
        (Some(flight), Some(track)) => flight.fit(&local, track, &land_under),
        _ => {
            let [east, north] = local.to_local(0.0, 0.0);
            OrbitCamera::top([east, north, 0.0], farthest)
        }
    };
    // Where the land isn't there yet, nothing stands in the way
    let land_at = |point: [f32; 3]| {
        land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(f32::NEG_INFINITY)
    };
    view.map.start(whole);
    // The map going from 2D to 3D or back: no move of the user's
    let still = view.map.is_gliding();
    // A move of the user's stops the camera's flight where it is
    if view.map.handle(&land) {
        view.moved = true;
        view.opening = false;
    }
    if !eyes {
        view.look = [0.0; 2];
    } else if let (Some((_, delta)), false) = (gestures.drag, still) {
        // Looking around from where the eyes are: the land follows the pointer
        let per_point = FOV_PER_POINT / size.y.max(1.0);
        view.look[0] = (view.look[0] - delta[0] * per_point)
            .clamp(-std::f32::consts::PI, std::f32::consts::PI);
        view.look[1] = (view.look[1] - delta[1] * per_point).clamp(-TOP, TOP);
    } else if view.look != [0.0; 2] {
        // Let go: back to where its camera looks, or to the aircraft
        let keep = (-dt / FPV_BACK).exp();
        view.look = view
            .look
            .map(|a| if a.abs() < 1e-3 { 0.0 } else { a * keep });
        again = true;
    }
    // The whole track, in the free camera only: the others stay on the aircraft until the user
    // leaves them from the controls
    if gestures.double_click && free && !still {
        view.map.keep_dimension();
        view.fit = true;
    }
    if std::mem::take(&mut view.fit) {
        if std::mem::take(&mut view.opening) {
            view.map.show(whole());
        } else {
            view.map.fly_to(whole());
        }
    }
    view.map.animate();

    // The flight at the playhead, once it is placed on the land: in its track's frame for
    // its layer, in the view's for the camera
    let flown = flight.zip(track.as_ref());
    let mut pose =
        flown.and_then(|(flight, track)| flight.pose(&view.store, track, input.playhead));
    let home = flown.and_then(|(flight, track)| flight.home(&view.store, track, input.playhead));
    // The nearby obstacles as arcs of the aircraft, but from its own camera
    let obstacles = input
        .obstacles
        .filter(|_| view.mode != MapCamera::Fpv)
        .zip(flight)
        .map(|(units, flight)| (units, look::obstacles_at(&flight.log, input.playhead)));
    // The camera in red while it records
    let recordings = flight
        .map(|flight| flight.log.recordings())
        .unwrap_or_default();
    if let Some(pose) = &mut pose {
        pose.recording = recordings.iter().any(|r| r.span.contains(&input.playhead));
    }
    if let (Some(pose), Some((_, sides))) = (&mut pose, &obstacles) {
        pose.obstacles = sides.map(|side| side.map(|(_, color)| color.to_srgba_unmultiplied()));
    }
    let aircraft = pose.zip(track.as_ref()).map(|(mut pose, track)| {
        pose.position = local.place(&track.origin).apply(pose.position);
        pose
    });
    if view.applied != view.mode {
        // The camera of the new mode, from where the old one left it, the view easing there.
        // The free camera stays where the view is: nothing to ease, and easing between two
        // targets of the same view would move the eye in and out on the way
        view.map.stop_flight();
        match view.mode {
            MapCamera::Free => view.map.free(&land),
            MapCamera::Fpv | MapCamera::Pilot => view.map.ease(),
            MapCamera::Follow => {
                view.map.ease();
                // Turning from where it looks: at the angle it is from the aircraft's heading,
                // from over the aircraft where eyes looked up at it
                if let Some(mut camera) = view.map.camera() {
                    camera.pitch = camera.pitch.max(LOWEST);
                    camera.distance = camera.distance.min(FOLLOW_DISTANCE);
                    view.map.set_camera(camera);
                }
                view.heading = aircraft.map(|pose| pose.yaw);
            }
        }
        view.applied = view.mode;
    }
    if let (Some(pose), true, Some(mut camera)) =
        (aircraft, view.mode != MapCamera::Free, view.map.camera())
    {
        camera.target = math::wide(pose.position);
        if view.mode == MapCamera::Follow && (still || camera.pitch >= TOP - FLAT) {
            // In 2D, or on the way: north up stays, the heading kept to turn from in 3D
            view.heading = Some(pose.yaw);
        } else if view.mode == MapCamera::Follow {
            let heading = view.heading.unwrap_or(pose.yaw);
            // What the user turned since the last frame turns the camera from the heading
            view.offset = camera.yaw - heading;
            let share = 1.0 - (-dt / TURN_LAG).exp();
            let next = dronerefly_map::camera::turn_toward(heading, pose.yaw, share);
            view.heading = Some(next);
            camera.yaw = (next + view.offset).rem_euclid(std::f32::consts::TAU);
            let left = dronerefly_map::camera::turn_toward(next, pose.yaw, 1.0) - next;
            if left.abs() > 1e-3 && left.abs() < std::f32::consts::TAU - 1e-3 {
                again = true;
            }
        }
        view.map.set_camera(camera);
    }
    // The free camera's target on the land: as a 2D map, and at rest where it is under it
    view.map.settle(&land);
    // In the aircraft's place, looking where its camera looks, else ahead of it
    if let (Some(pose), true) = (aircraft, fpv) {
        let (pitch, yaw) = pose
            .gimbal
            .map_or((FPV_PITCH, pose.yaw), |(pitch, yaw)| (-pitch, yaw));
        // Never under the land, where the log or the elevation is off: on it, where it was
        let at = pose.position;
        let eye = [at[0], at[1], at[2].max(land_at(at) + FPV_CLEARANCE)];
        view.map.set_camera(OrbitCamera::looking_from(
            math::wide(eye),
            (yaw + view.look[0]).rem_euclid(std::f32::consts::TAU),
            (pitch + view.look[1]).clamp(-FPV_STEEPEST, FPV_STEEPEST),
            FPV_AHEAD,
        ));
    }
    // Where the pilot stands: behind the takeoff, against the aircraft's heading there, on the
    // land, or on the takeoff's height until the land there came
    let pilot = flown
        .filter(|_| view.mode == MapCamera::Pilot)
        .and_then(|(flight, track)| {
            let first = track.points.first()?;
            let start = flight.pose(&view.store, track, first.t)?;
            let (east, north) = start.yaw.sin_cos();
            let [x, y, z] = first.position;
            let at = [x - east * PILOT_BACK, y - north * PILOT_BACK, z];
            let at = local.place(&track.origin).apply(at);
            let ground = Some(land_at(at)).filter(|h| h.is_finite());
            Some([at[0], at[1], ground.unwrap_or(start.floor) + PILOT_EYES])
        });
    // From the pilot's eyes, looking at the aircraft
    if let (Some(pose), Some(eye)) = (aircraft, pilot) {
        let to = math::between(math::wide(eye), math::wide(pose.position));
        let yaw = to[0].atan2(to[1]);
        let pitch = (-to[2]).atan2(to[0].hypot(to[1]));
        view.map.set_camera(OrbitCamera::looking_from(
            math::wide(eye),
            (yaw + view.look[0]).rem_euclid(std::f32::consts::TAU),
            (pitch + view.look[1]).clamp(-FPV_STEEPEST, FPV_STEEPEST),
            math::length(to).max(NEAREST),
        ));
    }
    // The camera the frame is drawn from: never under the land, eased from the last one where
    // it changed. The aircraft's own camera is where the aircraft was, only raised onto the
    // land.
    let camera = view.map.end(&land)?;
    again |= view.map.is_moving();
    // The track and the aircraft fade out on the way into the aircraft's place, in on the way
    // out, as long as the view takes
    let goal = if fpv { 0.0 } else { 1.0 };
    if view.outside != goal {
        let step = dt / SWITCH as f32;
        view.outside += (goal - view.outside).clamp(-step, step);
        again = true;
    }
    let outside = ease_in_out(f64::from(view.outside)) as f32;
    // The curtain, out of the pilot's sight as long as the view takes to come there
    let goal = if view.mode == MapCamera::Pilot {
        0.0
    } else {
        1.0
    };
    if view.curtained != goal {
        let step = dt / SWITCH as f32;
        view.curtained += (goal - view.curtained).clamp(-step, step);
        again = true;
    }
    let curtained = ease_in_out(f64::from(view.curtained)) as f32;
    // In the aircraft's place, once the view has come there
    let inside = fpv && view.outside <= 0.0;
    // Near the top the scene flattens into a 2D map
    let stands = if inside {
        1.0
    } else {
        1.0 - flatness(camera.pitch)
    };
    // And the flight sinks onto the land under it: drawn at its heights from the top, it would
    // slide over the land as the view moves, but over its place at the middle of the view
    let sunk = |mut pose: Pose| {
        pose.position[2] = sink(pose.position[2], pose.floor, stands);
        pose
    };
    let shots = shots.map(|shots| view.sunk_shots(shots, stands));

    // Seen from too high, the buildings are specks: they sink, and none is fetched. Those
    // built are kept, to rise again as the view comes near
    view.buildings_near = camera.meters_per_point(size.y) <= BUILDINGS_SCALE;
    // The buildings rise as they come and as they are shown, and sink as they are hidden
    if view.is_moving() {
        let step = dt / RISE;
        let target = if view.buildings_up() { 1.0 } else { 0.0 };
        view.risen += (target - view.risen).clamp(-step, step);
        let towards = if view.buildings_near { step } else { -step };
        for built in view.store.standing_mut() {
            built.risen = (built.risen + towards).clamp(0.0, 1.0);
        }
        again = true;
    }

    let pixels_per_point = ui.ctx().pixels_per_point();
    let pixels = [
        (size.x * pixels_per_point).round().max(1.0) as u32,
        (size.y * pixels_per_point).round().max(1.0) as u32,
    ];
    // The land the camera sees, painted with the map or imagery, and the buildings near it
    let palette = if theme::palette().dark {
        Palette::Dark
    } else {
        Palette::Light
    };
    let map = view.is_map().then_some(palette);
    let skin = match (map, &view.vector, &view.imagery) {
        (Some(palette), Some(server), _) => Skin::Map(server, palette, pixels_per_point),
        (None, _, Some(server)) => Skin::Imagery(server),
        _ => Skin::Bare,
    };
    let sources = Sources {
        elevation: view.elevation.as_ref(),
        skin,
    };
    let fog = fog(&camera);
    // Far out, the globe, which turns into Mercator as the view nears zoom 12
    let globe = Globe {
        local,
        transition: globe::transition(&local, camera.meters_per_point(size.y)),
        at: [camera.target[0], camera.target[1]],
    };
    let sight = Sight {
        camera: &camera,
        size: pixels,
        local: &local,
        reach: fog[1],
        globe: globe.transition,
    };
    let land = {
        profiling::scope!("land");
        view.store.land(&sight, &sources)
    };
    if let (Some(vector), true) = (&view.vector, view.show_buildings && view.buildings_near) {
        profiling::scope!("buildings");
        view.store
            .raise(&local, &camera, vector, view.elevation.as_ref());
    }
    let names = if map.is_some() {
        view.store.labels(&land)
    } else {
        Vec::new()
    };
    // From the aircraft, the view as from its camera: no track
    let shown = if inside {
        LineShown::Hidden
    } else {
        input.shown
    };
    // The photos the track shows, the last one taken in full: pinholes near, marks from far,
    // none from the aircraft's own camera
    let photos = shots.filter(|_| !inside).map(|shots| {
        let range = captures::shown(&shots, shown);
        Photos {
            last: captures::last(&shots, &range, input.playhead),
            shown: range,
            shots,
        }
    });
    // Near, or the photos far apart; never on the globe
    let pinholes = globe.transition <= 0.0
        && photos.as_ref().is_some_and(|photos| {
            captures::pinholes(
                &photos.shots,
                &photos.shown,
                camera.meters_per_point(size.y),
            )
        });
    // The flight's models, in the frame of its track: the photos as pinholes first, under the
    // home point and the aircraft. From the pilot's eyes, at their sizes.
    if view.models.colors() != look::colors() {
        view.models = Look::new(look::colors());
    }
    let model_pixels = look::MODEL_POINTS * pixels_per_point;
    let real = (view.mode == MapCamera::Pilot).then_some(AIRCRAFT_WIDTH);
    let model_size = look::size(model_pixels, real);
    let models: Vec<ModelLayer> = track
        .iter()
        .flat_map(|track| {
            let photos = photos
                .as_ref()
                .filter(|_| pinholes)
                .map(|photos| view.models.photos(photos, model_size, outside));
            let home = home.map(|at| view.models.home(at, model_pixels));
            // Not in its own camera's view; its camera's pinhole with the camera
            let aircraft = pose.filter(|_| !inside).map(|mut pose| {
                if !input.camera {
                    pose.gimbal = None;
                }
                view.models.aircraft(&sunk(pose), model_size)
            });
            let flight: Arc<[Model]> = home.into_iter().chain(aircraft).collect();
            photos
                .into_iter()
                .chain((!flight.is_empty()).then_some(flight))
                .map(|models| ModelLayer {
                    origin: track.origin,
                    models,
                })
        })
        .collect();
    // From far, where pinholes would pile up, the photos as marks on the track
    let symbols: Vec<SymbolLayer> = track
        .iter()
        .zip(photos.as_ref().filter(|_| !pinholes))
        .map(|(track, photos)| SymbolLayer {
            origin: track.origin,
            symbols: view.models.marks(photos, pixels_per_point),
        })
        .collect();
    let frame = Frame {
        // The track, sunk onto the land seen from the top, without its curtain from the
        // aircraft's own camera
        lines: track
            .iter()
            .map(|track| LineLayer {
                line: track.clone(),
                shown,
                style: {
                    let mut style = look::track(pixels_per_point);
                    style.curtain_shown = if inside {
                        0.0
                    } else {
                        stands * outside * curtained
                    };
                    style.shown = outside;
                    style.risen = stands;
                    style
                },
            })
            .collect(),
        models,
        symbols,
        fog: Some(fog),
        local,
        map,
        land,
        buildings: view
            .store
            .standing()
            .filter(|built| !built.buildings.mesh.indices.is_empty())
            .map(|built| {
                let risen = rise(built.risen.min(view.risen));
                (built.buildings.clone(), risen)
            })
            .filter(|(_, risen)| *risen > 0.0)
            .collect(),
        camera,
        size: pixels,
        globe: globe.transition,
        style: {
            let mut style = look::style();
            // Over the imagery, the land seen from the air under its sky; from far, the globe
            // in black space among the stars, its air a band around it
            if map.is_none() {
                style.sky = Some(look::sky(pixels_per_point));
            }
            style
        },
    };
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        SceneCallback {
            id: view.id,
            host_frame: ui.ctx().cumulative_pass_nr(),
            frame,
        },
    ));

    if let Some(palette) = map {
        let height = |world: [f64; 2]| view.store.land_at(world);
        profiling::scope!("labels");
        let fading = labels::draw(
            &mut view.labels,
            painter,
            rect,
            view.id,
            &camera,
            &globe,
            &height,
            fog,
            palette,
            &names,
            now,
        );
        again |= fading;
    }
    if again {
        ui.ctx().request_repaint();
    }
    if gestures.drag.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    // The video the camera records, by its pinhole, but from its own view
    let recording = recordings
        .iter()
        .find(|r| r.span.contains(&input.playhead))
        .filter(|_| input.camera && !inside && globe.transition <= 0.0);
    let aircraft = aircraft.map(sunk);
    if let (Some(recording), Some(pose)) = (recording, &aircraft) {
        // Its dot blinks while the playback runs, as a recorder's light
        let lit = !input.playing || now.fract() < 0.5;
        if input.playing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        overlay::recording(painter, rect, &camera, pose, recording, input.playhead, lit);
    }

    // The distances of the nearby obstacles, by their arcs
    if let (Some((units, sides)), Some(pose), false) = (obstacles, aircraft, inside) {
        // Near the aircraft only, off the globe
        if globe.transition <= 0.0 {
            overlay::obstacles(ui, painter, rect, &camera, &pose, &sides, units);
        }
    }

    // The manned aircraft around
    let placed = flight.and_then(|flight| Some((flight, flight.takeoff()?)));
    if let (Some(units), Some((flight, height))) = (input.traffic, placed) {
        let planes = traffic::planes(&flight.log, input.playhead);
        traffic::draw(ui, painter, rect, &camera, &globe, height, &planes, units);
    }

    let pointer = response
        .interact_pointer_pos()
        .filter(|_| response.clicked());
    let hover = response.hover_pos().filter(|_| !response.dragged());
    let track = track?;
    // A photo first, then the track around it
    let picked = |at: Pos2| {
        photos
            .as_ref()
            .and_then(|photos| captures::pick(&camera, &globe, &track, photos, rect, at))
            .or_else(|| overlay::pick(&camera, &globe, &track, rect, at, shown, stands))
    };
    if let Some(at) = pointer {
        return picked(at);
    }
    if hover.and_then(picked).is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    None
}

/// The two distances from the camera's target between which the land fades into the
/// background: farther as the camera goes up, never nearer than the horizon the eye sees, so
/// that the air fades the land, not the end of it
fn fog(camera: &OrbitCamera) -> [f32; 2] {
    let (times, least, most) = HORIZON;
    let height = f64::from(camera.distance * camera.pitch.sin().max(0.0));
    let horizon = (2.0 * dronerefly_map::geo::EARTH_RADIUS * height).sqrt() as f32;
    let end = (camera.distance * times).max(horizon).clamp(least, most);
    [(end * FADE.0).max(camera.distance * FADE.1).min(end), end]
}

/// Draws the scene's image in `prepare`, then copies it into egui's frame in `paint`
struct SceneCallback {
    id: u64,
    host_frame: u64,
    frame: Frame,
}

impl egui_wgpu::CallbackTrait for SceneCallback {
    #[profiling::function]
    fn prepare(
        &self,
        device: &egui_wgpu::wgpu::Device,
        queue: &egui_wgpu::wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut egui_wgpu::wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<egui_wgpu::wgpu::CommandBuffer> {
        // Put there by `install_map_renderer` when the host started
        if let Some(renderer) = resources.get_mut::<Renderer>() {
            renderer.prepare(
                device,
                queue,
                encoder,
                self.id,
                self.host_frame,
                &self.frame,
            );
        }
        Vec::new()
    }

    #[profiling::function]
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut egui_wgpu::wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<Renderer>() {
            renderer.paint(render_pass, self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_map::view::TILT;

    use super::*;

    fn view() -> SceneView {
        SceneView::new(&egui::Context::default(), None, None, None)
    }

    #[test]
    fn the_scene_flattens_as_the_camera_nears_the_top() {
        assert_eq!(flatness(TILT), 0.0);
        assert_eq!(flatness(TOP - FLATTEN), 0.0);
        assert_eq!(flatness(TOP), 1.0);
        let half = flatness(TOP - FLATTEN / 2.0);
        assert!(half > 0.3 && half < 0.7);
    }

    #[test]
    fn the_flight_sinks_onto_the_land_under_it_from_the_top() {
        // 100 meters over land at 500
        let height = |pitch: f32| sink(600.0, 500.0, 1.0 - flatness(pitch));
        assert_eq!(height(TILT), 600.0);
        assert_eq!(height(TOP), 500.0);
        let half = height(TOP - FLATTEN / 2.0);
        assert!(half > 530.0 && half < 570.0);
    }

    #[test]
    fn the_photos_sink_with_the_track_and_are_kept_while_they_stand_as_high() {
        let mut view = view();
        let shots: Arc<[Shot]> = Arc::from(vec![Shot {
            t: 0.0,
            position: [1.0, 2.0, 600.0],
            floor: 500.0,
            pitch: 0.0,
            heading: 0.0,
            attitude: [0.0; 3],
        }]);
        assert!(Arc::ptr_eq(&view.sunk_shots(shots.clone(), 1.0), &shots));
        let flat = view.sunk_shots(shots.clone(), 0.0);
        assert_eq!(flat[0].position, [1.0, 2.0, 500.0]);
        assert!(Arc::ptr_eq(&view.sunk_shots(shots.clone(), 0.0), &flat));
        assert_eq!(view.sunk_shots(shots, 0.5)[0].position[2], 550.0);
    }

    #[test]
    fn the_land_goes_farther_as_the_camera_goes_up() {
        let near = fog(&OrbitCamera::fit([0.0; 3], 20.0));
        let far = fog(&OrbitCamera::top([0.0; 3], 20_000.0));
        assert!(near[1] >= HORIZON.1);
        assert!(far[1] > near[1] && far[1] <= HORIZON.2);
        // It fades out of the view from the top
        assert!(far[0] > 20_000.0);
        assert!(near[0] < near[1] && far[0] < far[1]);
    }

    #[test]
    fn the_land_goes_on_to_the_horizon_the_eye_sees() {
        // A kilometer away, looking down at 30°: the eye 500 m up sees 80 km away
        let camera = OrbitCamera {
            target: [0.0; 3],
            yaw: 0.0,
            pitch: 0.52,
            distance: 1000.0,
        };
        let [start, end] = fog(&camera);
        assert!(end > 75_000.0, "{end}");
        assert!(start < end);
    }

    #[test]
    fn the_map_in_2d_leaves_someone_s_eyes_for_the_free_camera() {
        let mut view = view();
        // Without a camera yet: as the next one will be
        assert!(!view.is_flat());
        view.set_flat(true);
        assert!(view.is_flat());
        let mut camera = OrbitCamera::top([0.0; 3], 100.0);
        (camera.pitch, camera.yaw) = (1.0, 1.0);
        view.map.set_camera(camera);
        assert!(!view.is_flat());
        // To 2D from the controls: the camera goes to the top, the FPV is left
        view.mode = MapCamera::Fpv;
        view.glide_flat(true);
        assert!(view.is_flat() && view.mode == MapCamera::Free);
        // And back at once, then to 2D at once: the pilot's eyes are left as well
        view.set_flat(false);
        assert!(!view.is_flat());
        view.mode = MapCamera::Pilot;
        view.set_flat(true);
        assert!(view.is_flat() && view.mode == MapCamera::Free);
        // The whole track again keeps the dimension, the camera flying there
        view.mode = MapCamera::Follow;
        view.reset_camera();
        assert!(view.is_flat() && view.fit && view.mode == MapCamera::Free);
    }

    #[test]
    fn the_compass_leaves_the_cameras_that_turn_with_the_aircraft() {
        let mut view = view();
        // No camera yet: nothing to turn
        view.mode = MapCamera::Follow;
        view.face_north();
        assert!(view.heading().is_none() && view.mode == MapCamera::Follow);
        let mut camera = OrbitCamera::top([0.0; 3], 100.0);
        (camera.yaw, camera.pitch) = (2.0, 0.9);
        view.map.set_camera(camera);
        view.face_north();
        assert_eq!(view.mode, MapCamera::Free);
        assert!(view.map.is_gliding() && !view.is_flat());
        // The aircraft's own camera too
        view.mode = MapCamera::Fpv;
        view.face_north();
        assert_eq!(view.mode, MapCamera::Free);
        // In 2D the follow camera stays, north up
        view.mode = MapCamera::Follow;
        view.glide_flat(true);
        assert_eq!(view.mode, MapCamera::Follow);
    }
}
