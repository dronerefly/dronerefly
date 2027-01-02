//! The camera of a view and what moves it: the user's moves, the pan going on by itself, the
//! tilt to 2D and back, the turn north up, the flight to another camera, the viewpoint its host
//! gives it ([`Viewpoint`]: a place it follows, someone's eyes), the view eased from one camera to the
//! next. It knows the land only as a height at a place of the world, where it is there:
//! [`super::View`] gives it its tiles'.

use super::coast;
use super::gestures::{Drag, Gestures};
use super::projection::{Blend, Projection};
use crate::camera::{turn_toward, FlightArc, OrbitCamera, FOV_Y, LOWEST, TOP};
use crate::geo::Local;
use crate::globe::Globe;
use crate::math::Vec3;
use crate::{globe, math};

/// The nearest the camera goes to its target, in meters; the farthest, the whole globe in the
/// view (`globe::farthest`)
pub const NEAREST: f32 = 5.0;
/// Meters the camera keeps above the ground under it
const CLEARANCE: f32 = 4.0;
/// The tilt the camera takes from a 2D map
pub const TILT: f32 = 0.7;
/// Radians under the top where the camera is taken as looking straight down, and where a
/// tilt let go so near the top ends at the top
pub const FLAT: f32 = 0.01;
const SNAP: f32 = 0.06;
/// Meters under the land the camera's target may be before it comes up onto it
const SETTLED: f64 = 1.0;
/// Seconds for most of the way of a target coming up onto the land
const ONTO_LAND: f64 = 0.25;
/// Seconds from 2D to 3D or back
const GLIDE: f64 = 1.2;
/// Seconds the camera takes to fly to another, at the least: a turn or a tilt alone, or a step
/// of a few meters, still eased
const SHORTEST_FLY: f64 = 0.5;
/// The pace of a flight, in ρ-screenfuls of its arc or of its zoom a second; and the longest
/// it takes, in seconds, from across the world
const ARC_PACE: f64 = 1.2;
const LONGEST_FLY: f64 = 5.0;
/// Seconds the view takes from one camera to another
pub const SWITCH: f64 = 0.9;
/// Seconds a step of the zoom buttons takes
const STEP: f64 = 0.3;
/// How long the wheel or a pinch stops for, in seconds, before its next step starts another
/// zoom
const ZOOM_END: f64 = 0.2;
/// How high the land under the pointer may be, as a share of the eye's height over the target,
/// for a zoom to keep its height: higher, the level of the target
const ZOOM_HIGHEST: f32 = 0.9;
/// How far from the eye the land under the pointer may be, in distances of the eye from its
/// target, for a pan to keep it under the pointer: farther, toward the horizon, a point of the
/// view is too much land, and the pan goes as the middle of the view does
const PAN_REACH: f64 = 5.0;
/// Seconds the view takes from the globe to the flat map, or back
const UNROLL: f32 = 0.1;

/// From 0 to 1, slowly at both ends
pub fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// From 0 to 1, at once and slowing down to the end: the cubic Bézier curve from (0, 0) to
/// (1, 1) through (0.25, 0.1) and (0.25, 1). A flight answers the click right away and comes
/// to rest gently, where one slow at both ends seems to wait, then rush.
pub fn ease(t: f64) -> f64 {
    const X1: f64 = 0.25;
    const Y1: f64 = 0.1;
    const X2: f64 = 0.25;
    const Y2: f64 = 1.0;
    let t = t.clamp(0.0, 1.0);
    // The curve's coordinate at parameter u, for control points a and b
    let along = |u: f64, a: f64, b: f64| {
        (((1.0 - 3.0 * b + 3.0 * a) * u + 3.0 * b - 6.0 * a) * u + 3.0 * a) * u
    };
    let slope = |u: f64, a: f64, b: f64| {
        (3.0 * (1.0 - 3.0 * b + 3.0 * a) * u + 2.0 * (3.0 * b - 6.0 * a)) * u + 3.0 * a
    };
    // The parameter where the curve is at t across: Newton's steps, halving where they stall
    let mut u = t;
    for _ in 0..8 {
        let off = along(u, X1, X2) - t;
        if off.abs() < 1e-7 {
            return along(u, Y1, Y2);
        }
        let d = slope(u, X1, X2);
        if d.abs() < 1e-6 {
            break;
        }
        u -= off / d;
    }
    let (mut low, mut high) = (0.0, 1.0);
    u = t;
    for _ in 0..40 {
        let x = along(u, X1, X2);
        if (x - t).abs() < 1e-7 {
            break;
        }
        if x < t {
            low = u;
        } else {
            high = u;
        }
        u = (low + high) / 2.0;
    }
    along(u, Y1, Y2)
}

/// Seconds the camera takes to turn most of the way to the heading of what it follows: it
/// follows the turns without the jitter of the heading
const TURN_LAG: f32 = 0.5;
/// The farthest the camera starts from what it follows, in meters
const FOLLOW_DISTANCE: f32 = 200.0;
/// The steepest someone's eyes look up or down, short of the top, where the view would flatten
/// as a 2D map
const EYES_STEEPEST: f32 = TOP - 2.0 * FLAT;
/// Seconds eyes the user turned take to turn most of the way back to where they look, once
/// let go
const LOOK_BACK: f32 = 0.12;

/// A place the camera follows
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Followed {
    /// In the view's frame, its height above the sea
    pub at: Vec3,
    /// Where it heads, in radians clockwise from the north: the camera turns with it
    pub heading: f32,
}

/// Someone's eyes the view is seen from
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eyes {
    /// Where they are, in the view's frame, their height above the sea
    pub at: Vec3,
    /// Where they look, in radians clockwise from the north
    pub yaw: f32,
    /// How far down they look, in radians, as a camera's tilt: up below 0
    pub pitch: f32,
    /// Meters to what they look at: the camera's target, should the user take it back
    pub ahead: f32,
    /// How far they lean around the way they look, in radians, clockwise: a camera fixed on an
    /// aircraft that rolls
    pub roll: f32,
}

/// Where the view is seen from in a frame. Its host names what it follows and whose eyes it
/// sees from with an `id` of its own: the view eases to the camera of another.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Viewpoint {
    /// The user's: a drag pans, or turns and tilts; a zoom goes toward the pointer
    #[default]
    Free,
    /// Held on a place it follows, turning with it: every drag turns and tilts around it, a
    /// zoom goes toward it. Without the place yet, held where it is.
    Follow { id: u32, at: Option<Followed> },
    /// Someone's eyes, at their place: a drag looks around from there until it is let go.
    /// Without them yet, where it is.
    Eyes { id: u32, at: Option<Eyes> },
}

impl Viewpoint {
    /// How the user's moves take the camera
    fn grip(&self) -> Grip {
        match self {
            Viewpoint::Free => Grip::Free,
            Viewpoint::Follow { .. } => Grip::Held,
            Viewpoint::Eyes { .. } => Grip::Eyes,
        }
    }

    /// What tells it from another: the same from one frame to the next unless the host gives
    /// the camera another
    fn key(&self) -> (Grip, u32) {
        match self {
            Viewpoint::Free => (Grip::Free, 0),
            Viewpoint::Follow { id, .. } => (Grip::Held, *id),
            Viewpoint::Eyes { id, .. } => (Grip::Eyes, *id),
        }
    }
}

/// How the user's moves take the camera
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Grip {
    /// A drag pans, or turns and tilts; a zoom goes toward the pointer
    #[default]
    Free,
    /// Held on its target: every drag turns and tilts around it, a zoom goes toward it
    Held,
    /// Someone's eyes, at their place: the user's moves leave it there
    Eyes,
}

/// The camera tilting to 2D or to 3D, as on web maps; the user doesn't move it meanwhile
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glide {
    /// When it started: at its first frame
    started: Option<f64>,
    /// The tilt it started from, and the one it goes to
    pitch: (f32, f32),
    /// The turn it started from and the one it goes to; none leaves the turn as it is
    yaw: Option<(f32, f32)>,
}

/// The camera flying to another view, as web maps ease to one: its target in a line, its distance
/// by the same factor at each step, its turn the short way round. The user's first move stops it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fly {
    /// When it started: at its first frame
    started: Option<f64>,
    from: OrbitCamera,
    to: OrbitCamera,
    /// How long it takes
    seconds: f64,
    /// Only nearer or further: the rest of the camera goes on moving as it does, with what it
    /// is held on or the user
    zoom_only: bool,
    /// Up, across and down to a place far from where it starts; none goes in a line
    arc: Option<FlightArc>,
}

impl Fly {
    /// A flight to a camera far or near, as long as its way at an even pace: along an arc
    /// where it goes across the land, its zoom alone where it stays over the same point
    fn to(from: OrbitCamera, to: OrbitCamera, farthest: f32) -> Fly {
        let arc = FlightArc::new(&from, &to, farthest);
        let length = arc.map_or_else(|| FlightArc::zoom_length(&from, &to), |arc| arc.length());
        let seconds = (length / ARC_PACE).clamp(SHORTEST_FLY, LONGEST_FLY);
        Fly {
            started: None,
            from,
            to,
            seconds,
            zoom_only: false,
            arc,
        }
    }
}

/// A zoom of the wheel or a pinch, from its first step until it stops for [`ZOOM_END`]
#[derive(Debug, Clone, Copy)]
struct Zooming {
    /// When its last step was, in seconds
    last: f64,
    /// The height of the land under the pointer at its first step, where it was there: the
    /// level each step finds the place under the pointer at
    height: Option<f32>,
}

/// The camera's state between frames
#[derive(Debug)]
pub struct Rig {
    /// The camera the user moves: none before the first frame
    camera: Option<OrbitCamera>,
    /// The frame the cameras are in: around where the camera looked at the start of the frame,
    /// set there again each frame, so that the map is measured at the scale of where the view
    /// is, and near it in full precision
    local: Local,
    /// The frame being put together: the user's moves, how they take the camera, the size of
    /// the view in points, and whether something moves by itself, so that it is drawn again
    input: Gestures,
    grip: Grip,
    /// The viewpoint of the last frame
    applied: (Grip, u32),
    /// The heading of what it follows, smoothed, and how far the user turned it from there
    heading: Option<f32>,
    offset: f32,
    /// From someone's eyes, how far a drag turned the view from where they look, right and
    /// down, in radians: back to none once let go
    look: [f32; 2],
    size: [f32; 2],
    again: bool,
    /// Whether the camera was tilting to 2D or to 3D, or turning north up, when the frame
    /// started: the user doesn't move it in that frame, the last of it included
    still: bool,
    /// How the view draws the world far out, and the farthest the camera goes from its target
    /// with it, on the view as last drawn
    projection: Projection,
    /// The projection as the view draws it, on its way to another for a short while
    blend: Blend,
    farthest: f32,
    /// While the camera tilts to 2D or to 3D, or turns north up
    glide: Option<Glide>,
    /// While the camera flies to another
    fly: Option<Fly>,
    /// Whether a new camera looks straight down, as a 2D map, or is tilted
    flat: bool,
    /// The tilt its host gives the camera in 3D, in place of the fitted one and of `TILT`
    tilt: Option<f32>,
    /// How far its host has the camera that follows stay from what it follows, in meters, in
    /// place of `FOLLOW_DISTANCE` or nearer
    follow: Option<f32>,
    /// What its host covers of the view, in points from its top, right, bottom and left edges:
    /// the target shows in the middle of the rest
    padding: [f32; 4],
    /// The tilt shown in the last frame: the camera's, or more where the land would have it
    /// under it. The camera keeps the user's, so that it comes back once away from the land.
    shown_pitch: Option<f32>,
    /// The camera shown in the last frame, and while the view eases to another camera, the one
    /// shown when it changed and when the change started
    shown: Option<OrbitCamera>,
    switch: Option<(OrbitCamera, Option<f64>)>,
    /// While the wheel or a pinch zooms: the height of the land it zooms toward
    zooming: Option<Zooming>,
    /// While a drag pans: the height of the land it took under the pointer
    grabbed: Option<f32>,
    /// The last moves of a pan, and once let go, the pan going on by itself
    pans: coast::Moves,
    coast: Option<coast::Coast>,
}

