//! The map's scene: the land around the camera from elevation tiles, with aerial imagery or the
//! map painted from vector tiles draped on it, the buildings near where it looks, the track at
//! its height and the aircraft as it was turned, drawn by `dronerefly-map` into an image of its
//! own. As on web maps, the tiles are chosen from the camera each frame, fetched as the view
//! needs them, the nearest first, and forgotten once no longer seen: the view starts over the
//! flight and goes anywhere, the land fading into the background toward the horizon. The
//! camera is the map's view's (`dronerefly_map::View`), moved by what the user does here: a
//! drag pans, the wheel or a pinch zooms toward the pointer, and a drag with Shift, Ctrl or
//! Cmd, or with the right button, turns and tilts, never under the land. This scene gives
//! it its viewpoint on the flight: what it follows, or whose eyes it sees from. The follow
//! camera stays on the aircraft and turns with it: there a drag turns and tilts; the FPV camera
//! is the aircraft's, a drag looking around from its place until it is let go, when the view
//! turns back to where the camera looked; the pilot's looks at the aircraft from behind the
//! takeoff. The map in 2D is the same scene with the camera tilted all the way up, looking
//! straight down: as it nears the top the buildings sink into the ground and the curtain under
//! the track fades. The user tilts to it and away from it as to any tilt.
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

use dronerefly_flight_map::{Flown, Look, Photos, Pose, Shot, Taken};
use dronerefly_map::camera::TOP;
use dronerefly_map::geo::Local;
use dronerefly_map::globe;
use dronerefly_map::store::Store;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::view::{ease_in_out, FLAT, NEAREST, SWITCH};
use dronerefly_map::{
    Drawn, Frame, Gestures, Light, LineLayer, LineShown, Model, ModelLayer, ModelLook, OrbitCamera,
    PathPoint, Servers, View, Viewpoint, Viewport,
};
use dronerefly_map_wgpu::Renderer;
use dronerefly_model::{Airframe, Flight};
use egui::{CursorIcon, Pos2, Rect, Sense, Ui};

use super::map::{Basemap, Lighting, MapCamera, Projection, TileServer};

mod captures;
pub(crate) mod flights;
mod gestures;
mod labels;
mod look;
mod overlay;
pub(crate) mod platform;
mod traffic;

/// Whose eyes the view is seen from, for the map's view: the aircraft's camera's, the pilot's
const AIRCRAFT_EYES: u32 = 0;
const PILOT_EYES: u32 = 1;
/// The aircraft's width from the pilot's eyes, in meters: as wide as a folding DJI aircraft
/// with its propellers, seen at its size
const AIRCRAFT_WIDTH: f32 = 0.45;
/// Radians under the top where the curtain starts to fade and the flight to sink onto the land
const FLATTEN: f32 = 0.25;
/// The farthest zoom the aircraft around are drawn at, in tiles of 512 points: a view of 1000
/// points some 240 km across at 40° of latitude, the aircraft reported tens of kilometers from
/// the drone still apart in it
const TRAFFIC_FARTHEST: f64 = 8.0;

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

/// Names an image in the renderer, which all the maps share
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The 3D view's state between frames
pub struct SceneView {
    /// Names its image in the renderer
    id: u64,
    /// What the land is painted with
    basemap: Basemap,
    /// The flight opened, and its layer over the map: none without a position
    opened: Option<Arc<Flight>>,
    flight: Option<Flown>,
    /// Whether the user moved the camera since the flight was opened: else it flies to the
    /// flight once it is drawn
    moved: bool,
    /// Whether the flight was opened with the map, nothing shown before it: the camera is set
    /// on it at once, rather than flying there from where the map was
    opening: bool,
    /// The map's view: its camera and what moves it, its tiles, its buildings and its names
    map: View,
    /// How the camera moves with the aircraft
    pub mode: MapCamera,
    /// Whether the camera is asked to go to the whole track
    fit: bool,
    /// How much further than the whole track the steps of zoom asked for since it was, a factor of
    /// the distance: those of before the next frame, or before the flight is placed on its land,
    /// which the camera then goes to the track with
    zoomed: f32,
    /// How much the track, its curtain and the aircraft show, from 0 to 1: they fade out on
    /// the way into the aircraft's camera, and in on the way out
    outside: f32,
    /// How much the curtain under the track shows, from 0 to 1: it fades out on the way to
    /// the pilot's place, where it would stand between the pilot and the aircraft
    curtained: f32,
    /// The photos and the snapshots as last drawn sunk toward the land
    sunk_shots: [Option<Sunk>; 2],
    /// The flight's models, in the theme's colors they were made in
    models: Look,
    /// The light the user chose
    lighting: Lighting,
    /// Whether the theme around the map is dark
    dark: bool,
    /// Whether the walls of the buildings have windows
    windows: bool,
    /// The shadows the buildings cast and the trees, as chosen, and whether the host leaves them
    /// out all the same
    shadows: bool,
    trees: bool,
    simple: bool,
    /// The light of the last frame
    light: Light,
}

