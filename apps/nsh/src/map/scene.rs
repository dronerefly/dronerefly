//! A flight on the map, frame by frame.

use std::sync::Arc;

use dronerefly_flight_display::track::{ColorBy, Track, ramp};
use dronerefly_flight_map::{
    AircraftColors, Colors, Flown, Look, Pose, flatness, obstacles_at, sink,
};
use dronerefly_map::geo::Local;
use dronerefly_map::labels::Names;
use dronerefly_map::platform::Platform;
use dronerefly_map::store::Store;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::view::{NEAREST, SWITCH, ease_in_out};
use dronerefly_map::{
    Drawn, Frame, Gestures, Light, Line, LineLayer, LineShown, LineStyle, ModelLayer, ModelLook,
    ModelSize, PathPoint, Projection, Servers, Sky, Style, TileServer, View, Viewpoint, Viewport,
};
use dronerefly_map_text::{Face, Typeface};
use dronerefly_model::Flight;

use super::INTER;
use crate::look::bytes;
use crate::settings::MapLook;

/// Points on the screen for a unit of the aircraft's model, which is about two wide
const MODEL_POINTS: f32 = 24.0;
/// The aircraft's width from the pilot's eyes, in meters
const AIRCRAFT_WIDTH: f32 = 0.45;
/// Seconds of the track the trail keeps
const TRAIL: f64 = 60.0;
/// What lies over a map tall enough for it, in points from its top and from its bottom
const COVERED: [f32; 2] = [34.0, 84.0];
const TALL: f32 = 360.0;
const WHITE: [u8; 4] = [0xf4, 0xf5, 0xf7, 0xff];
// Over the imagery, dark in both themes, the colors of the dark one
const BEHIND: u32 = 0x131417;
const GROUND: u32 = 0x18191d;
const EDGE: u32 = 0x08090b;
const RED: u32 = 0xf25f5c;
const AMBER: u32 = 0xf0b43c;
const BLUE: u32 = 0x2f8cff;
const GRAY: [u8; 4] = [0x9a, 0x9d, 0xa3, 0xff];

/// Whose eyes the map is seen from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera {
    Free,
    Follow,
    /// The aircraft's own camera
    Fpv,
    /// The pilot's, on the ground by the takeoff
    Pilot,
}

impl Camera {
    pub const ALL: [Camera; 4] = [Camera::Free, Camera::Follow, Camera::Fpv, Camera::Pilot];

    pub fn name(self) -> &'static str {
        match self {
            Camera::Free => "Free",
            Camera::Follow => "Follow",
            Camera::Fpv => "FPV",
            Camera::Pilot => "Pilot",
        }
    }
}

/// How much of the track is drawn
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathShown {
    Whole,
    Flown,
    Trail,
    None,
}

impl PathShown {
    pub const ALL: [PathShown; 4] = [
        PathShown::Whole,
        PathShown::Flown,
        PathShown::Trail,
        PathShown::None,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PathShown::Whole => "Whole",
            PathShown::Flown => "Flown",
            PathShown::Trail => "Trail",
            PathShown::None => "None",
        }
    }
}

/// What the user chose of the map
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choices {
    pub camera: Camera,
    pub path: PathShown,
    pub color_by: ColorBy,
    /// A drawn map in place of the imagery, in one of its two palettes
    pub map: Option<Palette>,
    pub obstacles: bool,
    /// The same for every flight
    pub look: MapLook,
}

fn projection(look: MapLook) -> Projection {
    match look.globe {
        true => Projection::Globe,
        false => Projection::Mercator,
    }
}

pub struct Scene {
    view: View,
    flight: Arc<Flight>,
    /// The channels of the ground under it, once they came
    ground: Option<Arc<Flight>>,
    /// None for a flight without a position
    flown: Option<Flown>,
    models: Look,
    pub track: Track,
    choices: Choices,
    /// Whether the camera is to go back to the whole flight
    fit: bool,
    /// How far the view is out of the aircraft's place, from 0 in it to 1, and out of the
    /// pilot's
    outside: f32,
    curtained: f32,
}

