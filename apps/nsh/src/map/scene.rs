//! A flight on the map, frame by frame.

use std::sync::Arc;

use dronerefly_flight_map::{AircraftColors, Colors, Flown, Look};
use dronerefly_map::labels::Names;
use dronerefly_map::platform::Platform;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::{
    Drawn, Frame, Gestures, Light, LineLayer, LineShown, LineStyle, ModelLayer, ModelSize,
    PathPoint, Servers, Sky, Style, TileServer, View, Viewpoint, Viewport,
};
use dronerefly_map_text::{Face, Typeface};
use dronerefly_model::{Channel, Flight};

use crate::look::{self, bytes};

const INTER: &[u8] =
    include_bytes!("../../../../crates/dronerefly-flight-views/assets/fonts/Inter-Variable.ttf");
/// Points on the screen for a unit of the aircraft's model, which is about two wide
const MODEL_POINTS: f32 = 24.0;
const WHITE: [u8; 4] = [0xf4, 0xf5, 0xf7, 0xff];
/// The track never changes: one flight, in one color
const TRACK: u64 = 1;

pub struct Scene {
    view: View,
    /// None for a flight without a position
    flown: Option<Flown>,
    models: Look,
    path: Vec<PathPoint>,
    /// Whether the camera is to go back to the whole flight
    fit: bool,
    follow: bool,
}

impl Scene {
    pub fn new(flight: &Arc<Flight>, platform: Arc<dyn Platform>) -> Scene {
        let servers = Servers {
            elevation: Some(TileServer::mapterhorn()),
            imagery: Some(TileServer::esri_world_imagery()),
            vector: Some(TileServer::open_free_map()),
            trees: None,
        };
        let lettering = Typeface::new(vec![Face::new(INTER).axis(*b"wght", 400.0)]);
        Scene {
            view: View::new(platform, lettering, servers),
            flown: Flown::of(flight),
            models: Look::new(colors(), flight.airframe()),
            path: path(flight),
            fit: false,
            follow: false,
        }
    }

    /// The land as a map, or else the imagery
    pub fn show_map(&mut self, map: bool) {
        self.view.paint(map.then_some(Palette::Dark));
    }

    pub fn toggle_flat(&mut self) {
        let flat = !self.view.is_flat();
        self.view.glide_flat(flat);
    }

    pub fn follow(&mut self, follow: bool) {
        self.follow = follow;
    }

    pub fn fit(&mut self) {
        self.fit = true;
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
        let Scene { view, flown, .. } = self;
        let (flown, path) = (flown.as_mut()?, &self.path);
        let path = || path.clone();
        let local = view.begin(gestures, viewport, || flown.local());
        let (store, elevation) = view.land();
        let placed = flown.keep_land(store, elevation, TRACK, &path);
        let track = flown.track(view.store(), TRACK, &path);
        view.start(|store| flown.fit(store, &local, &track));
        if placed || self.fit || gestures.double_click {
            self.fit = false;
            let whole = flown.fit(view.store(), &local, &track);
            match placed {
                true => view.jump_to(whole),
                false => view.fly_to(whole),
            }
        }
        let pose = flown
            .pose(view.store(), &track, t)
            .or_else(|| flown.waiting(view.store(), &track, t));
        let viewpoint = match self.follow {
            true => Viewpoint::Follow {
                id: 0,
                at: flown.carrier(view.store(), &track, t).map(|mut pose| {
                    pose.position = local.place(&track.origin).apply(pose.position);
                    pose.followed()
                }),
            },
            false => Viewpoint::Free,
        };
        view.advance(&viewpoint);
        let scale = viewport.scale;
        let Drawn {
            mut frame, names, ..
        } = view.frame(Style {
            background: bytes(look::BACKGROUND),
            // Over the imagery only: a map has no sky
            sky: view.painted().is_none().then_some(Sky { stars: scale }),
            ground: bytes(look::PANEL),
            light: Light::default(),
            windows: true,
            shadows: true,
            trees: false,
        })?;
        frame.lines = vec![LineLayer {
            line: track.clone(),
            shown: LineShown::All,
            style: LineStyle {
                width: 3.5 * scale,
                casing: Some(bytes(look::SUNKEN)),
                hidden: 0.35,
                curtain: 0.32,
                curtain_shown: 1.0,
                shown: 1.0,
                risen: 1.0,
            },
        }];
        let pixels = MODEL_POINTS * scale;
        let home = flown.home(view.store(), &track, t);
        let home = home.map(|at| self.models.home(at, pixels));
        let aircraft = pose.map(|pose| self.models.aircraft(&pose, ModelSize::Pixels(pixels)));
        frame.models = vec![ModelLayer {
            origin: track.origin,
            models: home.into_iter().chain(aircraft).collect(),
        }];
        Some((frame, names, view.is_moving()))
    }
}

fn path(flight: &Flight) -> Vec<PathPoint> {
    let height = |t| flight.value_at(Channel::HeightAboveTakeoff, t);
    let track = flight.track();
    let points = track.iter().map(|point| PathPoint {
        t: point.t,
        lat: point.latitude,
        lon: point.longitude,
        height: height(point.t).map_or(f32::NAN, |height| height as f32),
        color: bytes(look::ACCENT),
        breaks: false,
    });
    points.collect()
}

fn colors() -> Colors {
    Colors {
        aircraft: AircraftColors {
            front: bytes(look::ERROR),
            rear: [0xe6, 0xe8, 0xec, 0xff],
            body: [0xff; 4],
            edge: [0xc2, 0xc6, 0xcc, 0xff],
        },
        camera: WHITE,
        recording: bytes(look::ERROR),
        photo: bytes(look::ACCENT),
        snapshot: [0xf0, 0x5a, 0xd2, 0xff],
        home: bytes(look::WARNING),
        stem: [0xf4, 0xf5, 0xf7, 0xb0],
    }
}
