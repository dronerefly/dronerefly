//! The view of the map: its camera, and what moves it. The user pans with a drag, the pan going
//! on by itself once let go, zooms with the wheel or a pinch toward the pointer, and turns and
//! tilts with another drag, up to the top where the map is in 2D, never under the land. The
//! view tilts to 2D and back, turns north up, and flies to another camera by itself.
//!
//! Its host reads its own input into [`Gestures`] and puts a frame together in steps, each
//! of them the view's: [`View::begin`], [`View::start`], [`View::handle`], [`View::animate`],
//! [`View::settle`] and [`View::end`], which gives the camera the frame is drawn from. Between
//! them the host sets what it wants of the camera.
//!
//! The view is measured in a frame of its own, set again each frame where its camera looks: the
//! map is at the scale of where the view is, and in full precision near it.

mod coast;
mod gestures;

pub use gestures::{Drag, Gestures};

use crate::camera::{turn_toward, FlightArc, OrbitCamera, FOV_Y, LOWEST, TOP};
use crate::geo::Local;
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
/// Seconds the camera takes to fly to another, at the least
const FLY: f64 = 1.2;
/// The pace of a flight along an arc, in its lengths a second, as web maps fly; and the longest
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

/// From 0 to 1, slowly at both ends
pub fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// How the user's moves take the camera
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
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
    /// A flight to a camera far or near: along an arc where it goes across the land, as long
    /// as the arc is
    fn to(from: OrbitCamera, to: OrbitCamera, farthest: f32) -> Fly {
        let arc = FlightArc::new(&from, &to, farthest);
        let seconds = arc.map_or(FLY, |arc| (arc.length() / ARC_PACE).clamp(FLY, LONGEST_FLY));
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

/// The view's state between frames
#[derive(Debug)]
pub struct View {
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
    size: [f32; 2],
    again: bool,
    /// Whether the camera was tilting to 2D or to 3D, or turning north up, when the frame
    /// started: the user doesn't move it in that frame, the last of it included
    still: bool,
    /// The farthest the camera goes from its target on the view as last drawn
    farthest: f32,
    /// While the camera tilts to 2D or to 3D, or turns north up
    glide: Option<Glide>,
    /// While the camera flies to another
    fly: Option<Fly>,
    /// Whether a new camera looks straight down, as a 2D map, or is tilted
    flat: bool,
    /// The tilt shown in the last frame: the camera's, or more where the land would have it
    /// under it. The camera keeps the user's, so that it comes back once away from the land.
    shown_pitch: Option<f32>,
    /// The camera shown in the last frame, and while the view eases to another camera, the one
    /// shown when it changed and when the change started
    shown: Option<OrbitCamera>,
    switch: Option<(OrbitCamera, Option<f64>)>,
    /// While the wheel or a pinch zooms: the height of the land it zooms toward
    zooming: Option<Zooming>,
    /// The last moves of a pan, and once let go, the pan going on by itself
    pans: coast::Moves,
    coast: Option<coast::Coast>,
}

impl Default for View {
    fn default() -> Self {
        Self::new()
    }
}

impl View {
    /// A view with no camera yet: it takes the one it is started with at its first frame
    pub fn new() -> Self {
        let size = [1600.0, 1000.0];
        View {
            camera: None,
            local: Local::default(),
            input: Gestures::default(),
            grip: Grip::default(),
            size,
            again: false,
            still: false,
            farthest: globe::farthest(size),
            glide: None,
            fly: None,
            flat: false,
            shown_pitch: None,
            shown: None,
            switch: None,
            zooming: None,
            pans: coast::Moves::default(),
            coast: None,
        }
    }

    /// The frame the view is measured in
    pub fn local(&self) -> Local {
        self.local
    }

    /// The camera the user moves, in the view's frame: none before the first frame
    pub fn camera(&self) -> Option<OrbitCamera> {
        self.camera
    }

    /// Puts the camera where its host wants it, as it is
    pub fn set_camera(&mut self, camera: OrbitCamera) {
        self.camera = Some(camera);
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
                camera.pitch = TILT;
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
            pitch: (camera.pitch, if flat { TOP } else { TILT }),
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

    /// A camera in the dimension the view is in: straight down in 2D
    fn dressed(&self, mut camera: OrbitCamera) -> OrbitCamera {
        if self.flat {
            camera.pitch = TOP;
        }
        camera
    }

    /// Shows another camera at once, straight down where the view is in 2D
    pub fn show(&mut self, camera: OrbitCamera) {
        self.coast = None;
        self.camera = Some(self.dressed(camera));
    }

    /// Flies to another camera from where it is, straight down where the view is in 2D
    pub fn fly_to(&mut self, camera: OrbitCamera) {
        let Some(from) = self.camera else {
            return self.show(camera);
        };
        self.coast = None;
        self.fly = Some(Fly::to(from, self.dressed(camera), self.farthest));
    }

    /// Leaves a flight of the camera where it is
    pub fn stop_flight(&mut self) {
        self.fly = None;
    }

    /// The view eased from the camera it shows to the one it is given next, rather than cut
    /// to it
    pub fn ease(&mut self) {
        self.switch = self.shown.map(|shown| (shown, None));
    }

    /// The camera the user's again, from one that was held or someone's eyes, the view where
    /// it is. Eyes that looked up, as a pilot's at an aircraft, ease down to the camera that
    /// looks from there. Its target goes from what it was held on, or ahead of the eyes, to the
    /// land in the middle of the view, the eye where it is: the view doesn't move, and the
    /// first pan, which keeps the target on the land, doesn't drop it there. `land` gives the
    /// height of the land at a place of the world, where it is there.
    pub fn free(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) {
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

    /// Starts a frame on a view `size` points wide and high, with the user's moves on it and
    /// how they take the camera. The view's frame is set again where the camera looks, or
    /// before its first camera where `home` says; it is given back.
    pub fn begin(
        &mut self,
        gestures: &Gestures,
        grip: Grip,
        size: [f32; 2],
        home: impl FnOnce() -> Local,
    ) -> Local {
        self.input = *gestures;
        self.grip = grip;
        self.size = size;
        self.again = false;
        self.still = self.glide.is_some();
        if self.camera.is_none() {
            self.local = home();
        }
        self.recenter();
        self.farthest = globe::farthest(size);
        self.local
    }

    /// The first camera, from `whole`, straight down where the view is in 2D; and the camera
    /// never farther than the whole globe, the view grown smaller or not
    pub fn start(&mut self, whole: impl FnOnce() -> OrbitCamera) {
        let flat = self.flat;
        let camera = self.camera.get_or_insert_with(|| {
            let mut camera = whole();
            if flat {
                camera.pitch = TOP;
            }
            camera
        });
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
        let fly = self.fly.as_mut().map(|fly| [&mut fly.from, &mut fly.to]);
        for camera in [self.camera.as_mut(), self.shown.as_mut()]
            .into_iter()
            .chain([self.switch.as_mut().map(|(from, _)| from)])
            .flatten()
            .chain(fly.into_iter().flatten())
        {
            moved(camera);
        }
        self.local = to;
    }

    /// Takes the user's moves of the frame: a drag pans, and turns and tilts with a modifier or
    /// another button, up to the top where the map is in 2D; held on its target, the camera
    /// doesn't pan: every drag turns it around it. A pan let go goes on by itself, and a zoom
    /// goes toward the land under the pointer. `land` gives the height of the land at a place of
    /// the world, where it is there. True where the user moved the view: a flight of the
    /// camera stops where it is.
    pub fn handle(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) -> bool {
        let Some(mut camera) = self.camera else {
            return false;
        };
        let gestures = self.input;
        let now = gestures.now;
        let local = self.local;
        let land_under = |east: f64, north: f64| land(local.to_world(east, north));
        let (free, eyes) = (self.grip == Grip::Free, self.grip == Grip::Eyes);
        let still = self.still;
        let height = self.size[1];
        let touched = (gestures.drag.is_some() || gestures.zoom.is_some()) && !still;
        if touched {
            self.fly = None;
            self.coast = None;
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
                // At the height it had when the drag started, so that the view doesn't bob over
                // the relief: on the land there once let go
                camera.pan(delta[0], delta[1], height);
                self.pans.record(now, delta);
            }
        } else if gestures.released {
            // A pan goes on by itself, as fast as it went at the end, slowing down to a stop;
            // the target on the land once it is over. Never as far as the horizon up the view,
            // as tilted as it is shown.
            let shown = self
                .shown
                .map_or(camera.pitch, |shown| shown.pitch)
                .min(TOP);
            let horizon = shown.tan() / (FOV_Y / 2.0).tan() * height / 2.0;
            self.coast = self.pans.release(now, horizon);
            if self.coast.is_none() {
                target_on_land(&mut camera, &land_under);
            }
            // Let go near the top: the top, a 2D map
            if camera.pitch > TOP - SNAP {
                camera.pitch = TOP;
            }
        }
        if let (Some(coast), false) = (&mut self.coast, still || eyes) {
            let (step, over) = coast.step(now);
            camera.pan(step[0], step[1], height);
            if over {
                self.coast = None;
                target_on_land(&mut camera, &land_under);
            } else {
                self.again = true;
            }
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
                &land_under,
                zooming.map(|zooming| zooming.height),
            );
            self.zooming = Some(Zooming { last: now, height });
        }
        self.camera = Some(camera);
        touched
    }

    /// The camera a step further on its flight to another, and to 2D or to 3D
    pub fn animate(&mut self) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let now = self.input.now;
        if let Some(fly) = &mut self.fly {
            let started = *fly.started.get_or_insert(now);
            let progress = ((now - started) / fly.seconds).clamp(0.0, 1.0);
            let share = ease_in_out(progress) as f32;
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
    /// looks at would be off the middle of it. `land` as for [`View::handle`].
    pub fn settle(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) {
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
    /// `land` as for [`View::handle`].
    pub fn end(&mut self, land: &impl Fn([f64; 2]) -> Option<f32>) -> Option<OrbitCamera> {
        let mut shown = self.camera?;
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
            let kept = globe::tilt_shown(&local, shown.distance, self.size);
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
    land_under: &impl Fn(f64, f64) -> Option<f32>,
    held: Option<Option<f32>>,
) -> Option<f32> {
    // Where the land isn't there yet, nothing stands in the way
    let land_at = |point: [f32; 3]| {
        land_under(f64::from(point[0]), f64::from(point[1])).unwrap_or(f32::NEG_INFINITY)
    };
    let flat = globe::transition(local, camera.meters_per_point(view_size[1])) <= 0.0;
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

    /// Flat land at a height everywhere
    fn level(height: f32) -> impl Fn([f64; 2]) -> Option<f32> {
        move |_| Some(height)
    }

    /// A view 1600 by 1000 points at 45° north, its camera tilted, 2 km from a target on land
    /// 100 m up
    fn tilted() -> View {
        let mut view = View::new();
        view.local = Local::new(45.0, 6.0);
        let mut camera = OrbitCamera::top([0.0, 0.0, 100.0], 2000.0);
        camera.pitch = 0.6;
        view.camera = Some(camera);
        view
    }

    /// A frame of the view at `now` with the user's `moves`, over flat land 100 m up: whether
    /// they moved it, and the camera shown
    fn frame(view: &mut View, now: f64, grip: Grip, moves: Gestures) -> (bool, OrbitCamera) {
        let land = level(100.0);
        let gestures = Gestures {
            now,
            dt: 1.0 / 60.0,
            ..moves
        };
        view.begin(&gestures, grip, [1600.0, 1000.0], Local::default);
        view.start(|| OrbitCamera::top([0.0, 0.0, 100.0], 1000.0));
        let touched = view.handle(&land);
        view.animate();
        view.settle(&land);
        (touched, view.end(&land).unwrap())
    }

    fn drag(drag: Drag, delta: [f32; 2]) -> Gestures {
        Gestures {
            drag: Some((drag, delta)),
            ..Gestures::default()
        }
    }

    /// Where a place of the view's frame is in the world
    fn world(view: &View, camera: &OrbitCamera) -> [f64; 2] {
        view.local.to_world(camera.target[0], camera.target[1])
    }

    #[test]
    fn the_first_camera_is_the_one_the_view_is_started_with_in_its_dimension() {
        let mut view = View::new();
        let (touched, camera) = frame(&mut view, 0.0, Grip::Free, Gestures::default());
        assert!(!touched && !view.is_moving());
        assert_eq!(camera.distance, 1000.0);
        // In 2D before its first frame: straight down, whatever it is started with
        let mut view = View::new();
        view.set_flat(true);
        view.begin(
            &Gestures::default(),
            Grip::Free,
            [1600.0, 1000.0],
            Local::default,
        );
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
        let (touched, _) = frame(&mut view, 0.0, Grip::Free, drag(Drag::Pan, [50.0, 0.0]));
        let after = view.camera.unwrap();
        assert!(touched);
        // The land follows the pointer to the right: the camera looks further west
        assert!(world(&view, &after)[0] < at[0]);
        assert_eq!((after.yaw, after.pitch), (before.yaw, before.pitch));
        // With a modifier or another button, it turns around its target
        let mut view = tilted();
        frame(&mut view, 0.0, Grip::Free, drag(Drag::Turn, [50.0, 0.0]));
        let after = view.camera.unwrap();
        assert_ne!(after.yaw, before.yaw);
        assert_eq!(world(&view, &after), at);
        // Held on its target, every drag turns it
        let mut view = tilted();
        frame(&mut view, 0.0, Grip::Held, drag(Drag::Pan, [50.0, 0.0]));
        let after = view.camera.unwrap();
        assert_ne!(after.yaw, before.yaw);
        assert_eq!(world(&view, &after), at);
        // Someone's eyes stay where they are
        let mut view = tilted();
        let (touched, shown) = frame(&mut view, 0.0, Grip::Eyes, drag(Drag::Pan, [50.0, 0.0]));
        assert!(touched);
        assert_eq!(view.camera.unwrap(), before);
        assert_eq!(shown, before);
    }

    #[test]
    fn a_pan_let_go_goes_on_by_itself_to_a_stop() {
        let mut view = tilted();
        let mut now = 0.0;
        for _ in 0..20 {
            now += 1.0 / 60.0;
            frame(&mut view, now, Grip::Free, drag(Drag::Pan, [10.0, 0.0]));
        }
        let let_go = world(&view, &view.camera.unwrap());
        let released = Gestures {
            released: true,
            ..Gestures::default()
        };
        frame(&mut view, now, Grip::Free, released);
        assert!(view.coast.is_some() && view.is_moving());
        for _ in 0..60 {
            now += 1.0 / 60.0;
            frame(&mut view, now, Grip::Free, Gestures::default());
        }
        // Further the same way, then still
        assert!(view.coast.is_none() && !view.is_moving());
        let stopped = world(&view, &view.camera.unwrap());
        assert!(stopped[0] < let_go[0], "{stopped:?} {let_go:?}");
        // A move of the user's stops it at once
        let mut view = tilted();
        for k in 1..=20 {
            let now = f64::from(k) / 60.0;
            frame(&mut view, now, Grip::Free, drag(Drag::Pan, [10.0, 0.0]));
        }
        frame(&mut view, 20.0 / 60.0, Grip::Free, released);
        frame(
            &mut view,
            21.0 / 60.0,
            Grip::Free,
            drag(Drag::Turn, [1.0, 0.0]),
        );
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
        frame(&mut view, 0.0, Grip::Free, released);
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
        let (touched, _) = frame(&mut view, 0.0, Grip::Free, zoom);
        let after = view.camera.unwrap();
        assert!(touched);
        assert!(after.eye()[2] < before.eye()[2]);
        assert_ne!(world(&view, &after), world(&tilted(), &before));
        // Held: nearer its target, which stays
        let mut view = tilted();
        frame(&mut view, 0.0, Grip::Held, zoom);
        let after = view.camera.unwrap();
        assert!((after.distance - before.distance * 0.8).abs() < 1e-2);
        assert_eq!(world(&view, &after), world(&tilted(), &before));
    }

    #[test]
    fn the_camera_flies_to_another_until_the_user_moves_it() {
        let mut view = tilted();
        let to = OrbitCamera::fit([300.0, 200.0, 100.0], 150.0);
        view.fly_to(to);
        assert!(view.is_flying());
        let (_, start) = frame(&mut view, 0.0, Grip::Free, Gestures::default());
        assert!(view.is_moving());
        let (_, half) = frame(&mut view, FLY / 2.0, Grip::Free, Gestures::default());
        assert!(half.distance < start.distance && half.distance > to.distance);
        frame(&mut view, FLY, Grip::Free, Gestures::default());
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
        frame(&mut view, 0.0, Grip::Free, Gestures::default());
        frame(&mut view, 0.3, Grip::Free, drag(Drag::Pan, [1.0, 0.0]));
        assert!(!view.is_flying());
        // In 2D, straight down
        let mut view = tilted();
        view.set_flat(true);
        view.fly_to(to);
        assert_eq!(view.fly.unwrap().to.pitch, TOP);
        view.show(to);
        assert_eq!(view.camera.unwrap().pitch, TOP);
    }

    #[test]
    fn the_tilt_of_the_camera_tells_2d_from_3d() {
        let mut view = View::new();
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
        let (touched, _) = frame(&mut view, 0.0, Grip::Free, drag(Drag::Pan, [50.0, 0.0]));
        assert!(!touched);
        frame(&mut view, GLIDE, Grip::Free, Gestures::default());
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
    fn the_compass_turns_the_map_north_up_as_tilted_as_it_is() {
        let mut view = View::new();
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
        let (_, shown) = frame(&mut view, 0.0, Grip::Free, Gestures::default());
        assert!(shown.eye()[2] >= 100.0 + f64::from(CLEARANCE) - 1e-3);
        // The camera keeps the user's tilt, to come back to away from the land
        assert_eq!(view.camera.unwrap().pitch, LOWEST);
    }

    #[test]
    fn a_target_under_the_land_comes_up_onto_it_at_rest() {
        let mut view = tilted();
        view.camera.as_mut().unwrap().target[2] = 0.0;
        let mut now = 0.0;
        frame(&mut view, now, Grip::Free, Gestures::default());
        let first = view.camera.unwrap().target[2];
        assert!(first > 0.0 && first < 100.0 && view.is_moving());
        for _ in 0..200 {
            now += 1.0 / 60.0;
            frame(&mut view, now, Grip::Free, Gestures::default());
        }
        assert!((view.camera.unwrap().target[2] - 100.0).abs() < 1e-6);
        assert!(!view.is_moving());
    }

    #[test]
    fn the_view_eases_from_the_camera_it_showed_to_another() {
        let mut view = tilted();
        let (_, from) = frame(&mut view, 0.0, Grip::Free, Gestures::default());
        view.ease();
        let mut to = from;
        to.yaw = 1.0;
        view.set_camera(to);
        let (_, first) = frame(&mut view, 1.0, Grip::Held, Gestures::default());
        assert!((first.yaw - from.yaw).abs() < 1e-6 && view.is_moving());
        let (_, half) = frame(
            &mut view,
            1.0 + SWITCH / 2.0,
            Grip::Held,
            Gestures::default(),
        );
        assert!(half.yaw > 0.3 && half.yaw < 0.7, "{}", half.yaw);
        let (_, there) = frame(&mut view, 1.1 + SWITCH, Grip::Held, Gestures::default());
        assert!((there.yaw - 1.0).abs() < 1e-5, "{}", there.yaw);
        assert!(!view.is_moving());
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
        let mut view = View::new();
        view.local = Local::new(0.0, 10.0);
        let widened = (view.local.meters() / Local::new(60.0, 10.0).meters()) as f32;
        let from = OrbitCamera::top([0.0; 3], 5_000_000.0);
        let to = OrbitCamera::fit(at(&view.local), 500.0 * widened);
        view.fly = Some(Fly {
            started: None,
            from,
            to,
            seconds: FLY,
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
        frame(&mut view, 0.0, Grip::Eyes, Gestures::default());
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