impl Default for Rig {
    fn default() -> Self {
        Self::new()
    }
}

impl Rig {
    /// A rig with no camera yet: it takes the one it is started with at its first frame
    pub fn new() -> Self {
        let size = [1600.0, 1000.0];
        Rig {
            camera: None,
            local: Local::default(),
            input: Gestures::default(),
            grip: Grip::default(),
            applied: (Grip::Free, 0),
            heading: None,
            offset: 0.0,
            look: [0.0; 2],
            size,
            again: false,
            still: false,
            projection: Projection::default(),
            blend: Blend::of(Projection::default()),
            farthest: Projection::default().farthest(&Local::default(), size),
            glide: None,
            fly: None,
            flat: false,
            tilt: None,
            follow: None,
            padding: [0.0; 4],
            shown_pitch: None,
            shown: None,
            switch: None,
            zooming: None,
            grabbed: None,
            pans: coast::Moves::default(),
            coast: None,
        }
    }

    /// The frame the view is measured in
    pub fn local(&self) -> Local {
        self.local
    }

    /// The user's moves of the frame being put together, and its time
    pub fn gestures(&self) -> Gestures {
        self.input
    }

    /// The camera the user moves, in the view's frame: none before the first frame
    pub fn camera(&self) -> Option<OrbitCamera> {
        self.camera
    }

    /// Puts the camera where its host wants it, as it is
    pub fn set_camera(&mut self, camera: OrbitCamera) {
        self.camera = Some(camera);
    }

    /// How the view draws the world far out
    pub fn projection(&self) -> Projection {
        self.projection
    }

    /// How the view draws the world in this frame: its projection, or on its way to it
    pub fn blend(&self) -> Blend {
        self.blend
    }

    /// Draws the world far out on the globe, or flat in Mercator: the globe unrolls into the
    /// map, or the map rolls back onto it, in a short while, the camera where it is, nearer
    /// where it was farther than it goes. At once before the view has a camera: nothing shows
    /// to go from.
    pub fn set_projection(&mut self, projection: Projection) {
        self.projection = projection;
        if self.camera.is_none() {
            self.blend = Blend::of(projection);
        }
    }

    /// The farthest the camera goes from its target, in meters
    pub fn farthest(&self) -> f32 {
        self.farthest
    }

    /// Whether the camera tilts to 2D or to 3D, or turns north up: the user doesn't move it
    /// meanwhile
    pub fn is_gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// Whether the camera flies to another
    pub fn is_flying(&self) -> bool {
        self.fly.is_some()
    }

    /// Whether something moved by itself in the frame put together: the view is to be drawn
    /// again
    pub fn is_moving(&self) -> bool {
        self.again
    }

    /// Whether the camera looks straight down, as a 2D map, or is going there
    pub fn is_flat(&self) -> bool {
        match (&self.glide, &self.camera) {
            (Some(glide), _) => glide.pitch.1 >= TOP - FLAT,
            (None, Some(camera)) => camera.pitch >= TOP - FLAT,
            (None, None) => self.flat,
        }
    }

    /// Straight down and north up as a 2D map, or tilted, at once
    pub fn set_flat(&mut self, flat: bool) {
        self.flat = flat;
        self.glide = None;
        self.fly = None;
        if let Some(camera) = &mut self.camera {
            if flat {
                (camera.pitch, camera.yaw) = (TOP, 0.0);
            } else if camera.pitch >= TOP - FLAT {
                camera.pitch = self.tilt.unwrap_or(TILT);
            }
        }
    }

    /// To 2D or to 3D, the camera tilting from where it is: to the top and north up, or down
    /// from the top
    pub fn glide_flat(&mut self, flat: bool) {
        let Some(camera) = self.camera else {
            return self.set_flat(flat);
        };
        self.flat = flat;
        self.fly = None;
        self.glide = Some(Glide {
            started: None,
            pitch: (
                camera.pitch,
                if flat { TOP } else { self.tilt.unwrap_or(TILT) },
            ),
            yaw: flat.then_some((camera.yaw, 0.0)),
        });
    }

    /// Where the camera looks, in radians clockwise from the north
    pub fn heading(&self) -> Option<f32> {
        self.camera.map(|camera| camera.yaw)
    }

    /// The camera turning north up, as tilted as it is
    pub fn face_north(&mut self) {
        let Some(camera) = self.camera else {
            return;
        };
        self.fly = None;
        let pitch = self.glide.map_or(camera.pitch, |glide| glide.pitch.1);
        self.glide = Some(Glide {
            started: None,
            pitch: (camera.pitch, pitch),
            yaw: Some((camera.yaw, 0.0)),
        });
    }

    /// Nearer for a factor below 1, further above, as the zoom buttons of web maps: in a short
    /// glide, from where the last step goes when steps come one after the other
    pub fn zoom_by(&mut self, factor: f32) {
        let Some(camera) = self.camera else {
            return;
        };
        let mut to = self.fly.map_or(camera, |fly| fly.to);
        to.zoom(factor, (NEAREST, self.farthest));
        // On the way to another camera: there still, nearer or further
        if self.fly.is_some_and(|fly| !fly.zoom_only) {
            self.fly = Some(Fly::to(camera, to, self.farthest));
            return;
        }
        self.fly = Some(Fly {
            started: None,
            from: camera,
            to,
            seconds: STEP,
            zoom_only: true,
            arc: None,
        });
    }

    /// Stops where it is, in the dimension it is in or was going to: the next cameras it is
    /// shown are in 2D or tilted as this one
    pub fn hold(&mut self) {
        self.flat = self.is_flat();
        self.glide = None;
        self.fly = None;
    }

    /// Keeps the dimension the camera is in for the next cameras it is shown
    pub fn keep_dimension(&mut self) {
        self.flat = self.is_flat();
    }

    /// A camera in the dimension the view is in: straight down in 2D, at the host's tilt in 3D
    fn dressed(&self, mut camera: OrbitCamera) -> OrbitCamera {
        camera.pitch = self.pitch_of(camera.pitch);
        camera
    }

    /// The tilt of a new camera fitted at `fitted`: straight down in 2D, at the host's in 3D
    fn pitch_of(&self, fitted: f32) -> f32 {
        match (self.flat, self.tilt) {
            (true, _) => TOP,
            (false, Some(tilt)) => tilt,
            (false, None) => fitted,
        }
    }

    /// The tilt its host gives the camera in 3D, in radians down from the horizon; none for
    /// the fitted one
    pub fn tilt(&self) -> Option<f32> {
        self.tilt
    }

    /// How far its host has the camera that follows stay from what it follows, in meters; none
    /// for the default
    pub fn follow_distance(&self) -> Option<f32> {
        self.follow
    }

    /// The camera that follows at this distance from what it follows, at once if it follows
    /// now; none leaves it where it is and the next ones at the default. Never nearer than
    /// `NEAREST`; the user still zooms it.
    pub fn set_follow_distance(&mut self, distance: Option<f32>) {
        let distance = distance.map(|distance| distance.max(NEAREST));
        self.follow = distance;
        if let (Some(distance), Some(camera), Grip::Held) =
            (distance, &mut self.camera, self.applied.0)
        {
            camera.distance = distance;
        }
    }

    /// What its host covers of the view, in points from its top, right, bottom and left edges
    pub fn padding(&self) -> [f32; 4] {
        self.padding
    }

    /// The target in the middle of what its host leaves of the view, from the next frame on:
    /// the lens shifted, the camera looking the same way. Never more than the view, nor less
    /// than nothing.
    pub fn set_padding(&mut self, padding: [f32; 4]) {
        self.padding = padding.map(|edge| edge.max(0.0));
    }

    /// The shift of the lens for the padding, on the view at its size: never so far that the
    /// target leaves the view
    fn shift(&self) -> [f32; 2] {
        let [top, right, bottom, left] = self.padding;
        let [width, height] = self.size.map(|side| side.max(1.0));
        [(left - right) / width, (bottom - top) / height].map(|shift| shift.clamp(-0.9, 0.9))
    }

    /// The camera at once at this tilt where it is in 3D, and the next ones in 3D; none leaves
    /// it where it is and fits the next ones. Between the lowest and short of straight down.
    pub fn set_tilt(&mut self, tilt: Option<f32>) {
        let tilt = tilt.map(|tilt| tilt.clamp(LOWEST, TOP - 2.0 * FLAT));
        self.tilt = tilt;
        if let (Some(tilt), Some(camera), None) = (tilt, &mut self.camera, &self.glide) {
            if !self.flat {
                camera.pitch = tilt;
            }
        }
    }

    /// Jumps to another camera at once, straight down where the view is in 2D, at the host's
    /// tilt in 3D
    pub fn jump_to(&mut self, camera: OrbitCamera) {
        self.coast = None;
        self.fly = None;
        self.camera = Some(self.dressed(camera));
    }

    /// Flies to another camera from where it is, straight down where the view is in 2D, at the
    /// host's tilt in 3D
    pub fn fly_to(&mut self, camera: OrbitCamera) {
        let Some(from) = self.camera else {
            return self.jump_to(camera);
        };
        self.coast = None;
        self.fly = Some(Fly::to(from, self.dressed(camera), self.farthest));
    }

    /// The view eased from the camera it shows to the one it is given next, rather than cut
    /// to it
    fn ease(&mut self) {
        self.switch = self.shown.map(|shown| (shown, None));
    }

    /// The camera the user's again, from one that was held or someone's eyes, the view where
    /// it is. Eyes that looked up, as a pilot's at an aircraft, ease down to the camera that
    /// looks from there. Its target goes from what it was held on, or ahead of the eyes, to the
    /// land in the middle of the view, the eye where it is: the view doesn't move, and the
    /// first pan, which keeps the target on the land, doesn't drop it there. `land` gives the
    /// height of the land at a place of the world, where it is there.
    fn free(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) {
        self.switch = None;
        let Some(camera) = &mut self.camera else {
            return;
        };
        if let Some(lowered) = out_of_eyes(camera) {
            *camera = lowered;
            self.switch = self.shown.map(|shown| (shown, None));
        }
        let local = self.local;
        // Where the land isn't there yet, nothing stands in the way
        let land_at = |point: [f32; 3]| {
            land(local.to_world(f64::from(point[0]), f64::from(point[1])))
                .unwrap_or(f32::NEG_INFINITY)
        };
        let size = self.size;
        let middle = camera.ray([size[0] / 2.0, size[1] / 2.0], size);
        if let Some(on_land) = camera.hit(middle, land_at) {
            let eye = camera.eye();
            let distance = math::length(math::between(eye, on_land));
            if (NEAREST..=self.farthest).contains(&distance) {
                camera.target = on_land;
                camera.distance = distance;
            }
        }
    }

    /// Starts a frame on a view `size` points wide and high, with the user's moves on it. The
    /// view's frame is set again where the camera looks, or before its first camera where
    /// `home` says; it is given back.
    pub fn begin(
        &mut self,
        gestures: &Gestures,
        size: [f32; 2],
        home: impl FnOnce() -> Local,
    ) -> Local {
        self.input = *gestures;
        self.size = size;
        self.again = false;
        self.still = self.glide.is_some();
        if self.camera.is_none() {
            self.local = home();
        }
        self.recenter();
        // A step from the globe to the flat map, or back
        if self.blend.toward(self.projection, gestures.dt / UNROLL) {
            self.again = true;
        }
        self.farthest = self.blend.farthest(&self.local, size);
        self.local
    }

    /// The first camera, from `whole`, straight down where the view is in 2D, at the host's tilt
    /// in 3D; and the camera
    /// never farther than the whole globe, the view grown smaller or not
    pub fn start(&mut self, whole: impl FnOnce() -> OrbitCamera) {
        if self.camera.is_none() {
            let camera = self.dressed(whole());
            self.camera = Some(camera);
        }
        let camera = self.camera.as_mut().expect("started");
        camera.distance = camera.distance.min(self.farthest);
    }

