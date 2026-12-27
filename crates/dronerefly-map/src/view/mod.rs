//! The view of the map: its camera, the tiles it shows, and what it draws in a frame. The user
//! pans with a drag, the pan going on by itself once let go, zooms with the wheel or a pinch
//! toward the pointer, and turns and tilts with another drag, up to the top where the map is in
//! 2D, never under the land. The view tilts to 2D and back, turns north up, and flies to
//! another camera by itself. Its tiles are chosen from the camera each frame, fetched as it
//! needs them and forgotten once no longer seen; near, the buildings rise from them; the land
//! fades into the background toward the horizon, and far out it is the globe.
//!
//! Its host reads its own input into [`Gestures`] and puts a frame together in four steps:
//! [`View::begin`], [`View::start`] with the first camera, [`View::advance`] with the
//! camera's viewpoint ([`Viewpoint`]: the user's, a place it follows, someone's eyes), and
//! [`View::frame`], which gives the base map as a [`Frame`] and its names. To the frame the
//! host adds its lines, its models and its symbols. What it draws over the image with its own
//! UI, it places with the frame's [`Projector`].
//!
//! The view is measured in a frame of its own, set again each frame where its camera looks: the
//! map is at the scale of where the view is, and in full precision near it.

mod coast;
mod gestures;
mod projection;
mod projector;
mod rig;

use std::sync::Arc;

pub use gestures::{Drag, Gestures};
pub use projection::Projection;
pub use projector::Projector;
pub use rig::{ease_in_out, Eyes, Followed, Viewpoint, FLAT, NEAREST, SWITCH, TILT};

use crate::camera::OrbitCamera;
use crate::frame::{Frame, Style};
use crate::geo::{Local, EARTH_RADIUS};
use crate::globe::Globe;
use crate::labels::{self, Labels, Lettering, Names};
use crate::language::Language;
use crate::platform::Platform;
use crate::server::TileServer;
use crate::store::{Planting, Skin, Sources, Store};
use crate::tiles::Sight;
use crate::vector::style::Palette;

/// How far the land goes from the camera's target before it is gone into the background, in
/// times the camera's distance, and in meters at the least and at the most; and where it
/// starts to fade, in shares of that and in times the distance at the least: never in view from
/// the top
const HORIZON: (f32, f32, f32) = (14.0, 4000.0, 100_000_000.0);
const FADE: (f32, f32) = (0.3, 1.2);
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

/// The two distances from the camera's target between which the land fades into the
/// background: farther as the camera goes up, never nearer than the horizon the eye sees, so
/// that the air fades the land, not the end of it
fn fog(camera: &OrbitCamera) -> [f32; 2] {
    let (times, least, most) = HORIZON;
    let height = f64::from(camera.distance * camera.pitch.sin().max(0.0));
    let horizon = (2.0 * EARTH_RADIUS * height).sqrt() as f32;
    let end = (camera.distance * times).max(horizon).clamp(least, most);
    [(end * FADE.0).max(camera.distance * FADE.1).min(end), end]
}

/// The servers a view's tiles come from: the heights of the land, the imagery draped on it,
/// and the vector tiles of the map and the buildings. Without one, the view goes without what
/// it gives.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Servers {
    pub elevation: Option<TileServer>,
    pub imagery: Option<TileServer>,
    pub vector: Option<TileServer>,
    /// Trees in vector tiles of their own, the points of a layer `tree`: in place of those the
    /// vector tiles may hold
    pub trees: Option<TileServer>,
}

/// Where a view is on its host's surface
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Its top-left corner, in points
    pub origin: [f32; 2],
    /// Its width and height, in points
    pub size: [f32; 2],
    /// Pixels per point
    pub scale: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            origin: [0.0; 2],
            size: [1600.0, 1000.0],
            scale: 1.0,
        }
    }
}

/// What a view draws in a frame
pub struct Drawn {
    /// The base map from the view's camera: the land, the buildings, the fog, the globe. Its
    /// host adds its lines, its models and its symbols.
    pub frame: Frame,
    /// The names of the map, to draw over the frame's image; none over imagery
    pub names: Option<Names>,
    /// Where the places of the world are on the frame's image, for what the host draws over
    /// it
    pub projector: Projector,
}