impl SceneView {
    pub fn new(
        ctx: &egui::Context,
        elevation: Option<TileServer>,
        imagery: Option<TileServer>,
        vector: Option<TileServer>,
        trees: Option<TileServer>,
    ) -> Self {
        let servers = Servers {
            elevation,
            imagery,
            vector,
            trees,
        };
        let platform = platform::ViewerPlatform::of(ctx);
        let mut view = SceneView {
            id: next_id(),
            basemap: Basemap::default(),
            opened: None,
            flight: None,
            moved: false,
            opening: false,
            map: View::new(platform, labels::typeface(), servers),
            mode: MapCamera::default(),
            fit: false,
            zoomed: 1.0,
            outside: 1.0,
            sunk_shots: [None, None],
            models: Look::new(look::colors(), Airframe::Quad),
            curtained: 1.0,
            lighting: Lighting::default(),
            dark: false,
            windows: true,
            shadows: true,
            trees: true,
            simple: false,
            light: Light::default(),
        };
        view.map.set_language(crate::language::map_language());
        view.paint();
        view
    }

    /// What the land is painted with
    pub(super) fn basemap(&self) -> Basemap {
        self.basemap
    }

    /// Paints the land with the imagery or as a map
    pub(super) fn set_basemap(&mut self, basemap: Basemap) {
        self.basemap = basemap;
        self.paint();
    }

    /// Whether the theme around the map is dark, for the light that follows it
    pub(super) fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    /// The light of the scene
    pub(super) fn lighting(&self) -> Lighting {
        self.lighting
    }

    /// Lights the scene as the flight's hour, or another
    pub(super) fn set_lighting(&mut self, lighting: Lighting) {
        self.lighting = lighting;
    }

    /// Whether the walls of the buildings have windows
    pub(super) fn windows(&self) -> bool {
        self.windows
    }

    pub(super) fn set_windows(&mut self, windows: bool) {
        self.windows = windows;
    }

    /// Whether the buildings cast shadows
    pub(super) fn shadows(&self) -> bool {
        self.shadows
    }

    pub(super) fn set_shadows(&mut self, shadows: bool) {
        self.shadows = shadows;
    }

    /// Whether the trees show, where the vector tiles hold them
    pub(super) fn trees(&self) -> bool {
        self.trees
    }

    pub(super) fn set_trees(&mut self, trees: bool) {
        self.trees = trees;
    }

    #[cfg(test)]
    pub(super) fn is_simple(&self) -> bool {
        self.simple
    }

    /// Leaves the shadows and the trees out whatever was chosen, or not
    pub(super) fn keep_simple(&mut self, simple: bool) {
        self.simple = simple;
    }

    /// Whether the land is light: a map in a light theme, or not at night. The imagery is dark and
    /// busy.
    pub(super) fn light_land(&self) -> bool {
        self.basemap == Basemap::Map
            && match self.lighting {
                Lighting::Theme => !self.dark,
                _ => self.light.night < 0.5,
            }
    }

    /// The light of the scene at a time of the flight
    fn light_at(&self, flight: Option<&Flight>, playhead: f64) -> Light {
        match self.lighting {
            Lighting::Theme => look::themed(self.dark),
            lighting => look::light(lighting, flight, playhead),
        }
    }