    /// The frame set again where the camera looks, the cameras kept and those it eases from or
    /// to moved into it
    fn recenter(&mut self) {
        let Some(camera) = self.camera else {
            return;
        };
        let from = self.local;
        let at = from.to_world(camera.target[0], camera.target[1]);
        // Back into the world: across the antimeridian, and short of the poles, where
        // Mercator stops at 85.05°
        let at = [at[0].rem_euclid(1.0), at[1].clamp(0.0, 1.0)];
        if at == from.world() {
            return;
        }
        let to = Local::at_world(at);
        // Each camera on its copy of the world nearest the new frame: the short way round
        let moved = |camera: &mut OrbitCamera| {
            let world = from.to_world(camera.target[0], camera.target[1]);
            let [x, y] = to.from_world(to.nearest([world[0], world[1].clamp(0.0, 1.0)]));
            camera.target[0] = x;
            camera.target[1] = y;
        };
        // A flight's ends were set in the frame it started from: their distances, in its
        // meters, widened as what they look at, to the new frame's. Left as they were, a flight
        // to a place from a view far from it, the frame following the camera there, ended as
        // much too near or too far as the meters of the two latitudes differ.
        let scale = (to.meters() / from.meters()) as f32;
        if let Some(fly) = &mut self.fly {
            fly.from.distance *= scale;
            fly.to.distance *= scale;
        }
        // In Mercator the cameras too: as far in the new frame's meters as shows as much of the
        // world's square. Left as they were, a pan north or south zoomed the map in or out, as
        // the meters of the square shorten toward its ends.
        let mercator = self.projection == Projection::Mercator;
        let fly = self.fly.as_mut().map(|fly| [&mut fly.from, &mut fly.to]);
        for camera in [self.camera.as_mut(), self.shown.as_mut()]
            .into_iter()
            .chain([self.switch.as_mut().map(|(from, _)| from)])
            .flatten()
        {
            if mercator {
                camera.distance *= scale;
            }
            moved(camera);
        }
        for camera in fly.into_iter().flatten() {
            moved(camera);
        }
        self.local = to;
    }

    /// Moves the camera for the frame, from the viewpoint its host gives: the user's moves, the camera's
    /// own, then what it follows or whose eyes it is. `land` gives the height of the land at
    /// a place of the world, where it is there. True where the user moved the view.
    pub fn advance(
        &mut self,
        viewpoint: &Viewpoint,
        land: &impl Fn([f64; 2]) -> Option<f32>,
    ) -> bool {
        self.grip = viewpoint.grip();
        let touched = self.handle(land);
        self.animate();
        self.take(viewpoint, land);
        touched
    }

    /// The camera at the viewpoint its host gives. From another than in the last frame, the
    /// view eases to its new camera from where the old one left it; the free camera stays
    /// where the view is: nothing to ease, and easing between two targets of the same view
    /// would move the eye in and out on the way.
    fn take(&mut self, viewpoint: &Viewpoint, land: &impl Fn([f64; 2]) -> Option<f32>) {
        if self.applied != viewpoint.key() {
            // Free again, a flight its host started stays: the view of the whole track it is
            // given as it leaves another camera
            if !matches!(viewpoint, Viewpoint::Free) {
                self.fly = None;
            }
            match viewpoint {
                Viewpoint::Free => self.free(land),
                Viewpoint::Eyes { .. } => self.ease(),
                Viewpoint::Follow { at, .. } => {
                    self.ease();
                    // Turning from where it looks: at the angle it is from the heading of
                    // what it follows, from over it where eyes looked up at it
                    if let Some(camera) = &mut self.camera {
                        camera.pitch = camera.pitch.max(LOWEST);
                        camera.distance = self
                            .follow
                            .unwrap_or_else(|| camera.distance.min(FOLLOW_DISTANCE));
                    }
                    self.heading = at.map(|followed| followed.heading);
                }
            }
            self.applied = viewpoint.key();
        }
        if let (
            Viewpoint::Follow {
                at: Some(followed), ..
            },
            Some(camera),
        ) = (viewpoint, &mut self.camera)
        {
            camera.target = math::wide(followed.at);
            if self.still || camera.pitch >= TOP - FLAT {
                // In 2D, or on the way: north up stays, the heading kept to turn from in 3D
                self.heading = Some(followed.heading);
            } else {
                let heading = self.heading.unwrap_or(followed.heading);
                // What the user turned since the last frame turns the camera from the heading
                self.offset = camera.yaw - heading;
                let share = 1.0 - (-self.input.dt / TURN_LAG).exp();
                let next = turn_toward(heading, followed.heading, share);
                self.heading = Some(next);
                camera.yaw = (next + self.offset).rem_euclid(std::f32::consts::TAU);
                let left = turn_toward(next, followed.heading, 1.0) - next;
                if left.abs() > 1e-3 && left.abs() < std::f32::consts::TAU - 1e-3 {
                    self.again = true;
                }
            }
        }
        // The free camera's target on the land: as a 2D map, and at rest where it is under it;
        // in Mercator, never past the ends of the world
        if matches!(viewpoint, Viewpoint::Free) {
            self.keep_in_world();
        }
        self.settle(land);
        // At the eyes' place, looking where they look, turned as the user turned them
        if let Viewpoint::Eyes { at: Some(eyes), .. } = viewpoint {
            self.camera = Some(OrbitCamera {
                roll: eyes.roll,
                ..OrbitCamera::looking_from(
                    math::wide(eyes.at),
                    (eyes.yaw + self.look[0]).rem_euclid(std::f32::consts::TAU),
                    (eyes.pitch + self.look[1]).clamp(-EYES_STEEPEST, EYES_STEEPEST),
                    eyes.ahead,
                )
            });
        } else if let Some(camera) = &mut self.camera {
            // Level out of someone's eyes: the view eases there from the one it showed
            camera.roll = 0.0;
        }
    }

    /// Takes the user's moves of the frame: a drag pans, and turns and tilts with a modifier or
    /// another button, up to the top where the map is in 2D; held on its target, the camera
    /// doesn't pan: every drag turns it around it. A pan let go goes on by itself, and a zoom
    /// goes toward the land under the pointer. From someone's eyes, a drag looks around from
    /// where they are. True where the user moved the view: a flight of the camera stops where
    /// it is.
    fn handle(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) -> bool {
        let Some(mut camera) = self.camera else {
            return false;
        };
        let gestures = self.input;
        let now = gestures.now;
        let local = self.local;
        let land_under = |east: f64, north: f64| land(local.to_world(east, north));
        let (free, eyes) = (self.grip == Grip::Free, self.grip == Grip::Eyes);
        let still = self.still;
        let (size, height) = (self.size, self.size[1]);
        let projection = self.blend;
        // The camera as the view shows it: over the land, and far out with less of its tilt
        let seen = |camera: &OrbitCamera| {
            let land_at = |point: [f32; 3]| {
                land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(f32::NEG_INFINITY)
            };
            let mut seen = *camera;
            seen.keep_above(land_at, CLEARANCE);
            let kept = projection.tilt_shown(&local, seen.distance, size);
            seen.pitch = TOP - (TOP - seen.pitch).max(0.0) * kept;
            seen
        };
        if !matches!(gestures.drag, Some((Drag::Pan, _))) || !free || eyes || still {
            self.grabbed = None;
        }
        let moved = gestures.drag.is_some() || gestures.zoom.is_some() || gestures.turn.is_some();
        let touched = moved && !still;
        if touched {
            self.fly = None;
        }
        if touched || gestures.pressed {
            self.coast = None;
        }
        if !eyes {
            self.look = [0.0; 2];
        } else if let (Some((_, delta)), false) = (gestures.drag, still) {
            // Looking around from where the eyes are: the land follows the pointer, a drag of
            // the view's height turning it by its field of view
            let per_point = FOV_Y / height.max(1.0);
            self.look[0] = (self.look[0] - delta[0] * per_point)
                .clamp(-std::f32::consts::PI, std::f32::consts::PI);
            self.look[1] = (self.look[1] - delta[1] * per_point).clamp(-TOP, TOP);
        } else if self.look != [0.0; 2] {
            // Let go: back to where the eyes look
            let keep = (-gestures.dt / LOOK_BACK).exp();
            self.look = self
                .look
                .map(|a| if a.abs() < 1e-3 { 0.0 } else { a * keep });
            self.again = true;
        }
        if eyes || still {
            // Someone's eyes, or the map going from 2D to 3D or back: no move of the user's
        } else if let Some((drag, delta)) = gestures.drag {
            if drag == Drag::Turn || !free {
                // Tilting up from where the land held it: at once, not after the tilt it was
                // kept from
                if delta[1] > 0.0 {
                    camera.pitch = camera.pitch.max(self.shown_pitch.unwrap_or(camera.pitch));
                }
                camera.orbit(delta[0], delta[1], height);
            } else {
                // The land the drag took under the pointer stays under it, as the view shows
                // it, flat or on the globe. The target at the height it had when the drag
                // started, so that the view doesn't bob over the relief: on the land there once
                // let go
                let shown = seen(&camera);
                let globe_of = |seen: &OrbitCamera| Globe {
                    local,
                    transition: projection.transition(&local, seen.meters_per_point(height)),
                    at: [seen.target[0], seen.target[1]],
                };
                let globe = globe_of(&shown);
                let flat = globe.transition <= 0.0;
                let from = gestures
                    .pointer
                    .map(|at| [at[0] - delta[0], at[1] - delta[1]]);
                let level = *self.grabbed.get_or_insert_with(|| {
                    let level = camera.target[2] as f32;
                    let ground = |point: [f32; 3]| {
                        land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(level)
                    };
                    let eye = shown.eye()[2] as f32;
                    let taken = if flat {
                        from.and_then(|from| shown.hit(shown.ray(from, size), ground))
                    } else {
                        from.and_then(|from| globe::land_at(&shown, &globe, from, size, land_under))
                    };
                    taken
                        .filter(|place| land_under(place[0], place[1]).is_some())
                        .map(|place| place[2] as f32)
                        .filter(|&land| land - level < ZOOM_HIGHEST * (eye - level))
                        .unwrap_or(level)
                });
                camera.target = match (from, flat) {
                    (Some(from), false) => {
                        let to = [from[0] + delta[0], from[1] + delta[1]];
                        let roughly = pan_grabbed(&shown, None, delta, size, level);
                        let level = f64::from(level);
                        globe::pan_toward(
                            &camera,
                            (from, to),
                            level,
                            roughly,
                            size,
                            &local,
                            seen,
                            globe_of,
                        )
                    }
                    _ => pan_grabbed(&shown, from, delta, size, level),
                };
                self.pans.record(now, delta);
            }
        }
        // Often in the frame of its last move
        if gestures.released && !eyes && !still {
            // A pan goes on by itself, as fast as it went at the end, slowing down to a stop;
            // the target on the land once it is over. Never as far as the horizon up the view,
            // as tilted as it is shown.
            let shown = self
                .shown
                .map_or(camera.pitch, |shown| shown.pitch)
                .min(TOP);
            let horizon = shown.tan() / (FOV_Y / 2.0).tan() * height / 2.0;
            self.coast = self.pans.release(now, horizon);
            // Held on what it follows, the target stays there: on the land behind it, the
            // camera would go back as far
            if self.coast.is_none() && free {
                target_on_land(&mut camera, &land_under);
            }
            // Let go near the top: the top, a 2D map
            if camera.pitch > TOP - SNAP {
                camera.pitch = TOP;
            }
        }
        if let (Some(coast), false) = (&mut self.coast, still || eyes) {
            let (step, over) = coast.step(now);
            camera.target = pan_grabbed(&seen(&camera), None, step, size, 0.0);
            if over {
                self.coast = None;
                target_on_land(&mut camera, &land_under);
            } else {
                self.again = true;
            }
        }
        if let (Some(angle), false, false) = (gestures.turn, still, eyes) {
            // Around the land under the pointer, which stays there; around the target where it
            // is held, on the globe, and where the pointer is on the far land or the sky
            let shown = seen(&camera);
            let level = camera.target[2] as f32;
            let ground = |point: [f32; 3]| {
                land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(level)
            };
            let flat = projection.transition(&local, shown.meters_per_point(height)) <= 0.0;
            let around = gestures
                .pointer
                .filter(|_| free && flat)
                .and_then(|at| shown.hit(shown.ray(at, size), ground))
                .filter(|&at| math::length(math::between(shown.target, at)) < shown.distance);
            camera.turn(angle, around);
        }
        if let (Some(factor), false, false) = (gestures.zoom, still, eyes) {
            // Toward the land under the pointer, as web maps zoom; held on its target, toward
            // it
            let pointer = gestures.pointer.filter(|_| free);
            let zooming = self
                .zooming
                .filter(|zooming| now - zooming.last <= ZOOM_END);
            let height = zoom_view(
                &mut camera,
                factor,
                (NEAREST, self.farthest),
                pointer,
                self.size,
                &local,
                self.blend,
                &land_under,
                zooming.map(|zooming| zooming.height),
            );
            self.zooming = Some(Zooming { last: now, height });
        }
        self.camera = Some(camera);
        touched
    }