/// The view's state between frames
pub struct View {
    /// The camera and what moves it
    rig: rig::Rig,
    /// The tiles of the land around the camera, and its buildings, each with how far it has
    /// risen since it came, from 0 to 1
    store: Store,
    servers: Servers,
    /// The palette the land is painted in as a map; none drapes the imagery on it
    painted: Option<Palette>,
    /// Whether the buildings are shown, and how far they have risen since they were shown, or
    /// sunk since they were hidden, from 0 to 1
    buildings: bool,
    risen: f32,
    /// Whether the view is near enough for the buildings, as last drawn
    buildings_near: bool,
    /// The names of the map, as they were in the last frames
    labels: Labels,
    /// The frame being put together: where the view is, and whether its buildings or its
    /// names move by themselves, so that it is drawn again
    viewport: Viewport,
    again: bool,
}

impl View {
    /// A view with no camera yet: it takes the one it is started with at its first frame. Its
    /// tiles come from `servers` through `platform`, its names are written by `lettering`.
    pub fn new(
        platform: Arc<dyn Platform>,
        lettering: impl Lettering + 'static,
        servers: Servers,
    ) -> Self {
        View {
            rig: rig::Rig::new(),
            store: Store::new(platform),
            servers,
            painted: None,
            buildings: true,
            risen: 1.0,
            buildings_near: true,
            labels: Labels::new(lettering),
            viewport: Viewport::default(),
            again: false,
        }
    }

    /// The tiles of the view: the land's heights are theirs
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The tiles of the view, to keep more of them than it sees, and the server of the land's
    /// heights
    pub fn land(&mut self) -> (&mut Store, Option<&TileServer>) {
        (&mut self.store, self.servers.elevation.as_ref())
    }

    /// The imagery draped on the land
    pub fn imagery(&self) -> Option<&TileServer> {
        self.servers.imagery.as_ref()
    }

    /// Another imagery, or none: its tiles come as the view needs them
    pub fn set_imagery(&mut self, imagery: Option<TileServer>) {
        if imagery != self.servers.imagery {
            self.servers.imagery = imagery;
            self.store.clear_imagery();
        }
    }

    /// The vector tiles of the map and the buildings
    pub fn vector(&self) -> Option<&TileServer> {
        self.servers.vector.as_ref()
    }

    /// Other vector tiles, or none: the map and the buildings made of them again as they come
    pub fn set_vector(&mut self, vector: Option<TileServer>) {
        if vector != self.servers.vector {
            self.servers.vector = vector;
            self.store.clear_vectors();
        }
    }

    pub fn set_trees(&mut self, trees: Option<TileServer>) {
        if trees != self.servers.trees {
            self.servers.trees = trees;
            self.store.clear_trees();
        }
    }

    /// Names the places of the map for a reader of the language: in Latin letters by default
    pub fn set_language(&mut self, language: Language) {
        self.store.set_language(language);
    }

    /// Paints the land as a map in a palette, where the view has vector tiles to paint it
    /// from; none drapes the imagery on it
    pub fn paint(&mut self, map: Option<Palette>) {
        self.painted = map;
    }

    /// The palette the land is painted in as a map: asked for, with vector tiles to paint it
    /// from. None where the imagery is draped on it.
    pub fn painted(&self) -> Option<Palette> {
        self.painted.filter(|_| self.servers.vector.is_some())
    }

    /// Whether the buildings are shown
    pub fn shows_buildings(&self) -> bool {
        self.buildings
    }

    /// Shows the buildings, rising from the ground, or hides them, sinking into it
    pub fn show_buildings(&mut self, shown: bool) {
        self.buildings = shown;
    }

    /// The servers whose tiles the view shows, for their credits: the imagery unless the land
    /// is a map, and the vector tiles once the map or buildings come from them
    pub fn servers(&self) -> Vec<&TileServer> {
        let map = self.painted().is_some();
        let vector = self
            .servers
            .vector
            .as_ref()
            .filter(|_| self.store.has_vectors());
        self.servers
            .imagery
            .iter()
            .filter(|_| !map)
            .chain(self.servers.elevation.iter())
            .chain(vector)
            .chain(self.servers.trees.iter().filter(|_| self.store.has_trees()))
            .collect()
    }