    /// The land as its basemap says, a map in the palette of the light: dark at night
    fn paint(&mut self) {
        let palette = if self.light.night >= 0.5 {
            Palette::Dark
        } else {
            Palette::Light
        };
        self.map
            .paint((self.basemap == Basemap::Map).then_some(palette));
    }

    /// How the map draws the world far out
    pub(super) fn projection(&self) -> Projection {
        self.map.projection().into()
    }

    /// The world far out on the globe, or flat at every zoom
    pub(super) fn set_projection(&mut self, projection: Projection) {
        self.map.set_projection(projection.into());
    }

    /// Whether the buildings are shown
    pub(super) fn shows_buildings(&self) -> bool {
        self.map.shows_buildings()
    }

    /// Shows the buildings, rising from the ground, or hides them, sinking into it
    pub(super) fn show_buildings(&mut self, shown: bool) {
        self.map.show_buildings(shown);
    }

    /// The photos, or the snapshots, sunk toward the land under them as the flight is, `risen` from 0 on it to 1
    /// at their heights: the same ones while they stand as high, so that the scene is drawn
    /// again only as they move
    fn sunk_shots(&mut self, taken: Taken, shots: Arc<[Shot]>, risen: f32) -> Arc<[Shot]> {
        let kept = &mut self.sunk_shots[taken as usize];
        if risen >= 1.0 {
            *kept = None;
            return shots;
        }
        if let Some((of, at, sunk)) = kept {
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
        *kept = Some((shots, risen, sunk.clone()));
        sunk
    }

    /// Whether the camera looks straight down, as a 2D map, or is going there
    pub(super) fn is_flat(&self) -> bool {
        self.map.is_flat()
    }

    /// The camera's tilt in 3D, in radians down from the horizon; none for the fitted one
    pub(super) fn tilt(&self) -> Option<f32> {
        self.map.tilt()
    }

    pub(super) fn set_tilt(&mut self, tilt: Option<f32>) {
        self.map.set_tilt(tilt);
    }

    /// How far the camera that follows stays from the aircraft, in meters; none for the default
    pub(super) fn follow_distance(&self) -> Option<f32> {
        self.map.follow_distance()
    }

    pub(super) fn set_follow_distance(&mut self, distance: Option<f32>) {
        self.map.set_follow_distance(distance);
    }

    /// What the host covers of the map, in points from its top, right, bottom and left edges
    pub(super) fn padding(&self) -> [f32; 4] {
        self.map.padding()
    }

    pub(super) fn set_padding(&mut self, padding: [f32; 4]) {
        self.map.set_padding(padding);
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
        self.zoomed *= factor;
        self.map.zoom_by(factor);
    }

    /// The imagery draped on the land
    #[cfg(test)]
    pub(super) fn imagery(&self) -> Option<&TileServer> {
        self.map.imagery()
    }

    /// Another imagery, or none: its tiles come as the view needs them
    pub(super) fn set_imagery(&mut self, imagery: Option<TileServer>) {
        self.map.set_imagery(imagery);
    }

    /// Other vector tiles, or none: the map and the buildings made of them again as they come
    pub(super) fn set_vector(&mut self, vector: Option<TileServer>) {
        self.map.set_vector(vector);
    }

    pub(super) fn set_tree_tiles(&mut self, trees: Option<TileServer>) {
        self.map.set_trees(trees);
    }

    /// Whether the ground of the flight, tiles or buildings are on their way
    pub fn is_loading(&self) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|flight| flight.takeoff().is_none())
            || self.map.is_busy()
            || self.fit
    }

    /// The camera the user chose: back to the free one from another, the view of the whole
    /// track to start from again
    pub(super) fn choose_camera(&mut self, mode: MapCamera) {
        if mode == MapCamera::Free && self.mode != MapCamera::Free {
            self.reset_camera();
        } else {
            self.mode = mode;
        }
    }

    /// Back to the view of the whole track, in 2D or tilted as it was, the camera free again:
    /// flying there from where it is
    pub fn reset_camera(&mut self) {
        self.map.hold();
        self.fit = self.map.camera().is_some();
        self.zoomed = 1.0;
        self.mode = MapCamera::Free;
    }

    /// Whether the land can be painted as a map: with vector tiles to paint it from
    pub(super) fn has_map(&self) -> bool {
        self.map.vector().is_some()
    }

    /// The servers whose tiles the scene shows, for their credits: the imagery unless the land
    /// is a map, and the vector tiles once the map or buildings come from them
    pub fn servers(&self) -> Vec<&TileServer> {
        self.map.servers()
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
    pub flight: Option<&'a Arc<Flight>>,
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
    /// The aircraft around, their values in these units; none hidden
    pub traffic: Option<crate::units::Units>,
    /// The camera at the playhead: its pinhole on the aircraft, and a badge by it while it
    /// records, with the time it has been recording
    pub camera: bool,
    /// The photos taken, as pinholes, near enough only
    pub photos: bool,
    /// The images the log holds, as pinholes of another color
    pub snapshots: bool,
}