    /// In Mercator, the camera's target where the view from straight above shows nothing past
    /// the north and south ends of the world's square: it stops there, as the user pans to
    /// them, and comes away from them as it zooms out. The camera's distance is in the meters
    /// of the frame, set where it looked as the frame began.
    fn keep_in_world(&mut self) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let at = self.local.to_world(camera.target[0], camera.target[1]);
        let distance = camera.distance.min(self.farthest);
        let within = self.blend.within(&self.local, at, distance, self.size);
        if within != at {
            let [east, north] = self.local.from_world(within);
            camera.target[0] = east;
            camera.target[1] = north;
        }
    }

    /// The camera a step further on its flight to another, and to 2D or to 3D
    fn animate(&mut self) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let now = self.input.now;
        if let Some(fly) = &mut self.fly {
            let started = *fly.started.get_or_insert(now);
            let progress = ((now - started) / fly.seconds).clamp(0.0, 1.0);
            let share = ease(progress) as f32;
            let between = match &fly.arc {
                Some(arc) => arc.at(&fly.from, &fly.to, share),
                None => fly.from.between(&fly.to, share),
            };
            if fly.zoom_only {
                camera.distance = between.distance;
            } else {
                *camera = between;
            }
            if progress >= 1.0 {
                self.fly = None;
            } else {
                self.again = true;
            }
        }
        // A step to 2D or to 3D
        if let Some(glide) = &mut self.glide {
            let started = *glide.started.get_or_insert(now);
            let progress = ((now - started) / GLIDE).clamp(0.0, 1.0);
            let share = ease_in_out(progress) as f32;
            camera.pitch = glide.pitch.0 + (glide.pitch.1 - glide.pitch.0) * share;
            if let Some((from, to)) = glide.yaw {
                camera.yaw = turn_toward(from, to, share);
            }
            if progress >= 1.0 {
                self.glide = None;
            } else {
                self.again = true;
            }
        }
    }

    /// The free camera's target onto the land: at once as a 2D map, and at rest where it is
    /// under the land, coming up onto it with the eye as the land under it arrives. Set before
    /// its heights came, the view would turn around a point deep under the land, and what it
    /// looks at would be off the middle of it. `land` as for [`Rig::advance`].
    fn settle(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let local = self.local;
        let land_under = |east: f64, north: f64| land(local.to_world(east, north));
        let idle = self.grip == Grip::Free && !self.still && self.input.drag.is_none();
        if idle && camera.pitch >= TOP - FLAT {
            // As a 2D map: on the ground under the target
            target_on_land(camera, &land_under);
        }
        let resting = idle && self.fly.is_none() && self.coast.is_none();
        if let (true, Some(land)) = (resting, land_under(camera.target[0], camera.target[1])) {
            let under = f64::from(land) - camera.target[2];
            if under > SETTLED {
                let share = 1.0 - (-f64::from(self.input.dt) / ONTO_LAND).exp();
                camera.target[2] += if under < 2.0 * SETTLED {
                    under
                } else {
                    under * share
                };
                self.again = true;
            }
        }
    }

    /// Ends the frame: the camera it is drawn from, none before the view was started. Never
    /// under the land: against it, the camera stops. Only the view is tilted: zooming into a
    /// slope and out again, the camera is tilted as it was. Someone's eyes are where they are.
    /// `land` as for [`Rig::advance`].
    pub fn end(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) -> Option<OrbitCamera> {
        let mut shown = self.camera?;
        shown.shift = self.shift();
        let local = self.local;
        // Where the land isn't there yet, nothing stands in the way
        let land_at = |point: [f32; 3]| {
            land(local.to_world(f64::from(point[0]), f64::from(point[1])))
                .unwrap_or(f32::NEG_INFINITY)
        };
        let eyes = self.grip == Grip::Eyes;
        if !eyes {
            shown.keep_above(land_at, CLEARANCE);
            self.shown_pitch = Some(shown.pitch);
            // Zoomed out, less and less of the tilt, as on Google Maps: straight down at the
            // globe at the farthest, the tilt kept to zoom back in
            let kept = self.blend.tilt_shown(&local, shown.distance, self.size);
            shown.pitch = TOP - (TOP - shown.pitch).max(0.0) * kept;
        }
        // From the last camera to the new one, never under the land on the way
        if let Some((from, started)) = &mut self.switch {
            let now = self.input.now;
            let progress = ((now - *started.get_or_insert(now)) / SWITCH).clamp(0.0, 1.0);
            if progress < 1.0 {
                shown = from.between(&shown, ease_in_out(progress) as f32);
                shown.keep_above(land_at, CLEARANCE);
                self.again = true;
            } else {
                self.switch = None;
            }
        }
        self.shown = Some(shown);
        if eyes {
            self.shown_pitch = Some(shown.pitch);
        }
        Some(shown)
    }
}

/// The target on the land, the eye where it is: where the way from the eye through the target
/// meets the land, so that the view doesn't move; held where the land isn't there yet
fn target_on_land(camera: &mut OrbitCamera, land_under: &impl Fn(f64, f64) -> Option<f32>) {
    if land_under(camera.target[0], camera.target[1]).is_none() {
        return;
    }
    let eye = camera.eye();
    let level = camera.target[2] as f32;
    let ground = |p: [f32; 3]| land_under(f64::from(p[0]), f64::from(p[1])).unwrap_or(level);
    let ahead = math::normalize(math::between(eye, camera.target));
    let on_land = camera
        .hit(ahead, ground)
        .filter(|place| land_under(place[0], place[1]).is_some());
    if let Some(place) = on_land {
        camera.distance = math::length(math::between(eye, place)).max(NEAREST);
        camera.target = place;
    }
}

/// The camera that turns around the land, from one that was someone's eyes looking up: from
/// the same place, to the same side, tilted as low as it goes. Looking up, its target is over
/// its eye, and zooming out would take the eye down under the land. None for one that looks
/// down enough: it stays as it is.
fn out_of_eyes(camera: &OrbitCamera) -> Option<OrbitCamera> {
    (camera.pitch < LOWEST)
        .then(|| OrbitCamera::looking_from(camera.eye(), camera.yaw, LOWEST, camera.distance))
}

/// The target of a camera panned by the points `delta` its view, `size` points wide and high,
/// was dragged from `from`: the land at `level` that was under the pointer is under it again,
/// through the camera as the view shows it, `seen`. Without a place the drag comes from, or
/// toward the horizon, where a point of the view is too much land, the land in the middle of
/// the view goes as far as the pointer.
fn pan_grabbed(
    seen: &OrbitCamera,
    from: Option<[f32; 2]>,
    delta: [f32; 2],
    size: [f32; 2],
    level: f32,
) -> [f64; 3] {
    let eye = seen.eye();
    // Where the way from the eye through a point of the view meets the level
    let on_level = |at: [f32; 2]| {
        let way = seen.ray(at, size);
        let along = (f64::from(level) - eye[2]) / f64::from(way[2]);
        (way[2] < 0.0 && along <= PAN_REACH * f64::from(seen.distance))
            .then(|| [0, 1].map(|k| eye[k] + f64::from(way[k]) * along))
    };
    let grabbed = from.and_then(|from| {
        let to = [from[0] + delta[0], from[1] + delta[1]];
        Some((on_level(from)?, on_level(to)?))
    });
    let Some((was, is)) = grabbed else {
        let mut panned = *seen;
        panned.pan(delta[0], delta[1], size[1]);
        return panned.target;
    };
    let mut target = seen.target;
    target[0] += was[0] - is[0];
    target[1] += was[1] - is[1];
    target
}

/// Zooms a camera by `factor`, within `limits`, on a view `size` points wide and high: toward
/// the land under `pointer`, as web maps zoom, else toward the middle of the view. `land_under`
/// gives the height of the land at a point east and north in `local`, where it is there. A
/// zoom keeps the height of the land it started toward, `held` from its last
/// step, and gives it for its next: each step finds the place under the pointer at that level,
/// so that the land coming in under it as the zoom goes doesn't change where it zooms to.
#[allow(clippy::too_many_arguments)]
fn zoom_view(
    camera: &mut OrbitCamera,
    factor: f32,
    limits: (f32, f32),
    pointer: Option<[f32; 2]>,
    view_size: [f32; 2],
    local: &Local,
    projection: Blend,
    land_under: &impl Fn(f64, f64) -> Option<f32>,
    held: Option<Option<f32>>,
) -> Option<f32> {
    let flat = projection.transition(local, camera.meters_per_point(view_size[1])) <= 0.0;
    // On the globe, the land under the pointer as the globe is drawn, the camera tilted as
    // shown, at the target's height
    if let (Some(at), false) = (pointer, flat) {
        let shown = |camera: &OrbitCamera| {
            let mut seen = *camera;
            let kept = globe::tilt_shown(local, seen.distance, view_size);
            seen.pitch = TOP - (TOP - seen.pitch).max(0.0) * kept;
            seen
        };
        globe::zoom_toward(camera, factor, limits, at, view_size, local, shown);
        return held.flatten();
    }
    // In Mercator far out, the camera shows less than its tilt: toward the land under the
    // pointer as the view shows it, the tilt kept
    let kept = projection.tilt_shown(local, camera.distance, view_size);
    if kept < 1.0 {
        let mut shown = *camera;
        shown.pitch = TOP - (TOP - shown.pitch).max(0.0) * kept;
        let height = zoom_flat(
            &mut shown, factor, limits, pointer, view_size, land_under, held,
        );
        camera.target = shown.target;
        camera.distance = shown.distance;
        return height;
    }
    zoom_flat(camera, factor, limits, pointer, view_size, land_under, held)
}