    /// Whether buildings are rising or sinking
    fn buildings_moving(&self) -> bool {
        let up = self.buildings;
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

    /// Whether tiles or buildings are on their way, or the camera tilts to 2D or to 3D or
    /// flies to another: the view isn't yet as it will stay
    pub fn is_busy(&self) -> bool {
        self.store.is_busy()
            || self.buildings_moving()
            || self.rig.is_gliding()
            || self.rig.is_flying()
    }

    /// The frame the view is measured in
    pub fn local(&self) -> Local {
        self.rig.local()
    }

    /// The camera the user moves, in the view's frame: none before the first frame
    pub fn camera(&self) -> Option<OrbitCamera> {
        self.rig.camera()
    }

    /// Puts the camera where its host wants it, as it is
    pub fn set_camera(&mut self, camera: OrbitCamera) {
        self.rig.set_camera(camera);
    }

    /// How the view draws the world far out
    pub fn projection(&self) -> Projection {
        self.rig.projection()
    }

    /// Draws the world far out on the globe, or flat in Mercator at every zoom: the globe
    /// unrolls into the map, or the map rolls back onto it, in a short while, the camera where
    /// it is, nearer where it was farther than it goes; at once before the view has a camera.
    /// In Mercator the world shows once, as wide and as high as the view at the least, and
    /// the view stops at its north and south ends.
    pub fn set_projection(&mut self, projection: Projection) {
        self.rig.set_projection(projection);
    }

    /// The farthest the camera goes from its target, in meters
    pub fn farthest(&self) -> f32 {
        self.rig.farthest()
    }

    /// Whether the camera tilts to 2D or to 3D, or turns north up: the user doesn't move it
    /// meanwhile
    pub fn is_gliding(&self) -> bool {
        self.rig.is_gliding()
    }

    /// Whether something moved by itself in the frame put together: the view is to be drawn
    /// again
    pub fn is_moving(&self) -> bool {
        self.again || self.rig.is_moving()
    }

    /// Whether the camera looks straight down, as a 2D map, or is going there
    pub fn is_flat(&self) -> bool {
        self.rig.is_flat()
    }

    /// Straight down and north up as a 2D map, or tilted, at once
    pub fn set_flat(&mut self, flat: bool) {
        self.rig.set_flat(flat);
    }

    /// To 2D or to 3D, the camera tilting from where it is: to the top and north up, or down
    /// from the top
    pub fn glide_flat(&mut self, flat: bool) {
        self.rig.glide_flat(flat);
    }

    /// Where the camera looks, in radians clockwise from the north
    pub fn heading(&self) -> Option<f32> {
        self.rig.heading()
    }

    /// What its host covers of the view, in points from its top, right, bottom and left edges
    pub fn padding(&self) -> [f32; 4] {
        self.rig.padding()
    }

    /// The target in the middle of what its host leaves of the view, from the next frame on
    pub fn set_padding(&mut self, padding: [f32; 4]) {
        self.rig.set_padding(padding);
    }

    /// How far the camera that follows stays from what it follows, in meters; none for the
    /// default
    pub fn follow_distance(&self) -> Option<f32> {
        self.rig.follow_distance()
    }

    /// The camera that follows at this distance, at once if it follows now; the user still
    /// zooms it
    pub fn set_follow_distance(&mut self, distance: Option<f32>) {
        self.rig.set_follow_distance(distance);
    }

    /// The tilt its host gives the camera in 3D, in radians down from the horizon; none for
    /// the fitted one
    pub fn tilt(&self) -> Option<f32> {
        self.rig.tilt()
    }

    /// The camera at once at this tilt where it is in 3D, and the next ones in 3D; none leaves
    /// it where it is and fits the next ones
    pub fn set_tilt(&mut self, tilt: Option<f32>) {
        self.rig.set_tilt(tilt);
    }

    /// The camera turning north up, as tilted as it is
    pub fn face_north(&mut self) {
        self.rig.face_north();
    }

    /// Nearer for a factor below 1, further above, as the zoom buttons of web maps: in a short
    /// glide, from where the last step goes when steps come one after the other
    pub fn zoom_by(&mut self, factor: f32) {
        self.rig.zoom_by(factor);
    }

    /// Stops where it is, in the dimension it is in or was going to: the next cameras it is
    /// shown are in 2D or tilted as this one
    pub fn hold(&mut self) {
        self.rig.hold();
    }

    /// Keeps the dimension the camera is in for the next cameras it is shown
    pub fn keep_dimension(&mut self) {
        self.rig.keep_dimension();
    }

    /// Jumps to another camera at once, straight down where the view is in 2D
    pub fn jump_to(&mut self, camera: OrbitCamera) {
        self.rig.jump_to(camera);
    }

    /// Flies to another camera from where it is, straight down where the view is in 2D
    pub fn fly_to(&mut self, camera: OrbitCamera) {
        self.rig.fly_to(camera);
    }

    /// Starts a frame of the view where it is on its host's surface, at the time of the user's
    /// moves, with those moves. The view's frame is set again where the camera looks, or
    /// before its first camera where `home` says; it is given back.
    pub fn begin(
        &mut self,
        gestures: &Gestures,
        viewport: &Viewport,
        home: impl FnOnce() -> Local,
    ) -> Local {
        self.viewport = *viewport;
        self.again = false;
        self.store.begin(gestures.now);
        self.rig.begin(gestures, viewport.size, home)
    }

    /// The first camera, from `whole`, which is given the view's tiles for the land's heights,
    /// straight down where the view is in 2D; and the camera never farther than the whole
    /// globe, the view grown smaller or not
    pub fn start(&mut self, whole: impl FnOnce(&Store) -> OrbitCamera) {
        let store = &self.store;
        self.rig.start(|| whole(store));
    }

    /// Moves the camera for the frame, from the viewpoint its host gives. The user's moves
    /// first: a drag
    /// pans, and turns and tilts with a modifier or another button, up to the top where the
    /// map is in 2D; a pan let go goes on by itself, and a zoom goes toward the land under the
    /// pointer. Then the camera's own: a step further on its flight to another, and to 2D or
    /// to 3D. Then its viewpoint: held on a place it follows, every drag turns it around
    /// it and it turns with it; from someone's eyes, a drag looks around from where they are.
    /// From another viewpoint than in the last frame, the view eases to its new camera. The
    /// free camera's target comes onto the land, at once as a 2D map, and at rest as the land
    /// under it arrives. True where the user moved the view: a flight of the camera stops
    /// where it is.
    pub fn advance(&mut self, viewpoint: &Viewpoint) -> bool {
        let store = &self.store;
        self.rig.advance(viewpoint, &|world| store.land_at(world))
    }

    /// Ends the frame: what the view draws, none before it was started. The camera is never
    /// under the land, and eased from the last one where the host changed it. The land it sees
    /// is painted as the map or with the imagery, in the colors of `style`, out to where it
    /// fades; near, the buildings rise as they come and as they are shown, and sink as they
    /// are hidden or the view goes too high for them; far out, the land is the globe, which
    /// turns into Mercator as the view nears zoom 12. Over a map, its names, each over its
    /// place.
    pub fn frame(&mut self, style: Style) -> Option<Drawn> {
        if let (true, Some(vector)) = (style.trees, &self.servers.vector) {
            self.store.plant(vector, self.servers.trees.as_ref());
        }
        let store = &self.store;
        let camera = self.rig.end(&|world| store.land_at(world))?;
        let (local, gestures) = (self.rig.local(), self.rig.gestures());
        let Viewport {
            origin,
            size,
            scale,
        } = self.viewport;
        // Seen from too high, the buildings are specks: they sink, and none is fetched. Those
        // built are kept, to rise again as the view comes near
        self.buildings_near = camera.meters_per_point(size[1]) <= BUILDINGS_SCALE;
        // The buildings rise as they come and as they are shown, and sink as they are hidden
        if self.buildings_moving() {
            let step = gestures.dt / RISE;
            let target = if self.buildings { 1.0 } else { 0.0 };
            self.risen += (target - self.risen).clamp(-step, step);
            let towards = if self.buildings_near { step } else { -step };
            for built in self.store.standing_mut() {
                built.risen = (built.risen + towards).clamp(0.0, 1.0);
            }
            self.again = true;
        }
        let pixels = [
            (size[0] * scale).round().max(1.0) as u32,
            (size[1] * scale).round().max(1.0) as u32,
        ];
        // The land the camera sees, painted with the map or imagery, and the buildings near it
        let map = self.painted();
        let skin = match (map, &self.servers.vector, &self.servers.imagery) {
            (Some(palette), Some(server), _) => Skin::Map(server, palette, scale),
            (None, _, Some(server)) => Skin::Imagery(server),
            _ => Skin::Bare,
        };
        let sources = Sources {
            elevation: self.servers.elevation.as_ref(),
            skin,
        };
        let fog = fog(&camera);
        // Far out, the globe, which turns into Mercator as the view nears zoom 12; or Mercator
        // all along; or from the one to the other
        let blend = self.rig.blend();
        let globe = Globe {
            local,
            transition: blend.transition(&local, camera.meters_per_point(size[1])),
            at: [camera.target[0], camera.target[1]],
        };
        let sight = Sight {
            camera: &camera,
            size: pixels,
            local: &local,
            reach: fog[1],
            globe: globe.transition,
            world_copies: blend.world_copies(),
        };
        let land = {
            profiling::scope!("land");
            self.store.land(&sight, &sources)
        };
        if let (Some(vector), true) = (&self.servers.vector, self.buildings && self.buildings_near)
        {
            profiling::scope!("buildings");
            self.store.raise(
                &local,
                &camera,
                vector,
                self.servers.elevation.as_ref(),
                style.trees.then_some(Planting {
                    trees: self.servers.trees.as_ref(),
                    // The map has colors of its own
                    imagery: self.servers.imagery.as_ref().filter(|_| map.is_none()),
                }),
            );
        }
        let names = map.map(|palette| {
            profiling::scope!("labels");
            let names = self.store.labels(&land);
            let store = &self.store;
            let height = |world: [f64; 2]| store.land_at(world);
            let sight = labels::Sight {
                origin,
                size,
                scale,
                camera: &camera,
                globe: &globe,
                height_at: &height,
                fog,
                palette,
            };
            let placed = self.labels.place(&sight, &names, gestures.now);
            self.again |= placed.again;
            self.labels.write(&sight, &placed)
        });
        let frame = Frame {
            lines: Vec::new(),
            models: Vec::new(),
            symbols: Vec::new(),
            fog: Some(fog),
            local,
            map,
            land,
            buildings: self
                .store
                .standing()
                .filter(|built| !built.buildings.is_empty())
                .map(|built| {
                    let risen = rise(built.risen.min(self.risen));
                    (built.buildings.clone(), risen)
                })
                .filter(|(_, risen)| *risen > 0.0)
                .collect(),
            camera,
            size: pixels,
            globe: globe.transition,
            style,
        };
        Some(Drawn {
            frame,
            names,
            projector: Projector::new(camera, globe, size),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Style;
    use crate::labels::tests::Blank;
    use crate::platform::testing::Still;

    /// A view that fetches nothing, with the servers of a map
    fn view(servers: Servers) -> View {
        View::new(Still::platform(), Blank, servers)
    }

    fn server() -> Option<TileServer> {
        Some(TileServer::new("https://tiles.test/{z}/{x}/{y}", "Test"))
    }

    fn style() -> Style {
        Style {
            background: [0, 0, 0, 255],
            sky: None,
            ground: [10, 10, 10, 255],
            light: crate::light::Light::default(),
            windows: true,
            shadows: true,
            trees: true,
        }
    }

    /// A frame of the view at `now`, 800 by 600 points at 2 pixels a point, started over a
    /// place at 45° north
    fn frame(view: &mut View, now: f64) -> Drawn {
        let gestures = Gestures {
            now,
            dt: 1.0 / 60.0,
            ..Gestures::default()
        };
        let viewport = Viewport {
            origin: [10.0, 20.0],
            size: [800.0, 600.0],
            scale: 2.0,
        };
        view.begin(&gestures, &viewport, || Local::new(45.0, 6.0));
        view.start(|_| OrbitCamera::fit([0.0; 3], 500.0));
        view.advance(&Viewpoint::Free);
        view.frame(style()).unwrap()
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
            roll: 0.0,
            shift: [0.0; 2],
        };
        let [start, end] = fog(&camera);
        assert!(end > 75_000.0, "{end}");
        assert!(start < end);
    }

    #[test]
    fn a_frame_is_the_base_map_from_the_view_s_camera_for_its_host_to_add_to() {
        let mut view = view(Servers::default());
        let Drawn {
            frame,
            names,
            projector,
        } = frame(&mut view, 0.0);
        // In pixels, from the camera it was started with, in the view's frame
        assert_eq!(frame.size, [1600, 1200]);
        assert_eq!(frame.local, view.local());
        assert_eq!(frame.camera.distance, view.camera().unwrap().distance);
        assert_eq!(frame.style, style());
        // Near the land: Mercator, the land fading before it ends
        assert_eq!(frame.globe, 0.0);
        let [start, end] = frame.fog.unwrap();
        assert!(start < end);
        // Nothing of its host's yet, and no names without a map
        assert!(frame.lines.is_empty() && frame.models.is_empty() && frame.symbols.is_empty());
        assert!(frame.map.is_none() && names.is_none());
        // What the camera looks at is in the middle of the view, in points
        let middle = projector
            .point(frame.camera.target.map(|v| v as f32))
            .unwrap();
        assert!((middle[0] - 400.0).abs() < 1e-2 && (middle[1] - 300.0).abs() < 1e-2);
        assert_eq!(projector.size(), [800.0, 600.0]);
    }

    #[test]
    fn far_out_the_frame_is_the_globe_or_flat_in_mercator() {
        let mut view = view(Servers::default());
        frame(&mut view, 0.0);
        view.set_camera(OrbitCamera::top([0.0; 3], 5_000_000.0));
        let far = frame(&mut view, 1.0);
        assert_eq!(far.frame.globe, 1.0);
        // The other side of the world is behind the globe
        assert_eq!(far.projector.place(-45.0, -174.0, 0.0), None);
        // To the flat map: the globe unrolls, the view moving until it has
        view.set_projection(Projection::Mercator);
        assert_eq!(view.projection(), Projection::Mercator);
        let between = frame(&mut view, 1.5);
        assert!(between.frame.globe > 0.9 && between.frame.globe < 1.0 && view.is_moving());
        let mut now = 1.5;
        while view.is_moving() {
            now += 1.0 / 60.0;
            frame(&mut view, now);
        }
        assert!(now > 1.55 && now < 1.7, "{now}");
        let flat = frame(&mut view, 3.0);
        assert_eq!(flat.frame.globe, 0.0);
        assert!(flat.projector.place(-45.0, -174.0, 0.0).is_some());
        // Near the land, the same map
        view.set_camera(OrbitCamera::top([0.0; 3], 500.0));
        assert_eq!(frame(&mut view, 4.0).frame.globe, 0.0);
        view.set_projection(Projection::Globe);
        assert_eq!(frame(&mut view, 5.0).frame.globe, 0.0);
    }

    #[test]
    fn the_land_is_a_map_where_it_is_asked_for_and_has_vector_tiles() {
        // Asked for without vector tiles: the imagery
        let mut bare = view(Servers::default());
        bare.paint(Some(Palette::Dark));
        assert_eq!(bare.painted(), None);
        assert!(frame(&mut bare, 0.0).names.is_none());
        let servers = Servers {
            elevation: server(),
            imagery: server(),
            vector: server(),
            trees: None,
        };
        let mut view = view(servers);
        assert_eq!(view.painted(), None);
        // The imagery and the land's heights are credited; the vector tiles once some came
        assert_eq!(view.servers().len(), 2);
        view.paint(Some(Palette::Dark));
        assert_eq!(view.painted(), Some(Palette::Dark));
        let Drawn { frame, names, .. } = frame(&mut view, 0.0);
        assert_eq!(frame.map, Some(Palette::Dark));
        assert!(names.is_some());
        assert_eq!(view.servers().len(), 1);
        // Other vector tiles, or none: back to the imagery
        view.set_vector(None);
        assert_eq!(view.painted(), None);
        assert!(view.vector().is_none() && view.imagery().is_some());
    }

    #[test]
    fn the_buildings_sink_as_they_are_hidden_and_the_view_is_drawn_again_meanwhile() {
        let mut view = view(Servers::default());
        frame(&mut view, 0.0);
        assert!(view.shows_buildings() && !view.is_moving());
        view.show_buildings(false);
        assert!(view.is_busy());
        frame(&mut view, 0.1);
        assert!(view.is_moving() && view.risen < 1.0);
        for k in 2..80 {
            frame(&mut view, f64::from(k) / 60.0 + 0.1);
        }
        assert_eq!(view.risen, 0.0);
        assert!(!view.is_moving());
    }
}