/// What the pointer is on over the track, by its time
#[derive(Default)]
pub struct Pointed {
    /// The point of the track the user clicked, or the photo or the snapshot
    pub clicked: Option<f64>,
    /// The snapshot under the pointer
    pub snapshot: Option<f64>,
}

/// Draws the scene in `rect`: the map, and the flight over it when there is one; gives what
/// the pointer is on
#[profiling::function]
pub fn ui(ui: &mut Ui, view: &mut SceneView, rect: Rect, input: &Input) -> Pointed {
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
        view.map.land().0.forget_along();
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
    let pointed = draw(ui, view, flight.as_mut(), input, &gestures, &on);
    view.flight = flight;
    pointed.unwrap_or_default()
}

/// Where the scene is drawn in the host's frame
struct On<'a> {
    rect: Rect,
    response: &'a egui::Response,
    painter: &'a egui::Painter,
}

/// Draws the map and the flight over it; gives what the pointer is on.
/// The camera moves from `gestures` alone: egui is asked nothing of what the user did but what
/// was clicked, once all is drawn.
fn draw(
    ui: &mut Ui,
    view: &mut SceneView,
    mut flight: Option<&mut Flown>,
    input: &Input,
    gestures: &Gestures,
    on: &On,
) -> Option<Pointed> {
    let On {
        rect,
        response,
        painter,
    } = *on;
    let dt = gestures.dt;
    // Whether something still moves by itself: the view is to be drawn again
    let mut again = false;
    let free = view.mode == MapCamera::Free;
    // In the aircraft's place: its own camera
    let fpv = view.mode == MapCamera::Fpv;
    let size = rect.size();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let viewport = Viewport {
        origin: rect.min.into(),
        size: [size.x, size.y],
        scale: pixels_per_point,
    };
    // A new camera in the flight's frame, or around 0° north and 0° east without one; else the
    // frame where the camera looks
    let local = view.map.begin(gestures, &viewport, || {
        flight
            .as_ref()
            .map_or_else(Local::default, |flight| flight.local())
    });
    // The land along the track, whatever the view; once the takeoff's came, the flight is
    // drawn, and the camera flies to it, unless the user moved it
    let placed = flight.as_mut().is_some_and(|flight| {
        profiling::scope!("keep_land");
        let (store, elevation) = view.map.land();
        flight.keep_land(store, elevation, input.path_key, input.path)
    });
    // The free camera only: the others are on the aircraft, at their own distance, and back to
    // the free one the view fits the track then
    if placed && view.map.camera().is_some() && !view.moved {
        if view.mode == MapCamera::Free {
            view.fit = true;
        } else {
            view.opening = false;
        }
    }
    let track = flight.as_mut().map(|flight| {
        profiling::scope!("track");
        flight.track(view.map.store(), input.path_key, input.path)
    });
    let mut shots: Vec<(Taken, Arc<[Shot]>)> = Vec::new();
    if let (Some(flight), Some(track)) = (&mut flight, &track) {
        for taken in Taken::ALL {
            let drawn = match taken {
                Taken::Photo => input.photos,
                Taken::Snapshot => input.snapshots,
            };
            if drawn {
                shots.push((taken, flight.shots(view.map.store(), track, taken)));
            }
        }
        shots.retain(|(_, shots)| !shots.is_empty());
    }
    let flight = flight.map(|flight| &*flight);
    let farthest = view.map.farthest();
    // The land under a point of the view, from its tiles: none where it isn't there yet
    let land_under =
        |store: &Store, east: f64, north: f64| store.land_at(local.to_world(east, north));
    // The whole track, or the flight's area until it is drawn: tilted, or straight down where
    // the map is in 2D. Without a flight, the whole world straight down.
    let zoomed = view.zoomed;
    let whole = |store: &Store| {
        let mut whole = match (flight, &track) {
            (Some(flight), Some(track)) => flight.fit(store, &local, track),
            _ => {
                let [east, north] = local.to_local(0.0, 0.0);
                OrbitCamera::top([east, north, 0.0], farthest)
            }
        };
        if zoomed != 1.0 {
            whole.zoom(zoomed, (NEAREST, farthest));
        }
        whole
    };
    view.map.start(whole);
    // The whole track, in the free camera only: the others stay on the aircraft until the user
    // leaves them from the controls; and not as the map goes from 2D to 3D or back
    if gestures.double_click && free && !view.map.is_gliding() {
        view.map.keep_dimension();
        view.fit = true;
    }
    if std::mem::take(&mut view.fit) {
        let whole = whole(view.map.store());
        if std::mem::take(&mut view.opening) {
            view.map.jump_to(whole);
        } else {
            view.map.fly_to(whole);
        }
    }
    // Until the flight is placed, the camera is still to go to its track
    if flight.is_none_or(|flight| flight.takeoff().is_some()) {
        view.zoomed = 1.0;
    }

    // The flight at the playhead, once it is placed on the land: in its track's frame for
    // its layer, in the view's for the camera
    let flown = flight.zip(track.as_ref());
    let mut pose = flown.and_then(|(flight, track)| {
        let (store, t) = (view.map.store(), input.playhead);
        flight
            .pose(store, track, t)
            .or_else(|| flight.waiting(store, track, t))
    });
    let home =
        flown.and_then(|(flight, track)| flight.home(view.map.store(), track, input.playhead));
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
    // Where its cameras are: on it, else where its track starts or ends, or they would stay where
    // the last flight left them
    let carrier = aircraft.or_else(|| {
        let (flight, track) = flown?;
        let mut pose = flight.carrier(view.map.store(), track, input.playhead)?;
        pose.position = local.place(&track.origin).apply(pose.position);
        Some(pose)
    });
    // The camera's viewpoint: the user's; the aircraft, which it follows and turns with;
    // the aircraft's own camera, never under the land; or the pilot's eyes on the aircraft
    let viewpoint = match view.mode {
        MapCamera::Free => Viewpoint::Free,
        // Nothing to follow in a flight without a position: the user moves the camera
        _ if flight.is_none() => Viewpoint::Free,
        MapCamera::Follow => Viewpoint::Follow {
            id: 0,
            at: carrier.map(|pose| pose.followed()),
        },
        MapCamera::Fpv => Viewpoint::Eyes {
            id: AIRCRAFT_EYES,
            at: carrier.map(|pose| {
                let [east, north, _] = pose.position;
                pose.camera(land_under(
                    view.map.store(),
                    f64::from(east),
                    f64::from(north),
                ))
            }),
        },
        MapCamera::Pilot => Viewpoint::Eyes {
            id: PILOT_EYES,
            at: flown.zip(carrier).and_then(|((flight, track), pose)| {
                let eye = flight.pilot(view.map.store(), track)?;
                Some(pose.seen_from(local.place(&track.origin).apply(eye)))
            }),
        },
    };
    // The user's moves, the camera's own, and the camera at its viewpoint, the view
    // easing there from another. A move of the user's leaves the camera where they take it.
    if view.map.advance(&viewpoint) {
        view.moved = true;
        view.opening = false;
    }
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
    // The base map from the view's camera: never under the land, eased from the last camera
    // where it changed. The aircraft's own camera is where the aircraft was, only raised onto
    // the land. Over the imagery, the land seen from the air under its sky; from far, the globe
    // in black space among the stars, its air a band around it
    view.light = view.light_at(input.flight.map(|f| &**f), input.playhead);
    view.paint();
    let map = view.map.painted();
    let mut style = look::style(
        view.light,
        view.windows,
        view.shadows && !view.simple,
        view.trees && !view.simple,
    );
    if map.is_none() {
        style.sky = Some(look::sky(pixels_per_point));
    }
    let Drawn {
        mut frame,
        names,
        projector,
    } = {
        profiling::scope!("map");
        view.map.frame(style)?
    };
    again |= view.map.is_moving();
    // Far out, the view is the globe, which turns into Mercator as it nears zoom 12
    let (camera, on_globe) = (frame.camera, frame.globe);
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

    // From the aircraft, the view as from its camera: no track
    let shown = if inside {
        LineShown::Hidden
    } else {
        input.shown
    };
    // The photos the track shows and the snapshots, the last one of each in full; none from the
    // aircraft's own camera. Near, or far apart; never on the globe.
    let photos: Vec<Photos> = shots
        .into_iter()
        .filter(|_| !inside && on_globe <= 0.0)
        .map(|(taken, shots)| {
            let shots = view.sunk_shots(taken, shots, stands);
            let range = captures::shown(&shots, shown);
            Photos {
                taken,
                last: captures::last(&shots, &range, input.playhead),
                shown: range,
                shots,
            }
        })
        .filter(|photos| {
            let scale = camera.meters_per_point(size.y);
            captures::pinholes(&photos.shots, &photos.shown, scale)
        })
        .collect();
    // The flight's models, in the frame of its track: the photos as pinholes first, under the
    // home point and the aircraft. From the pilot's eyes, at their sizes.
    let airframe = flight.map_or(Airframe::Quad, |flight| flight.log.airframe());
    if view.models.colors() != look::colors() || view.models.airframe() != airframe {
        view.models = Look::new(look::colors(), airframe);
    }
    let model_pixels = look::MODEL_POINTS * pixels_per_point;
    let real = (view.mode == MapCamera::Pilot).then_some(AIRCRAFT_WIDTH);
    let model_size = look::size(model_pixels, real);
    let pinholes: Vec<(Photos, ModelLayer)> = photos
        .into_iter()
        .filter_map(|photos| {
            let origin = track.as_ref()?.origin;
            let models = view.models.photos(&photos, model_size, outside);
            Some((photos, ModelLayer { origin, models }))
        })
        .collect();
    let models = track.iter().filter_map(|track| {
        let home = home.map(|at| view.models.home(at, model_pixels));
        // Not in its own camera's view, fading as the view goes there; its camera's
        // pinhole with the camera
        let aircraft = pose.filter(|_| !inside).map(|mut pose| {
            if !input.camera {
                pose.gimbal = None;
            }
            let mut model = view.models.aircraft(&sunk(pose), model_size);
            if outside < 1.0 {
                model.look = match model.look {
                    ModelLook::Ghost(opacity) => ModelLook::Ghost(opacity * outside),
                    _ => ModelLook::Faded(outside),
                };
                if let Some(stem) = &mut model.stem {
                    stem.color[3] = (f32::from(stem.color[3]) * outside) as u8;
                }
            }
            model
        });
        let flight: Arc<[Model]> = home.into_iter().chain(aircraft).collect();
        (!flight.is_empty()).then_some(ModelLayer {
            origin: track.origin,
            models: flight,
        })
    });
    let models = (pinholes.iter().map(|(_, layer)| layer.clone()))
        .chain(models)
        .collect();
    // The track, sunk onto the land seen from the top, without its curtain from the aircraft's
    // own camera
    let lines: Vec<LineLayer> = track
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
        .collect();
    // What a click picks, as the frame draws it: the pinholes, and the track
    let track_line = lines.first().cloned();
    frame.lines = lines;
    frame.models = models;
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        SceneCallback {
            id: view.id,
            host_frame: ui.ctx().cumulative_pass_nr(),
            frame,
        },
    ));
    if let Some(names) = names {
        labels::paint(painter, rect, view.id, names);
    }
    if again {
        ui.ctx().request_repaint();
    }
    if gestures.drag.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    // How many photos the series have, by their pinholes
    for (photos, layer) in &pinholes {
        let place = local.place(&layer.origin);
        let placed = |position| place.apply(position);
        overlay::series(painter, rect, &projector, photos, placed);
    }

    // The video the camera records, by its pinhole, but from its own view
    let recording = recordings
        .iter()
        .find(|r| r.span.contains(&input.playhead))
        .filter(|_| input.camera && !inside && on_globe <= 0.0);
    let aircraft = aircraft.map(sunk);
    if let (Some(recording), Some(pose)) = (recording, &aircraft) {
        // Its dot blinks while the playback runs, as a recorder's light
        let lit = !input.playing || gestures.now.fract() < 0.5;
        if input.playing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        overlay::recording(
            painter,
            rect,
            &projector,
            pose,
            recording,
            input.playhead,
            lit,
        );
    }

    // The distances of the nearby obstacles, by their arcs
    if let (Some((units, sides)), Some(pose), false) = (obstacles, aircraft, inside) {
        // Near the aircraft only, off the globe
        if on_globe <= 0.0 {
            overlay::obstacles(ui, painter, rect, &projector, &pose, &sides, units);
        }
    }

    // The aircraft around: near the flight only, as the photos and the obstacles, though from
    // farther, as they are reported tens of kilometers away; in Mercator too
    let placed = flight.and_then(|flight| Some((flight, flight.takeoff()?)));
    let near = globe::zoom(&local, camera.meters_per_point(size.y)) >= TRAFFIC_FARTHEST;
    if let (Some(units), Some((flight, height)), true) = (input.traffic, placed, near) {
        let planes = traffic::planes(&flight.log, input.playhead);
        traffic::draw(ui, painter, rect, &projector, height, &planes, units);
    }

    let pointer = response
        .interact_pointer_pos()
        .filter(|_| response.clicked());
    let hover = response.hover_pos().filter(|_| !response.dragged());
    let track = track_line?;
    // The snapshots first, drawn over the photos, then the track around them
    let captured = |at: Pos2| {
        let at = (at - rect.min).into();
        pinholes.iter().rev().find_map(|(photos, layer)| {
            Some((photos.taken, captures::pick(&projector, photos, layer, at)?))
        })
    };
    let picked = |at: Pos2| {
        let captured = captured(at).map(|(_, t)| t);
        captured.or_else(|| overlay::pick(&projector, &track, (at - rect.min).into()))
    };
    if hover.and_then(picked).is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    Some(Pointed {
        clicked: pointer.and_then(picked),
        snapshot: hover
            .and_then(captured)
            .filter(|(taken, _)| *taken == Taken::Snapshot)
            .map(|(_, t)| t),
    })
}