impl Scene {
    pub fn new(flight: &Arc<Flight>, platform: Arc<dyn Platform>, choices: Choices) -> Scene {
        let servers = Servers {
            elevation: Some(TileServer::mapterhorn()),
            imagery: Some(TileServer::esri_world_imagery()),
            vector: Some(TileServer::open_free_map()),
            trees: None,
        };
        let lettering = Typeface::new(vec![Face::new(INTER).axis(*b"wght", 400.0)]);
        let mut view = View::new(platform, lettering, servers);
        view.set_flat(true);
        view.set_projection(projection(choices.look));
        Scene {
            view,
            flight: flight.clone(),
            ground: None,
            flown: Flown::of(flight),
            models: Look::new(colors(), flight.airframe()),
            track: Track::new(flight, None, choices.color_by),
            choices,
            fit: false,
            outside: 1.0,
            curtained: 1.0,
        }
    }

    pub fn choose(&mut self, choices: Choices) {
        if choices.color_by != self.choices.color_by {
            self.track = Track::new(&self.flight, self.ground.as_deref(), choices.color_by);
        }
        if choices.map != self.choices.map {
            self.view.paint(choices.map);
        }
        if choices.look.globe != self.choices.look.globe {
            self.view.set_projection(projection(choices.look));
        }
        self.choices = choices;
    }

    /// Takes the channels of the ground: more to color the track by
    pub fn set_ground(&mut self, ground: &Arc<Flight>) {
        self.track = Track::new(&self.flight, Some(ground), self.choices.color_by);
        self.ground = Some(ground.clone());
    }

    pub fn is_flat(&self) -> bool {
        self.view.is_flat()
    }

    pub fn toggle_flat(&mut self) {
        let flat = !self.view.is_flat();
        self.view.glide_flat(flat);
    }

    pub fn fit(&mut self) {
        self.fit = true;
    }

    pub fn zoom(&mut self, factor: f32) {
        self.view.zoom_by(factor);
    }

    pub fn face_north(&mut self) {
        self.view.face_north();
    }

    /// Where the camera looks, in radians clockwise from the north
    pub fn heading(&self) -> f32 {
        self.view.heading().unwrap_or(0.0)
    }

    /// Whom the tiles shown are owed to
    pub fn credits(&self) -> String {
        let servers = self.view.servers();
        let credits: Vec<&str> = servers.iter().map(|server| &*server.credit).collect();
        credits.join(", ")
    }