/// [`zoom_view`] of a view in Mercator, drawn as its camera is tilted
fn zoom_flat(
    camera: &mut OrbitCamera,
    factor: f32,
    limits: (f32, f32),
    pointer: Option<[f32; 2]>,
    view_size: [f32; 2],
    land_under: &impl Fn(f64, f64) -> Option<f32>,
    held: Option<Option<f32>>,
) -> Option<f32> {
    // Where the land isn't there yet, nothing stands in the way
    let land_at = |point: [f32; 3]| {
        land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(f32::NEG_INFINITY)
    };
    // Where the land isn't there yet, as zooming out shows more of it, at the target's height:
    // over none, a way from the eye would meet the first tile there under its land, and take
    // its edge for the land
    let level = camera.target[2] as f32;
    let ground =
        |point: [f32; 3]| land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(level);
    // From the view as shown, tilted over the land where it holds it
    let mut seen = *camera;
    seen.keep_above(land_at, CLEARANCE);
    let way = pointer.map(|at| seen.ray(at, view_size));
    // The height of the land under the pointer, at the zoom's first step: none where it isn't
    // there yet
    let height = held.unwrap_or_else(|| {
        let place = seen.hit(way?, ground)?;
        land_under(place[0], place[1]).map(|_| place[2] as f32)
    });
    // That level, where it is lower than most of the way up to the eye: else the target's
    let eye = seen.eye();
    let level = height
        .filter(|&height| height - level < ZOOM_HIGHEST * (eye[2] as f32 - level))
        .unwrap_or(level);
    let anchor = way.and_then(|way| {
        let along = (f64::from(level) - eye[2]) / f64::from(way[2]);
        (along > 0.0).then(|| [0, 1, 2].map(|k| eye[k] + f64::from(way[k]) * along))
    });
    let Some(anchor) = anchor else {
        camera.zoom(factor, limits);
        return height;
    };
    camera.zoom_at(factor, limits, anchor);
    // The target back on the land in the middle of the view, the eye where it is: the view
    // doesn't move, and the camera turns around the land
    let middle = camera.ray([view_size[0] / 2.0, view_size[1] / 2.0], view_size);
    if let Some(on_land) = camera.hit(middle, ground) {
        let eye = camera.eye();
        let distance = math::length(math::between(eye, on_land));
        if (limits.0..=limits.1).contains(&distance) {
            camera.target = on_land;
            camera.distance = distance;
        }
    }
    height
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held on something that isn't anywhere yet, and someone's eyes that are nowhere yet
    const HELD: Viewpoint = Viewpoint::Follow { id: 0, at: None };
    const EYES: Viewpoint = Viewpoint::Eyes { id: 0, at: None };

    /// Flat land at a height everywhere
    fn level(height: f32) -> impl Fn([f64; 2]) -> Option<f32> {
        move |_| Some(height)
    }

    /// A view 1600 by 1000 points at 45° north, its camera tilted, 2 km from a target on land
    /// 100 m up
    fn tilted() -> Rig {
        let mut view = Rig::new();
        view.local = Local::new(45.0, 6.0);
        let mut camera = OrbitCamera::top([0.0, 0.0, 100.0], 2000.0);
        camera.pitch = 0.6;
        view.camera = Some(camera);
        view
    }

    /// The view flat, as once it has unrolled the globe
    fn in_mercator(view: &mut Rig) {
        view.projection = Projection::Mercator;
        view.blend = Blend::of(Projection::Mercator);
    }

    /// A frame of the view at `now` with the user's `moves`, over flat land 100 m up: whether
    /// they moved it, and the camera shown
    fn frame(
        view: &mut Rig,
        now: f64,
        viewpoint: Viewpoint,
        moves: Gestures,
    ) -> (bool, OrbitCamera) {
        let land = level(100.0);
        let gestures = Gestures {
            now,
            dt: 1.0 / 60.0,
            ..moves
        };
        view.begin(&gestures, [1600.0, 1000.0], Local::default);
        view.start(|| OrbitCamera::top([0.0, 0.0, 100.0], 1000.0));
        let touched = view.advance(&viewpoint, &land);
        (touched, view.end(&land).unwrap())
    }

    fn drag(drag: Drag, delta: [f32; 2]) -> Gestures {
        Gestures {
            drag: Some((drag, delta)),
            ..Gestures::default()
        }
    }

    /// Where a place of the view's frame is in the world
    fn world(view: &Rig, camera: &OrbitCamera) -> [f64; 2] {
        view.local.to_world(camera.target[0], camera.target[1])
    }

    #[test]
    fn the_first_camera_is_the_one_the_view_is_started_with_in_its_dimension() {
        let mut view = Rig::new();
        let (touched, camera) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        assert!(!touched && !view.is_moving());
        assert_eq!(camera.distance, 1000.0);
        // In 2D before its first frame: straight down, whatever it is started with
        let mut view = Rig::new();
        view.set_flat(true);
        view.begin(&Gestures::default(), [1600.0, 1000.0], Local::default);
        view.start(|| OrbitCamera::fit([0.0; 3], 100.0));
        assert_eq!(view.camera().unwrap().pitch, TOP);
        // And never farther than the whole globe on the view
        view.set_camera(OrbitCamera::top([0.0; 3], 1e9));
        view.start(|| unreachable!());
        assert_eq!(view.camera().unwrap().distance, view.farthest());
    }

    #[test]
    fn a_drag_pans_the_free_camera_and_turns_the_one_held_on_its_target() {
        let mut view = tilted();
        let before = view.camera.unwrap();
        let at = world(&view, &before);
        let (touched, _) = frame(
            &mut view,
            0.0,
            Viewpoint::Free,
            drag(Drag::Pan, [50.0, 0.0]),
        );
        let after = view.camera.unwrap();
        assert!(touched);
        // The land follows the pointer to the right: the camera looks further west
        assert!(world(&view, &after)[0] < at[0]);
        assert_eq!((after.yaw, after.pitch), (before.yaw, before.pitch));
        // With a modifier or another button, it turns around its target
        let mut view = tilted();
        frame(
            &mut view,
            0.0,
            Viewpoint::Free,
            drag(Drag::Turn, [50.0, 0.0]),
        );
        let after = view.camera.unwrap();
        assert_ne!(after.yaw, before.yaw);
        assert_eq!(world(&view, &after), at);
        // Held on its target, every drag turns it
        let mut view = tilted();
        frame(&mut view, 0.0, HELD, drag(Drag::Pan, [50.0, 0.0]));
        let after = view.camera.unwrap();
        assert_ne!(after.yaw, before.yaw);
        assert_eq!(world(&view, &after), at);
        // Someone's eyes stay where they are
        let mut view = tilted();
        let (touched, shown) = frame(&mut view, 0.0, EYES, drag(Drag::Pan, [50.0, 0.0]));
        assert!(touched);
        assert_eq!(view.camera.unwrap(), before);
        assert_eq!(shown, before);
    }

    #[test]
    fn two_fingers_turn_the_view_around_the_land_under_them() {
        let turn = Gestures {
            turn: Some(0.3),
            pointer: Some([500.0, 700.0]),
            ..Gestures::default()
        };
        let under = |camera: &OrbitCamera| {
            let ray = camera.ray([500.0, 700.0], [1600.0, 1000.0]);
            camera.hit(ray, |_| 100.0).unwrap()
        };
        let mut view = tilted();
        let before = view.camera.unwrap();
        let (touched, _) = frame(&mut view, 0.0, Viewpoint::Free, turn);
        let after = view.camera.unwrap();
        assert!(touched);
        // The land goes clockwise: the camera looks further counterclockwise
        assert!((after.yaw - (std::f32::consts::TAU - 0.3)).abs() < 1e-4);
        assert_eq!(
            (after.pitch, after.distance),
            (before.pitch, before.distance)
        );
        let (was, is) = (under(&before), under(&after));
        assert!(math::length(math::between(was, is)) < 1.0, "{was:?} {is:?}");
        assert_ne!(world(&view, &after), world(&tilted(), &before));
        // Held on its target, around it
        let mut view = tilted();
        frame(&mut view, 0.0, HELD, turn);
        let after = view.camera.unwrap();
        assert_ne!(after.yaw, before.yaw);
        assert_eq!(world(&view, &after), world(&tilted(), &before));
        // Someone's eyes stay where they are
        let mut view = tilted();
        frame(&mut view, 0.0, EYES, turn);
        assert_eq!(view.camera.unwrap(), before);
    }

    #[test]
    fn a_pan_let_go_goes_on_by_itself_to_a_stop() {
        let mut view = tilted();
        let mut now = 0.0;
        for _ in 0..20 {
            now += 1.0 / 60.0;
            frame(
                &mut view,
                now,
                Viewpoint::Free,
                drag(Drag::Pan, [10.0, 0.0]),
            );
        }
        let let_go = world(&view, &view.camera.unwrap());
        let released = Gestures {
            released: true,
            ..Gestures::default()
        };
        frame(&mut view, now, Viewpoint::Free, released);
        assert!(view.coast.is_some() && view.is_moving());
        for _ in 0..120 {
            now += 1.0 / 60.0;
            frame(&mut view, now, Viewpoint::Free, Gestures::default());
        }
        // Further the same way, then still
        assert!(view.coast.is_none() && !view.is_moving());
        let stopped = world(&view, &view.camera.unwrap());
        assert!(stopped[0] < let_go[0], "{stopped:?} {let_go:?}");
        // A move of the user's stops it at once
        let mut view = tilted();
        for k in 1..=20 {
            let now = f64::from(k) / 60.0;
            frame(
                &mut view,
                now,
                Viewpoint::Free,
                drag(Drag::Pan, [10.0, 0.0]),
            );
        }
        frame(&mut view, 20.0 / 60.0, Viewpoint::Free, released);
        frame(
            &mut view,
            21.0 / 60.0,
            Viewpoint::Free,
            drag(Drag::Turn, [1.0, 0.0]),
        );
        assert!(view.coast.is_none());
    }

    #[test]
    fn a_pan_let_go_as_it_moves_goes_on_until_the_view_is_pressed() {
        let mut view = tilted();
        for k in 1..=20 {
            let moves = Gestures {
                released: k == 20,
                ..drag(Drag::Pan, [10.0, 0.0])
            };
            frame(&mut view, f64::from(k) / 60.0, Viewpoint::Free, moves);
        }
        assert!(view.coast.is_some());
        let pressed = Gestures {
            pressed: true,
            ..Gestures::default()
        };
        frame(&mut view, 21.0 / 60.0, Viewpoint::Free, pressed);
        assert!(view.coast.is_none());
    }

    #[test]
    fn a_tilt_let_go_near_the_top_ends_at_the_top() {
        let mut view = tilted();
        view.camera.as_mut().unwrap().pitch = TOP - SNAP / 2.0;
        assert!(!view.is_flat());
        let released = Gestures {
            released: true,
            ..Gestures::default()
        };
        frame(&mut view, 0.0, Viewpoint::Free, released);
        assert_eq!(view.camera.unwrap().pitch, TOP);
        assert!(view.is_flat());
    }

    #[test]
    fn a_zoom_goes_toward_the_pointer_or_toward_the_target_it_is_held_on() {
        let zoom = Gestures {
            zoom: Some(0.8),
            pointer: Some([500.0, 800.0]),
            ..Gestures::default()
        };
        let mut view = tilted();
        let before = view.camera.unwrap();
        let (touched, _) = frame(&mut view, 0.0, Viewpoint::Free, zoom);
        let after = view.camera.unwrap();
        assert!(touched);
        assert!(after.eye()[2] < before.eye()[2]);
        assert_ne!(world(&view, &after), world(&tilted(), &before));
        // Held: nearer its target, which stays; from no farther than it starts being held
        let mut view = tilted();
        frame(&mut view, 0.0, HELD, Gestures::default());
        assert_eq!(view.camera.unwrap().distance, FOLLOW_DISTANCE);
        frame(&mut view, 0.1, HELD, zoom);
        let after = view.camera.unwrap();
        assert!((after.distance - FOLLOW_DISTANCE * 0.8).abs() < 1e-2);
        assert_eq!(world(&view, &after), world(&tilted(), &before));
    }

    #[test]
    fn a_flight_starts_at_once_and_slows_down_to_its_end() {
        assert_eq!(ease(0.0), 0.0);
        assert!((ease(1.0) - 1.0).abs() < 1e-6);
        let steps: Vec<f64> = (0..=1000).map(|i| ease(f64::from(i) / 1000.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0]));
        // Under way from its first steps, and its fastest well under the 3 of one slow at
        // both ends
        let first = (steps[10] - steps[0]) / 0.01;
        let fastest = steps
            .windows(2)
            .map(|w| (w[1] - w[0]) * 1000.0)
            .fold(0.0, f64::max);
        assert!(first > 0.3 && first < 0.5, "{first}");
        assert!(fastest < 2.4, "{fastest}");
        // Most of the way done at half the time, the rest a gentle landing
        assert!((ease(0.5) - 0.8024).abs() < 1e-3, "{}", ease(0.5));
    }

    #[test]
    fn a_flight_takes_as_long_as_its_way() {
        let from = OrbitCamera::fit([0.0; 3], 500.0);
        // A turn alone: still eased
        let turned = OrbitCamera { yaw: 1.0, ..from };
        assert_eq!(Fly::to(from, turned, 2.0e7).seconds, SHORTEST_FLY);
        // A zoom alone: as long as the zoom
        let far = OrbitCamera {
            distance: from.distance * 8.0,
            ..from
        };
        let zoom = Fly::to(from, far, 2.0e7).seconds;
        assert!(
            (zoom - 8.0_f64.ln() / 1.42 / ARC_PACE).abs() < 1e-3,
            "{zoom}"
        );
        // Across the land, longer the further, up to across the world
        let near = Fly::to(
            from,
            OrbitCamera {
                target: [3_000.0, 0.0, 0.0],
                ..from
            },
            2.0e7,
        );
        let away = Fly::to(
            from,
            OrbitCamera {
                target: [300_000.0, 0.0, 0.0],
                ..from
            },
            2.0e7,
        );
        assert!(near.seconds < away.seconds && away.seconds <= LONGEST_FLY);
    }

    #[test]
    fn a_step_of_zoom_on_the_way_to_another_camera_still_goes_there() {
        let mut view = tilted();
        let mut to = view.camera.unwrap();
        to.target = [3000.0, 1000.0, 100.0];
        to.distance = 1000.0;
        let there = world(&view, &to);
        view.fly_to(to);
        frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        frame(&mut view, 0.1, Viewpoint::Free, Gestures::default());
        view.zoom_by(0.5);
        frame(&mut view, 0.2, Viewpoint::Free, Gestures::default());
        let (_, camera) = frame(&mut view, 60.0, Viewpoint::Free, Gestures::default());
        assert!(!view.is_moving());
        assert!((camera.distance - 500.0).abs() < 1.0, "{}", camera.distance);
        let at = world(&view, &camera);
        assert!((at[0] - there[0]).abs() < 1e-7 && (at[1] - there[1]).abs() < 1e-7);
    }

    #[test]
    fn the_camera_flies_to_another_until_the_user_moves_it() {
        let mut view = tilted();
        let to = OrbitCamera::fit([300.0, 200.0, 100.0], 150.0);
        view.fly_to(to);
        assert!(view.is_flying());
        let (_, start) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        assert!(view.is_moving());
        let seconds = view.fly.unwrap().seconds;
        let (_, half) = frame(
            &mut view,
            seconds / 2.0,
            Viewpoint::Free,
            Gestures::default(),
        );
        assert!(half.distance < start.distance && half.distance > to.distance);
        frame(&mut view, seconds, Viewpoint::Free, Gestures::default());
        assert!(!view.is_flying());
        // There, in the frame that followed the camera
        let there = view.camera.unwrap();
        assert!(
            (there.distance / to.distance - 1.0).abs() < 1e-3,
            "{there:?}"
        );
        let (a, b) = (world(&view, &there), world(&tilted(), &to));
        assert!((a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
        assert_eq!(there.pitch, to.pitch);
        // Stopped by a drag where it is
        let mut view = tilted();
        view.fly_to(to);
        frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        frame(&mut view, 0.3, Viewpoint::Free, drag(Drag::Pan, [1.0, 0.0]));
        assert!(!view.is_flying());
        // In 2D, straight down
        let mut view = tilted();
        view.set_flat(true);
        view.fly_to(to);
        assert_eq!(view.fly.unwrap().to.pitch, TOP);
        view.jump_to(to);
        assert_eq!(view.camera.unwrap().pitch, TOP);
    }

    #[test]
    fn the_tilt_of_the_camera_tells_2d_from_3d() {
        let mut view = Rig::new();
        // Without a camera yet: as the next one will be
        assert!(!view.is_flat());
        view.set_flat(true);
        assert!(view.is_flat());
        view.camera = Some(OrbitCamera::top([0.0; 3], 100.0));
        assert!(view.is_flat());
        // Tilted by the user
        view.camera.as_mut().unwrap().pitch = 1.0;
        assert!(!view.is_flat());
        // To 2D from the controls: the camera goes to the top and north up
        view.camera.as_mut().unwrap().yaw = 1.0;
        view.glide_flat(true);
        assert!(view.is_flat() && view.is_gliding());
        let glide = view.glide.unwrap();
        assert_eq!((glide.pitch, glide.yaw), ((1.0, TOP), Some((1.0, 0.0))));
        // The user doesn't move it on the way
        let (touched, _) = frame(
            &mut view,
            0.0,
            Viewpoint::Free,
            drag(Drag::Pan, [50.0, 0.0]),
        );
        assert!(!touched);
        frame(&mut view, GLIDE, Viewpoint::Free, Gestures::default());
        assert!(!view.is_gliding());
        assert_eq!(view.camera.unwrap().pitch, TOP);
        // And back at once: tilted from the top
        view.set_flat(false);
        assert!(!view.is_flat() && view.glide.is_none());
        assert_eq!(view.camera.unwrap().pitch, TILT);
        // Held where it is going: the dimension it was going to is kept
        view.glide_flat(true);
        view.hold();
        assert!(!view.is_gliding() && view.flat);
    }

    #[test]
    fn the_target_shows_in_the_middle_of_what_the_padding_leaves() {
        let mut view = tilted();
        let (_, centered) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        let at = |camera: &OrbitCamera| {
            let target = camera.target.map(|v| v as f32);
            camera.project(target, [1600.0, 1000.0]).unwrap()
        };
        let middle = at(&centered);
        assert!((middle[0] - 800.0).abs() < 0.5 && (middle[1] - 500.0).abs() < 0.5);
        // 400 points on the left and 300 at the bottom covered: in the middle of the rest
        view.set_padding([0.0, 0.0, 300.0, 400.0]);
        let (_, padded) = frame(&mut view, 1.0, Viewpoint::Free, Gestures::default());
        let shown = at(&padded);
        assert!((shown[0] - 1000.0).abs() < 0.5, "{shown:?}");
        assert!((shown[1] - 350.0).abs() < 0.5, "{shown:?}");
        // Looking the same way: only the lens moved
        assert_eq!((padded.yaw, padded.pitch), (centered.yaw, centered.pitch));
        // A point under the pointer comes back from it
        let ray = padded.ray(shown, [1600.0, 1000.0]);
        let toward = math::normalize(math::between(padded.eye(), padded.target));
        assert!(math::dot(ray, toward) > 0.99999, "{ray:?} {toward:?}");
        // Never so far the target leaves the view
        view.set_padding([0.0, 0.0, 0.0, 5000.0]);
        let (_, far) = frame(&mut view, 2.0, Viewpoint::Free, Gestures::default());
        assert!(at(&far)[0] < 1600.0);
    }

    #[test]
    fn the_host_s_tilt_is_the_camera_s_in_3d() {
        // The first camera at it, in place of the fitted one
        let mut view = Rig::new();
        view.set_tilt(Some(0.2));
        let (_, camera) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        assert!((camera.pitch - 0.2).abs() < 1e-5, "{}", camera.pitch);
        assert_eq!(view.tilt(), Some(0.2));
        // At once where it is, and the fits after it at it too
        view.set_tilt(Some(0.4));
        assert_eq!(view.camera.unwrap().pitch, 0.4);
        view.jump_to(OrbitCamera::fit([0.0; 3], 500.0));
        assert_eq!(view.camera.unwrap().pitch, 0.4);
        // Never past the lowest, nor as far as straight down
        view.set_tilt(Some(-1.0));
        assert_eq!(view.camera.unwrap().pitch, LOWEST);
        view.set_tilt(Some(TOP));
        assert!(view.camera.unwrap().pitch < TOP - FLAT);
        // In 2D, straight down still; back in 3D, at it
        view.set_tilt(Some(0.3));
        view.set_flat(true);
        view.set_tilt(Some(0.25));
        assert_eq!(view.camera.unwrap().pitch, TOP);
        view.set_flat(false);
        assert_eq!(view.camera.unwrap().pitch, 0.25);
        view.set_flat(true);
        view.glide_flat(false);
        assert_eq!(view.glide.unwrap().pitch.1, 0.25);
        // None: where it is stays, the fits fit again
        view.hold();
        view.set_tilt(None);
        let fitted = OrbitCamera::fit([0.0; 3], 500.0);
        view.jump_to(fitted);
        assert_eq!(view.camera.unwrap().pitch, fitted.pitch);
    }

    #[test]
    fn a_turn_let_go_around_what_it_follows_keeps_its_distance() {
        // Held over the land, nearer than the land behind it: let go, it stays as near
        let mut view = tilted();
        frame(&mut view, 0.0, HELD, Gestures::default());
        let mut camera = view.camera.unwrap();
        camera.target[2] = 140.0;
        camera.distance = 30.0;
        view.camera = Some(camera);
        frame(&mut view, 0.1, HELD, drag(Drag::Turn, [20.0, 10.0]));
        let released = Gestures {
            released: true,
            ..Gestures::default()
        };
        frame(&mut view, 0.2, HELD, released);
        let after = view.camera.unwrap();
        assert_eq!(after.distance, 30.0);
        assert_eq!(after.target[2], 140.0);
    }

    #[test]
    fn a_flight_started_as_the_camera_leaves_another_for_the_free_one_goes_on() {
        let mut view = tilted();
        frame(&mut view, 0.0, HELD, Gestures::default());
        let whole = OrbitCamera::fit([0.0, 0.0, 100.0], 3000.0);
        view.fly_to(whole);
        frame(&mut view, 0.1, Viewpoint::Free, Gestures::default());
        assert!(view.is_flying());
        // Leaving the free one for another: it stops there
        frame(&mut view, 0.2, HELD, Gestures::default());
        assert!(!view.is_flying());
    }

    #[test]
    fn the_host_s_distance_is_the_following_camera_s() {
        // Taken as the camera starts to follow, in place of the default
        let mut view = tilted();
        view.set_follow_distance(Some(40.0));
        frame(&mut view, 0.0, HELD, Gestures::default());
        assert_eq!(view.camera.unwrap().distance, 40.0);
        assert_eq!(view.follow_distance(), Some(40.0));
        // At once while it follows, never nearer than the nearest
        view.set_follow_distance(Some(80.0));
        assert_eq!(view.camera.unwrap().distance, 80.0);
        view.set_follow_distance(Some(1.0));
        assert_eq!(view.camera.unwrap().distance, NEAREST);
        // Not where the camera is free
        let mut free = tilted();
        let before = free.camera.unwrap().distance;
        free.set_follow_distance(Some(40.0));
        assert_eq!(free.camera.unwrap().distance, before);
    }

    #[test]
    fn the_compass_turns_the_map_north_up_as_tilted_as_it_is() {
        let mut view = Rig::new();
        // No camera yet: nothing to turn
        view.face_north();
        assert!(view.glide.is_none() && view.heading().is_none());
        let mut camera = OrbitCamera::top([0.0; 3], 100.0);
        (camera.yaw, camera.pitch) = (2.0, 0.9);
        view.camera = Some(camera);
        view.face_north();
        let glide = view.glide.unwrap();
        assert_eq!((glide.pitch, glide.yaw), ((0.9, 0.9), Some((2.0, 0.0))));
        assert!(!view.is_flat());
    }

    #[test]
    fn the_camera_never_shows_from_under_the_land() {
        // Looking nearly along the land from 20 m away: the eye would be under it
        let mut view = tilted();
        let camera = view.camera.as_mut().unwrap();
        (camera.pitch, camera.distance) = (LOWEST, 20.0);
        let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        assert!(shown.eye()[2] >= 100.0 + f64::from(CLEARANCE) - 1e-3);
        // The camera keeps the user's tilt, to come back to away from the land
        assert_eq!(view.camera.unwrap().pitch, LOWEST);
    }

    #[test]
    fn a_target_under_the_land_comes_up_onto_it_at_rest() {
        let mut view = tilted();
        view.camera.as_mut().unwrap().target[2] = 0.0;
        let mut now = 0.0;
        frame(&mut view, now, Viewpoint::Free, Gestures::default());
        let first = view.camera.unwrap().target[2];
        assert!(first > 0.0 && first < 100.0 && view.is_moving());
        for _ in 0..200 {
            now += 1.0 / 60.0;
            frame(&mut view, now, Viewpoint::Free, Gestures::default());
        }
        assert!((view.camera.unwrap().target[2] - 100.0).abs() < 1e-6);
        assert!(!view.is_moving());
    }

    #[test]
    fn the_view_eases_to_the_camera_of_its_next_viewpoint() {
        let mut view = tilted();
        let (_, from) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        // Someone's eyes 200 m over the land, looking east and down
        let eyes = |id: u32, yaw: f32| Viewpoint::Eyes {
            id,
            at: Some(Eyes {
                at: [0.0, 0.0, 300.0],
                yaw,
                pitch: 0.5,
                ahead: 100.0,
                roll: 0.0,
            }),
        };
        let (_, first) = frame(&mut view, 1.0, eyes(1, 1.0), Gestures::default());
        assert!((first.yaw - from.yaw).abs() < 1e-6 && view.is_moving());
        let (_, half) = frame(
            &mut view,
            1.0 + SWITCH / 2.0,
            eyes(1, 1.0),
            Gestures::default(),
        );
        assert!(half.yaw > 0.3 && half.yaw < 0.7, "{}", half.yaw);
        let (_, there) = frame(&mut view, 1.1 + SWITCH, eyes(1, 1.0), Gestures::default());
        assert!((there.yaw - 1.0).abs() < 1e-5, "{}", there.yaw);
        assert!(!view.is_moving());
        // The same eyes turning: followed at once
        let (_, turned) = frame(&mut view, 3.0, eyes(1, 1.2), Gestures::default());
        assert!((turned.yaw - 1.2).abs() < 1e-5 && !view.is_moving());
        // Other eyes: eased to again
        let (_, other) = frame(&mut view, 4.0, eyes(2, 2.0), Gestures::default());
        assert!((other.yaw - 1.2).abs() < 1e-5 && view.is_moving());
    }

    #[test]
    fn in_mercator_the_camera_stops_where_the_world_fills_the_view_and_at_its_ends() {
        let mut view = tilted();
        in_mercator(&mut view);
        // From too far: no farther than the world as wide as the view, 1600 by 1000 points
        let mut camera = OrbitCamera::top([0.0, 0.0, 0.0], 1e9);
        view.set_camera(camera);
        let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        // But for its target brought onto the land, 100 m up
        let farthest = view.farthest();
        assert!((shown.distance - farthest).abs() < 200.0);
        let wide = f64::from(shown.meters_per_point(1000.0)) * 1600.0;
        assert!((wide / view.local().meters() - 1.0).abs() < 1e-4);
        // Panned north from 45°, as far as it goes: the top of the view is the end of the
        // world, which still fills the view, the camera nearer as the meters of the map shorten
        let mut now = 0.0;
        for _ in 0..200 {
            now += 1.0 / 60.0;
            frame(
                &mut view,
                now,
                Viewpoint::Free,
                drag(Drag::Pan, [0.0, 400.0]),
            );
        }
        let (_, shown) = frame(&mut view, now + 1.0, Viewpoint::Free, Gestures::default());
        let at = world(&view, &shown);
        assert!((at[1] - 0.5 * 1000.0 / 1600.0).abs() < 1e-3, "{at:?}");
        assert!(shown.distance < farthest * 0.85);
        assert!((shown.distance - view.farthest()).abs() < 200.0);
        let wide = f64::from(shown.meters_per_point(1000.0)) * 1600.0;
        assert!((wide / view.local().meters() - 1.0).abs() < 1e-3);
        // Tilted, it looks straight down from there, the tilt kept to zoom back in
        camera = view.camera().unwrap();
        camera.pitch = TILT;
        view.set_camera(camera);
        let (_, shown) = frame(&mut view, now + 2.0, Viewpoint::Free, Gestures::default());
        assert!((shown.pitch - TOP).abs() < 1e-3 && view.camera().unwrap().pitch == TILT);
        // The globe goes on past the pole
        let mut view = tilted();
        view.set_camera(OrbitCamera::top([0.0, 0.0, 0.0], 1e9));
        for step in 0..200 {
            let now = f64::from(step) / 60.0;
            frame(
                &mut view,
                now,
                Viewpoint::Free,
                drag(Drag::Pan, [0.0, 400.0]),
            );
        }
        let shown = view.camera().unwrap();
        assert!(world(&view, &shown)[1] < 0.05);
    }

    #[test]
    fn the_globe_unrolls_into_the_flat_map_and_rolls_back_in_a_short_while() {
        // Before its first camera: at once
        let mut view = Rig::new();
        view.set_projection(Projection::Mercator);
        assert_eq!(view.blend(), Blend::of(Projection::Mercator));
        // Far out on the globe, at 45° north
        let mut view = tilted();
        view.set_camera(OrbitCamera::top([0.0, 0.0, 0.0], 1e9));
        let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
        let on_globe = view.farthest();
        assert!(!view.is_moving() && (shown.distance - on_globe).abs() < 200.0);
        let globe_shown = |view: &Rig, shown: &OrbitCamera| {
            view.blend()
                .transition(&view.local(), shown.meters_per_point(1000.0))
        };
        assert_eq!(globe_shown(&view, &shown), 1.0);
        // To the flat map: less and less of the globe at each frame, for a tenth of a second,
        // the camera where it is
        view.set_projection(Projection::Mercator);
        assert_eq!(view.projection(), Projection::Mercator);
        let (mut now, mut last, mut frames) = (0.0, 1.0, 0);
        loop {
            now += 1.0 / 60.0;
            let (touched, shown) = frame(&mut view, now, Viewpoint::Free, Gestures::default());
            let share = globe_shown(&view, &shown);
            assert!(!touched && share <= last && last - share < 0.4, "{share}");
            assert!((shown.distance - on_globe).abs() < 200.0);
            last = share;
            if !view.is_moving() {
                break;
            }
            frames += 1;
            // The world not repeated until it is flat
            assert!(!view.blend().world_copies() || share == 0.0);
        }
        assert!((4..9).contains(&frames), "{frames}");
        assert_eq!(view.blend(), Blend::of(Projection::Mercator));
        assert!(last == 0.0 && view.blend().world_copies());
        // From the farthest of the flat map, farther than the globe's, back to the globe: the
        // camera comes nearer as the map rolls up, a little at each frame
        let flat = view.farthest();
        assert!(flat > on_globe * 1.2, "{flat} {on_globe}");
        view.set_camera(OrbitCamera::top([0.0, 0.0, 0.0], 1e9));
        frame(&mut view, now + 1.0, Viewpoint::Free, Gestures::default());
        view.set_projection(Projection::Globe);
        let (mut now, mut last) = (now + 1.0, flat);
        loop {
            now += 1.0 / 60.0;
            let (_, shown) = frame(&mut view, now, Viewpoint::Free, Gestures::default());
            assert!(shown.distance <= last + 200.0 && last - shown.distance < flat * 0.2);
            last = shown.distance;
            if !view.is_moving() {
                break;
            }
        }
        assert_eq!(view.blend(), Blend::of(Projection::Globe));
        assert!((last - on_globe).abs() < 200.0);
    }

    #[test]
    fn a_pan_keeps_the_land_it_took_under_the_pointer() {
        const SIZE: [f32; 2] = [1600.0, 1000.0];
        // Tilted near the land; and in Mercator far out, where the view shows less of the
        // camera's tilt, and from farther yet, panned across a tenth of the world
        for (distance, mercator) in [(2000.0, false), (2.0e6, true), (8.0e6, true)] {
            let mut view = tilted();
            if mercator {
                in_mercator(&mut view);
            }
            let mut camera = view.camera().unwrap();
            camera.distance = distance;
            view.set_camera(camera);
            let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
            // Taken away from the middle of the view, the land there 100 m up
            let mut at = [1200.0, 700.0];
            let place = shown.hit(shown.ray(at, SIZE), |_| 100.0).unwrap();
            let taken = view.local.to_world(place[0], place[1]);
            // Dragged left and up the view, and back down
            for step in 0..90 {
                let delta = if step < 60 { [-9.0, -4.0] } else { [3.0, 7.0] };
                at = [at[0] + delta[0], at[1] + delta[1]];
                let moves = Gestures {
                    pointer: Some(at),
                    ..drag(Drag::Pan, delta)
                };
                let now = f64::from(step + 1) / 60.0;
                let (touched, shown) = frame(&mut view, now, Viewpoint::Free, moves);
                assert!(touched);
                let [east, north] = view.local.from_world(taken);
                let under = shown
                    .project([east as f32, north as f32, 100.0], SIZE)
                    .unwrap();
                let off = (under[0] - at[0]).hypot(under[1] - at[1]);
                assert!(off < 1.0, "{distance} {step}: {under:?} for {at:?}");
            }
        }
    }

    #[test]
    fn a_pan_on_the_globe_keeps_the_land_it_took_under_the_pointer() {
        const SIZE: [f32; 2] = [1600.0, 1000.0];
        let globe_of = |view: &Rig, seen: &OrbitCamera| Globe {
            local: view.local,
            transition: view
                .blend
                .transition(&view.local, seen.meters_per_point(SIZE[1])),
            at: [seen.target[0], seen.target[1]],
        };
        // As the view turns into the globe, on it, and with the whole of it in the view; from
        // 45° and from 65° north
        for lat in [45.0, 65.0] {
            for distance in [60_000.0, 1.0e6, 6.0e6, 1.2e7] {
                let mut view = tilted();
                view.local = Local::new(lat, 6.0);
                let mut camera = view.camera().unwrap();
                camera.distance = distance;
                view.set_camera(camera);
                let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
                assert!(globe_of(&view, &shown).transition > 0.2);
                let mut at = [950.0, 620.0];
                let place = globe::land_at(&shown, &globe_of(&view, &shown), at, SIZE, |_, _| {
                    Some(100.0)
                })
                .unwrap();
                let taken = view.local.to_world(place[0], place[1]);
                for step in 0..90 {
                    let delta = if step < 60 { [-4.0, -2.0] } else { [2.0, 5.0] };
                    at = [at[0] + delta[0], at[1] + delta[1]];
                    let moves = Gestures {
                        pointer: Some(at),
                        ..drag(Drag::Pan, delta)
                    };
                    let now = f64::from(step + 1) / 60.0;
                    let (_, shown) = frame(&mut view, now, Viewpoint::Free, moves);
                    let [east, north] = view.local.from_world(view.local.nearest(taken));
                    let under = globe_of(&view, &shown)
                        .project(&shown, [east as f32, north as f32, 100.0], SIZE)
                        .unwrap();
                    let off = (under[0] - at[0]).hypot(under[1] - at[1]);
                    assert!(off < 1.0, "{lat} {distance} {step}: {under:?} for {at:?}");
                }
            }
        }
    }

    #[test]
    fn a_pan_past_the_edge_of_the_globe_or_toward_a_pole_goes_on_without_a_jump() {
        // From the middle to past the edge of the globe and back, then up and down over the
        // pole: the target never goes much farther in a frame than the middle of the view does
        for (start, delta) in [
            ([800.0, 500.0], [8.0, 0.0]),
            ([800.0, 500.0], [5.0, -7.0]),
            ([1000.0, 300.0], [0.0, 8.0]),
        ] {
            let mut view = tilted();
            view.set_camera(OrbitCamera::top([0.0; 3], 1.2e7));
            let (_, shown) = frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
            // Radians around the Earth for a frame's move at the middle of the view
            let usual = 8.7 * f64::from(shown.meters_per_point(1000.0)) / crate::geo::EARTH_RADIUS;
            let place = |view: &Rig| {
                let [x, y] = world(view, &view.camera().unwrap());
                let (lat, lon) = crate::geo::mercator_inverse(x, y);
                let (lat, lon) = (lat.to_radians(), lon.to_radians());
                [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
            };
            let (mut at, mut last) = (start, place(&view));
            for step in 0..200 {
                let way = if step < 100 { 1.0 } else { -1.0 };
                let delta = delta.map(|v: f32| v * way);
                at = [at[0] + delta[0], at[1] + delta[1]];
                let moves = Gestures {
                    pointer: Some(at),
                    ..drag(Drag::Pan, delta)
                };
                frame(
                    &mut view,
                    f64::from(step + 1) / 60.0,
                    Viewpoint::Free,
                    moves,
                );
                let next = place(&view);
                let moved = (0..3)
                    .map(|k| (next[k] - last[k]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                assert!(
                    moved.is_finite() && moved < 6.0 * usual,
                    "{step}: {moved} {usual}"
                );
                last = next;
            }
        }
    }

    #[test]
    fn in_mercator_a_pan_shows_as_much_of_the_world_north_or_south() {
        // How many times the width of the world's square the view shows
        let share = |view: &Rig, shown: &OrbitCamera| {
            f64::from(shown.meters_per_point(1000.0)) * 1600.0 / view.local().meters()
        };
        // From the farthest, where the world fills the view, and from three times nearer
        for nearer in [1.0, 3.0] {
            let mut view = tilted();
            in_mercator(&mut view);
            view.set_camera(OrbitCamera::top([0.0, 0.0, 0.0], 1e9));
            frame(&mut view, 0.0, Viewpoint::Free, Gestures::default());
            let mut camera = view.camera().unwrap();
            camera.distance /= nearer;
            view.set_camera(camera);
            let (_, shown) = frame(&mut view, 0.1, Viewpoint::Free, Gestures::default());
            let first = share(&view, &shown);
            assert!((first - 1.0 / f64::from(nearer)).abs() < 1e-3, "{first}");
            // North to the end of the world, then south across the equator to the other
            let mut now = 0.1;
            let mut farthest_south: f64 = 0.0;
            for step in 0..600 {
                now += 1.0 / 60.0;
                let down = if step < 200 { 400.0 } else { -400.0 };
                let moves = drag(Drag::Pan, [0.0, down]);
                let (_, shown) = frame(&mut view, now, Viewpoint::Free, moves);
                let now_shown = share(&view, &shown);
                assert!(
                    (now_shown / first - 1.0).abs() < 1e-3,
                    "{step}: {now_shown}"
                );
                farthest_south = farthest_south.max(world(&view, &shown)[1]);
            }
            assert!(farthest_south > 0.6, "{farthest_south}");
        }
    }

    #[test]
    fn the_camera_follows_a_place_and_turns_with_its_heading() {
        let mut view = tilted();
        let follow = |east: f32, heading: f32| Viewpoint::Follow {
            id: 0,
            at: Some(Followed {
                at: [east, 0.0, 150.0],
                heading,
            }),
        };
        // Taken from far: no farther than it starts from what it follows, looking as it did
        frame(&mut view, 0.0, follow(0.0, 0.0), Gestures::default());
        let camera = view.camera.unwrap();
        assert_eq!(camera.distance, FOLLOW_DISTANCE);
        assert_eq!((camera.yaw, camera.target[2]), (0.0, 150.0));
        // The place moves east and turns: the target with it at once, the camera's turn after
        // it, most of the way in half a second
        let before = world(&view, &camera);
        let mut now = 0.0;
        frame(&mut view, now, follow(50.0, 1.0), Gestures::default());
        let camera = view.camera.unwrap();
        assert!(world(&view, &camera)[0] > before[0]);
        assert!(camera.yaw > 0.0 && camera.yaw < 0.1 && view.is_moving());
        for _ in 0..30 {
            now += 1.0 / 60.0;
            frame(&mut view, now, follow(50.0, 1.0), Gestures::default());
        }
        let half = view.camera.unwrap().yaw;
        assert!(half > 0.55 && half < 0.75, "{half}");
        for _ in 0..600 {
            now += 1.0 / 60.0;
            frame(&mut view, now, follow(50.0, 1.0), Gestures::default());
        }
        assert!((view.camera.unwrap().yaw - 1.0).abs() < 2e-3);
        assert!(!view.is_moving());
        // What the user turned is kept from the heading
        frame(
            &mut view,
            now,
            follow(50.0, 1.0),
            drag(Drag::Pan, [80.0, 0.0]),
        );
        let turned = view.camera.unwrap().yaw - 1.0;
        assert!(turned.abs() > 0.05, "{turned}");
        for _ in 0..600 {
            now += 1.0 / 60.0;
            frame(&mut view, now, follow(50.0, 2.0), Gestures::default());
        }
        let kept = view.camera.unwrap().yaw - 2.0;
        assert!((kept - turned).abs() < 5e-3, "{kept} for {turned}");
        // In 2D north up stays, whatever the heading
        view.set_flat(true);
        frame(&mut view, now, follow(50.0, 3.0), Gestures::default());
        assert_eq!(view.camera.unwrap().yaw, 0.0);
    }

    #[test]
    fn someone_s_eyes_are_where_they_are_and_a_drag_looks_around_until_let_go() {
        let mut view = tilted();
        let eyes = Viewpoint::Eyes {
            id: 0,
            at: Some(Eyes {
                at: [10.0, 20.0, 300.0],
                yaw: 0.5,
                pitch: 0.2,
                ahead: 100.0,
                roll: 0.0,
            }),
        };
        // Long enough for the view to have eased there
        frame(&mut view, 0.0, eyes, Gestures::default());
        let (_, shown) = frame(&mut view, 2.0, eyes, Gestures::default());
        // In the frame of the first of the two, which followed the camera since
        assert!((shown.eye()[2] - 300.0).abs() < 1e-3);
        assert!((shown.yaw - 0.5).abs() < 1e-6 && (shown.pitch - 0.2).abs() < 1e-6);
        assert_eq!(shown.distance, 100.0);
        // A drag to the left looks to the right, one down looks up
        let (_, around) = frame(&mut view, 2.1, eyes, drag(Drag::Pan, [-100.0, 50.0]));
        assert!(around.yaw > 0.55 && around.pitch < 0.18, "{around:?}");
        assert!((around.eye()[2] - 300.0).abs() < 1e-3);
        // Let go: back to where the eyes look
        let mut now = 2.1;
        for _ in 0..120 {
            now += 1.0 / 60.0;
            frame(&mut view, now, eyes, Gestures::default());
        }
        let back = view.camera.unwrap();
        assert!((back.yaw - 0.5).abs() < 1e-6 && (back.pitch - 0.2).abs() < 1e-6);
        assert!(!view.is_moving());
        // Never as far as straight up, where the view would flatten
        let (_, up) = frame(&mut view, now, eyes, drag(Drag::Pan, [0.0, 5000.0]));
        assert_eq!(up.pitch, 0.2 - TOP);
        let level = Viewpoint::Eyes {
            id: 0,
            at: Some(Eyes {
                at: [10.0, 20.0, 300.0],
                yaw: 0.5,
                pitch: -0.1,
                ahead: 100.0,
                roll: 0.0,
            }),
        };
        let (_, up) = frame(&mut view, now, level, drag(Drag::Pan, [0.0, 5000.0]));
        assert_eq!(up.pitch, -EYES_STEEPEST);
    }

    #[test]
    fn a_flight_ends_as_it_would_have_been_set_where_it_ends() {
        // A flight set from a view at the equator to a place 1 km wide at 60° north: the place,
        // twice as wide in the meters there, fitted twice as far. Once the frame has followed
        // the camera there, it ends as fitted from there.
        let at = |local: &Local| {
            let [east, north] = local.to_local(60.0, 10.0);
            [east, north, 0.0]
        };
        let mut view = Rig::new();
        view.local = Local::new(0.0, 10.0);
        let widened = (view.local.meters() / Local::new(60.0, 10.0).meters()) as f32;
        let from = OrbitCamera::top([0.0; 3], 5_000_000.0);
        let to = OrbitCamera::fit(at(&view.local), 500.0 * widened);
        view.fly = Some(Fly {
            started: None,
            from,
            to,
            seconds: SHORTEST_FLY,
            zoom_only: false,
            arc: None,
        });
        view.camera = Some(to);
        view.recenter();
        let there = OrbitCamera::fit(at(&view.local), 500.0);
        let fly = view.fly.unwrap();
        assert!(
            (fly.to.distance / there.distance - 1.0).abs() < 1e-3,
            "{} for {}",
            fly.to.distance,
            there.distance
        );
    }

    /// A tilted camera 2 km from a target 100 m up, close up, and a zoom toward a point low on
    /// the view: where the place at `height` under the pointer is on the view after a step
    fn zoomed(
        land: impl Fn(f64, f64) -> Option<f32>,
        held: Option<Option<f32>>,
        height: f32,
    ) -> (Option<f32>, f32) {
        let local = Local::new(45.0, 6.0);
        let size = [1600.0, 1000.0];
        let pointer = [500.0, 800.0];
        let mut camera = OrbitCamera::top([0.0, 0.0, 100.0], 2000.0);
        camera.pitch = 0.6;
        // The place under the pointer at that height, before
        let eye = camera.eye();
        let way = camera.ray(pointer, size);
        let along = (f64::from(height) - eye[2]) / f64::from(way[2]);
        let place = [0, 1, 2].map(|k| (eye[k] + f64::from(way[k]) * along) as f32);
        let kept = zoom_view(
            &mut camera,
            0.8,
            (1.0, 1e7),
            Some(pointer),
            size,
            &local,
            Blend::of(Projection::Globe),
            &land,
            held,
        );
        let seen = camera.project(place, size).unwrap();
        (kept, (seen[0] - pointer[0]).hypot(seen[1] - pointer[1]))
    }

    #[test]
    fn zooming_out_from_eyes_that_looked_up_goes_up() {
        // A pilot's eyes 1.7 m over flat land, looking up at an aircraft 180 m away
        let local = Local::new(45.0, 6.0);
        let size = [1600.0, 1000.0];
        let eyes = OrbitCamera::looking_from([0.0, 0.0, 1.7], 0.3, -0.15, 180.0);
        let zoom_out = |mut camera: OrbitCamera| {
            for _ in 0..20 {
                zoom_view(
                    &mut camera,
                    1.25,
                    (NEAREST, 1e7),
                    Some([800.0, 400.0]),
                    size,
                    &local,
                    Blend::of(Projection::Globe),
                    &|_, _| Some(0.0),
                    None,
                );
            }
            camera.eye()[2]
        };
        // Kept as it is, the camera would go down under the land
        assert!(zoom_out(eyes) < 0.0);
        let camera = out_of_eyes(&eyes).unwrap();
        let (from, to) = (eyes.eye(), camera.eye());
        assert!((0..3).all(|k| (from[k] - to[k]).abs() < 1e-3), "{to:?}");
        assert_eq!((camera.yaw, camera.pitch), (eyes.yaw, LOWEST));
        assert!(zoom_out(camera) > 1.7);
        // One that looks down stays
        assert_eq!(out_of_eyes(&camera), None);
    }

    #[test]
    fn eyes_that_looked_up_are_left_for_a_camera_over_the_land() {
        let mut view = tilted();
        let eyes = OrbitCamera::looking_from([0.0, 0.0, 101.7], 0.3, -0.15, 180.0);
        view.set_camera(eyes);
        frame(&mut view, 0.0, EYES, Gestures::default());
        let from = view.camera.unwrap().eye();
        view.free(&level(100.0));
        let camera = view.camera.unwrap();
        assert_eq!(camera.pitch, LOWEST);
        // From the same place, the view eased down from where the eyes looked
        let to = camera.eye();
        assert!((0..3).all(|k| (from[k] - to[k]).abs() < 1e-3), "{to:?}");
        assert!(view.switch.is_some());
        // Its target on the land in the middle of the view
        assert!((camera.target[2] - 100.0).abs() < 1e-2, "{camera:?}");
    }

    #[test]
    fn a_zoom_keeps_the_height_of_the_land_it_started_toward() {
        // Its first step over land 300 m up: the place there stays under the pointer
        let (kept, off) = zoomed(|_, _| Some(300.0), None, 300.0);
        assert_eq!(kept, Some(300.0));
        assert!(off < 0.5, "{off} points off");
        // A later step, finer land come in at 120 m: still the place at 300 m
        let (kept, off) = zoomed(|_, _| Some(120.0), Some(kept), 300.0);
        assert_eq!(kept, Some(300.0));
        assert!(off < 0.5, "{off} points off");
    }

    #[test]
    fn a_zoom_over_land_not_there_yet_goes_toward_the_target_s_level() {
        let (kept, off) = zoomed(|_, _| None, None, 100.0);
        assert_eq!(kept, None);
        assert!(off < 0.5, "{off} points off");
        // Land nearly as high as the eye, 1229 m up: the target's level too
        let (_, off) = zoomed(|_, _| Some(1150.0), Some(Some(1150.0)), 100.0);
        assert!(off < 0.5, "{off} points off");
    }
}