/// Draws the scene's image in `prepare`, then copies it into egui's frame in `paint`
struct SceneCallback {
    id: u64,
    host_frame: u64,
    frame: Frame,
}

/// All of the view, what is out of the window included: egui fits the viewport in the window, which
/// would squash a view that slides out of it
fn whole_viewport(
    info: &egui::PaintCallbackInfo,
    render_pass: &mut egui_wgpu::wgpu::RenderPass<'static>,
) {
    let pixels = |points: f32| (points * info.pixels_per_point).round();
    let (min, max) = (info.viewport.min, info.viewport.max);
    let (x, y) = (pixels(min.x), pixels(min.y));
    let (width, height) = (pixels(max.x) - x, pixels(max.y) - y);
    render_pass.set_viewport(x, y, width, height, 0.0, 1.0);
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
        info: egui::PaintCallbackInfo,
        render_pass: &mut egui_wgpu::wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<Renderer>() {
            whole_viewport(&info, render_pass);
            renderer.paint(render_pass, self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_map::view::TILT;
    use dronerefly_map::TimeOfDay;

    use super::*;

    fn view() -> SceneView {
        SceneView::new(&egui::Context::default(), None, None, None, None)
    }

    #[test]
    fn the_light_follows_the_theme_or_the_hour_chosen_on_both_basemaps() {
        let mut view = view();
        let light = |view: &SceneView| view.light_at(None, 0.0);
        let of = |time| Light::of(time, None);
        for basemap in [Basemap::Satellite, Basemap::Map] {
            view.set_basemap(basemap);
            for dark in [true, false] {
                view.set_dark(dark);
                view.set_lighting(Lighting::Theme);
                let themed = if dark {
                    TimeOfDay::Night
                } else {
                    TimeOfDay::Day
                };
                assert_eq!(light(&view), of(themed));
                // The imagery is dark in any light
                assert_eq!(view.light_land(), !dark && basemap == Basemap::Map);

                view.set_lighting(Lighting::Dusk);
                assert_eq!(light(&view), of(TimeOfDay::Dusk));
                // By day without a flight, whatever the theme
                view.set_lighting(Lighting::Auto);
                assert_eq!(light(&view), of(TimeOfDay::Day));
            }
        }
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
            photos: 1,
        }]);
        assert!(Arc::ptr_eq(
            &view.sunk_shots(Taken::Photo, shots.clone(), 1.0),
            &shots
        ));
        let flat = view.sunk_shots(Taken::Photo, shots.clone(), 0.0);
        assert_eq!(flat[0].position, [1.0, 2.0, 500.0]);
        assert!(Arc::ptr_eq(
            &view.sunk_shots(Taken::Photo, shots.clone(), 0.0),
            &flat
        ));
        assert_eq!(
            view.sunk_shots(Taken::Photo, shots, 0.5)[0].position[2],
            550.0
        );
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

    /// A frame of the map alone at `now`: how far its camera is then
    fn drawn(ctx: &egui::Context, view: &mut SceneView, now: f64) -> f32 {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let raw = egui::RawInput {
            screen_rect: Some(rect),
            time: Some(now),
            ..Default::default()
        };
        let input = Input {
            flight: None,
            path: &Vec::new,
            path_key: 0,
            playhead: 0.0,
            playing: false,
            shown: LineShown::All,
            obstacles: None,
            traffic: None,
            camera: false,
            photos: false,
            snapshots: false,
        };
        let mut output = ctx.run_ui(raw, |ui| {
            self::ui(ui, view, rect, &input);
        });
        output.textures_delta.clear();
        view.map.camera().unwrap().distance
    }

    #[test]
    fn a_zoom_asked_with_the_whole_track_or_before_the_first_frame_is_kept() {
        let ctx = egui::Context::default();
        let mut whole = SceneView::new(&ctx, None, None, None, None);
        let whole = drawn(&ctx, &mut whole, 0.0);
        let is = |distance: f32, share: f32| {
            let found = distance / whole;
            assert!((found - share).abs() < 1e-3, "{found} for {share}");
        };

        let mut view = SceneView::new(&ctx, None, None, None, None);
        view.zoom_by(0.5);
        is(drawn(&ctx, &mut view, 0.0), 0.5);
        // Once only
        is(drawn(&ctx, &mut view, 1.0), 0.5);

        view.reset_camera();
        view.zoom_by(0.5);
        view.zoom_by(0.5);
        drawn(&ctx, &mut view, 2.0);
        is(drawn(&ctx, &mut view, 60.0), 0.25);

        view.reset_camera();
        drawn(&ctx, &mut view, 61.0);
        is(drawn(&ctx, &mut view, 120.0), 1.0);
    }

    #[test]
    fn back_to_the_free_camera_is_back_to_the_whole_track() {
        let mut view = view();
        view.map.set_camera(OrbitCamera::top([0.0; 3], 100.0));
        view.choose_camera(MapCamera::Follow);
        assert!(view.mode == MapCamera::Follow && !view.fit);
        view.choose_camera(MapCamera::Free);
        assert!(view.mode == MapCamera::Free && view.fit);
        // Already free: where it is stays
        view.fit = false;
        view.choose_camera(MapCamera::Free);
        assert!(!view.fit);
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