    /// The frame at `t` seconds, and whether another is to follow by itself; none without a
    /// position to show
    pub fn frame(
        &mut self,
        gestures: &Gestures,
        viewport: &Viewport,
        t: f64,
    ) -> Option<(Frame, Option<Names>, bool)> {
        let Choices {
            camera, path, look, ..
        } = self.choices;
        let Scene {
            view, flown, track, ..
        } = self;
        let flown = flown.as_mut()?;
        let key = track.key();
        let points = || points(track);
        let height = viewport.size[1];
        let [top, bottom] = if height < TALL { [0.0; 2] } else { COVERED };
        view.set_padding([top, 0.0, bottom, 0.0]);
        let reach = (NEAREST, view.farthest());
        let whole = |flown: &Flown, store: &Store, local: &Local, line: &Line| {
            let mut whole = flown.fit(store, local, line);
            whole.zoom(height / (height - top - bottom), reach);
            whole
        };
        let local = view.begin(gestures, viewport, || flown.local());
        let (store, elevation) = view.land();
        let placed = flown.keep_land(store, elevation, key, &points);
        let line = flown.track(view.store(), key, &points);
        view.start(|store| whole(flown, store, &local, &line));
        if placed || self.fit || gestures.double_click {
            self.fit = false;
            let whole = whole(flown, view.store(), &local, &line);
            match placed {
                true => view.jump_to(whole),
                false => view.fly_to(whole),
            }
        }
        let pose = flown
            .pose(view.store(), &line, t)
            .or_else(|| flown.waiting(view.store(), &line, t));
        let carrier = flown.carrier(view.store(), &line, t).map(|mut pose| {
            pose.position = local.place(&line.origin).apply(pose.position);
            pose
        });
        let viewpoint = match camera {
            Camera::Free => Viewpoint::Free,
            Camera::Follow => Viewpoint::Follow {
                id: 0,
                at: carrier.map(|pose| pose.followed()),
            },
            Camera::Fpv => Viewpoint::Eyes {
                id: 0,
                at: carrier.map(|pose| {
                    let [east, north, _] = pose.position;
                    let under = local.to_world(f64::from(east), f64::from(north));
                    pose.camera(view.store().land_at(under))
                }),
            },
            Camera::Pilot => Viewpoint::Eyes {
                id: 1,
                at: carrier.and_then(|pose| {
                    let eye = flown.pilot(view.store(), &line)?;
                    Some(pose.seen_from(local.place(&line.origin).apply(eye)))
                }),
            },
        };
        view.advance(&viewpoint);
        // The track and the aircraft fade out on the way into the aircraft's place, the curtain
        // on the way into the pilot's
        let mut again = false;
        let mut ease = |value: &mut f32, out: bool| {
            let goal = if out { 1.0 } else { 0.0 };
            let step = gestures.dt / SWITCH as f32;
            *value += (goal - *value).clamp(-step, step);
            again |= *value != goal;
            ease_in_out(f64::from(*value)) as f32
        };
        let outside = ease(&mut self.outside, camera != Camera::Fpv);
        let curtained = ease(&mut self.curtained, camera != Camera::Pilot);
        let inside = camera == Camera::Fpv && self.outside <= 0.0;

        let scale = viewport.scale;
        let Drawn {
            mut frame, names, ..
        } = view.frame(Style {
            background: bytes(BEHIND),
            // Over the imagery only: a map has no sky
            sky: view.painted().is_none().then_some(Sky { stars: scale }),
            ground: bytes(GROUND),
            light: Light::default(),
            windows: look.windows,
            shadows: look.shadows,
            trees: false,
        })?;
        // From the top the flight lies on its land, where a map in 2D has it
        let stands = match inside {
            true => 1.0,
            false => 1.0 - flatness(frame.camera.pitch),
        };
        frame.lines = vec![LineLayer {
            line: line.clone(),
            shown: match path {
                _ if inside => LineShown::Hidden,
                PathShown::Whole => LineShown::All,
                PathShown::Flown => LineShown::Until(t),
                PathShown::Trail => LineShown::Trail {
                    until: t,
                    span: TRAIL,
                },
                PathShown::None => LineShown::Hidden,
            },
            style: LineStyle {
                width: 3.5 * scale,
                casing: Some(bytes(EDGE)),
                hidden: 0.35,
                curtain: 0.32,
                curtain_shown: match inside {
                    true => 0.0,
                    false => stands * outside * curtained,
                },
                shown: outside,
                risen: stands,
            },
        }];
        let pixels = MODEL_POINTS * scale;
        let size = match camera {
            Camera::Pilot => ModelSize::Meters {
                unit: AIRCRAFT_WIDTH / 2.0,
                least: pixels / 6.0,
            },
            _ => ModelSize::Pixels(pixels),
        };
        let home = flown.home(view.store(), &line, t);
        let home = home.map(|at| self.models.home(at, pixels));
        let aircraft = pose.filter(|_| !inside).map(|pose| {
            let pose = self.around(pose, stands, t);
            let mut model = self.models.aircraft(&pose, size);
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
        frame.models = vec![ModelLayer {
            origin: line.origin,
            models: home.into_iter().chain(aircraft).collect(),
        }];
        Some((frame, names, again || self.view.is_moving()))
    }

    /// The aircraft as it stands, with the obstacles around it and its camera
    fn around(&self, mut pose: Pose, stands: f32, t: f64) -> Pose {
        pose.position[2] = sink(pose.position[2], pose.floor, stands);
        pose.recording = self.flight.recording_at(t).is_some();
        if self.choices.obstacles && self.choices.camera != Camera::Fpv {
            pose.obstacles = obstacles_at(&self.flight, t)
                .map(|side| Some(bytes(if side?.close { RED } else { AMBER })));
        }
        pose
    }
}

fn points(track: &Track) -> Vec<PathPoint> {
    let points = track.points.iter().map(|point| PathPoint {
        t: point.t,
        lat: point.lat,
        lon: point.lon,
        height: point.height,
        color: track.level(point.value).map_or(GRAY, |level| {
            let [r, g, b] = ramp(level);
            [r, g, b, 0xff]
        }),
        breaks: point.breaks,
    });
    points.collect()
}

fn colors() -> Colors {
    Colors {
        aircraft: AircraftColors {
            front: bytes(RED),
            rear: [0xe6, 0xe8, 0xec, 0xff],
            body: [0xff; 4],
            edge: [0xc2, 0xc6, 0xcc, 0xff],
        },
        camera: WHITE,
        recording: bytes(RED),
        photo: bytes(BLUE),
        snapshot: [0xf0, 0x5a, 0xd2, 0xff],
        home: bytes(AMBER),
        stem: [0xf4, 0xf5, 0xf7, 0xb0],
    }
}
