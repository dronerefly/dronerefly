//! A flight on the map, frame by frame.

use std::sync::Arc;

use dronerefly_flight_display::track::{ramp, Track};
use dronerefly_flight_map::{
    captures, flatness, obstacles_at, sink, sun, traffic as around, AircraftColors, Colors, Flown,
    Look, Photos, Pose, Standing, Taken,
};
use dronerefly_map::geo::Local;
use dronerefly_map::globe;
use dronerefly_map::labels::{Lettering, Names};
use dronerefly_map::platform::Platform;
use dronerefly_map::store::Store;
use dronerefly_map::vector::style::Palette;
use dronerefly_map::view::{ease_in_out, NEAREST, SWITCH};
use dronerefly_map::{
    Drawn, Frame, Gestures, Light, Line, LineLayer, LineShown, LineStyle, ModelLayer, ModelLook,
    ModelSize, OrbitCamera, PathPoint, Projection, Sky, Style, TimeOfDay, View, Viewpoint,
    Viewport,
};
use dronerefly_model::Flight;

use super::choices::{Camera, Choices, Layer, Lighting, MapLook, PathShown};
use super::traffic::{spot, Spotted};
use crate::paint::palette;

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
pub const BEHIND: u32 = palette::CONTENT[1];
pub const GROUND: u32 = 0x262b35;
const EDGE: u32 = 0x14171d;
const RED: u32 = 0xf25f5c;
const AMBER: u32 = 0xf0b43c;
const BLUE: u32 = palette::ACCENT[1];
const GRAY: [u8; 4] = [0x9a, 0x9d, 0xa3, 0xff];

/// A frame of the scene
pub struct Drawing {
    pub frame: Frame,
    pub names: Option<Names>,
    /// The aircraft around, on the view
    pub around: Vec<Spotted>,
    /// Another is to follow by itself
    pub again: bool,
}

fn projection(look: MapLook) -> Projection {
    match look.globe {
        true => Projection::Globe,
        false => Projection::Mercator,
    }
}

/// Where a view sees the map from
#[derive(Clone, Copy)]
pub struct Place {
    flat: bool,
    /// None over the whole flight; else where on the world its target is too, as the frame it is
    /// in follows it
    camera: Option<(OrbitCamera, [f64; 2])>,
}

impl Place {
    /// Over the whole flight
    pub fn whole(flat: bool) -> Place {
        Place { flat, camera: None }
    }

    pub fn is_flat(&self) -> bool {
        self.flat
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
    /// The photos and the snapshots, as high as the flight
    standing: Standing,
    /// The land is a map, by day
    pale: bool,
    /// Whether the camera is to go back to the whole flight
    fit: bool,
    /// Where the next frame is seen from, at once
    turned: Option<Place>,
    /// How far the view is out of the aircraft's place, from 0 in it to 1, and out of the
    /// pilot's
    outside: f32,
    curtained: f32,
}

impl Scene {
    /// The map of a flight: its tiles come through `platform`, its names are written by
    /// `lettering`
    pub fn new(
        flight: &Arc<Flight>,
        platform: Arc<dyn Platform>,
        lettering: impl Lettering + 'static,
        choices: Choices,
    ) -> Scene {
        let mut view = View::new(platform, lettering, choices.servers.clone());
        view.set_language(choices.language.clone());
        view.set_flat(!choices.display.three_d);
        view.set_projection(projection(choices.look));
        view.set_tilt(choices.framing.tilt);
        view.set_follow_distance(choices.framing.distance);
        Scene {
            view,
            flight: flight.clone(),
            ground: None,
            flown: Flown::of(flight),
            models: Look::new(colors(), flight.airframe()),
            track: Track::new(flight, None, choices.display.color_by),
            choices,
            standing: Standing::default(),
            pale: false,
            fit: false,
            turned: None,
            outside: 1.0,
            curtained: 1.0,
        }
    }

    pub fn choose(&mut self, choices: Choices) {
        let color_by = choices.display.color_by;
        if color_by != self.choices.display.color_by {
            self.track = Track::new(&self.flight, self.ground.as_deref(), color_by);
        }
        if choices.look.globe != self.choices.look.globe {
            self.view.set_projection(projection(choices.look));
        }
        if choices.language != self.choices.language {
            self.view.set_language(choices.language.clone());
        }
        let (servers, before) = (&choices.servers, &self.choices.servers);
        if servers.imagery != before.imagery {
            self.view.set_imagery(servers.imagery.clone());
        }
        if servers.vector != before.vector {
            self.view.set_vector(servers.vector.clone());
        }
        if servers.trees != before.trees {
            self.view.set_trees(servers.trees.clone());
        }
        let (framing, before) = (choices.framing, self.choices.framing);
        if framing.tilt != before.tilt {
            self.view.set_tilt(framing.tilt);
        }
        if framing.distance != before.distance {
            self.view.set_follow_distance(framing.distance);
        }
        self.choices = choices;
    }

    /// Takes the channels of the ground: more to color the track by
    pub fn set_ground(&mut self, ground: &Arc<Flight>) {
        self.track = Track::new(&self.flight, Some(ground), self.choices.display.color_by);
        self.ground = Some(ground.clone());
    }

    pub fn is_flat(&self) -> bool {
        self.view.is_flat()
    }

    pub fn toggle_flat(&mut self) {
        let flat = !self.view.is_flat();
        self.view.glide_flat(flat);
    }

    /// Where it is seen from, to come back to
    pub fn place(&self) -> Place {
        self.turned.unwrap_or_else(|| Place {
            flat: self.view.is_flat(),
            camera: self.view.camera().map(|camera| {
                let [east, north, _] = camera.target;
                (camera, self.view.local().to_world(east, north))
            }),
        })
    }

    pub fn turn_to(&mut self, place: Place) {
        self.turned = Some(place);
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

    /// The land is a map, by day: what is right on it is dark
    pub fn is_pale(&self) -> bool {
        self.pale
    }

    /// The light at `t` seconds
    fn light(&self, t: f64) -> Light {
        let sun = sun(&self.flight, t);
        let time = match self.choices.display.lighting {
            Lighting::Auto => return sun.map_or_else(Light::default, Light::under),
            Lighting::Theme if self.choices.dark => TimeOfDay::Night,
            Lighting::Theme | Lighting::Day => TimeOfDay::Day,
            Lighting::Dawn => TimeOfDay::Dawn,
            Lighting::Dusk => TimeOfDay::Dusk,
            Lighting::Night => TimeOfDay::Night,
        };
        Light::of(time, sun)
    }

    /// The frame at `t` seconds; none without a position to show
    pub fn frame(&mut self, gestures: &Gestures, viewport: &Viewport, t: f64) -> Option<Drawing> {
        let light = self.light(t);
        let Choices {
            camera,
            ref display,
            look,
            trees,
            framing,
            ..
        } = self.choices;
        let path = display.path;
        let shows = |layer| display.shows(layer);
        // A map is dark at night
        let palette = match light.night >= 0.5 {
            true => Palette::Dark,
            false => Palette::Light,
        };
        self.pale = display.drawn && palette == Palette::Light;
        self.view.paint(display.drawn.then_some(palette));
        self.view.show_buildings(shows(Layer::Buildings));
        let Scene {
            view, flown, track, ..
        } = self;
        let flown = flown.as_mut()?;
        let key = track.key();
        let points = || points(track);
        let [width, height] = viewport.size;
        let [over, under] = if height < TALL { [0.0; 2] } else { COVERED };
        let [top, right, bottom, left] = framing.padding;
        let (top, bottom) = (top.max(over), bottom.max(under));
        view.set_padding([top, right, bottom, left]);
        // Farther, for the whole flight to be in what is left
        let left_of = |side: f32, covered: f32| side / (side - covered).max(side / 5.0);
        let farther = left_of(height, top + bottom).max(left_of(width, left + right));
        let reach = (NEAREST, view.farthest());
        let whole = |flown: &Flown, store: &Store, local: &Local, line: &Line| {
            let mut whole = flown.fit(store, local, line);
            whole.zoom(farther, reach);
            whole
        };
        let local = view.begin(gestures, viewport, || flown.local());
        let (store, elevation) = view.land();
        let placed = flown.keep_land(store, elevation, key, &points);
        let line = flown.track(view.store(), key, &points);
        view.start(|store| whole(flown, store, &local, &line));
        // The land of the takeoff came, or a double click: in the free camera only, the others stay
        // on the aircraft, as near as they are
        let free = camera == Camera::Free;
        if self.fit || (free && (placed || gestures.double_click)) {
            self.fit = false;
            let whole = whole(flown, view.store(), &local, &line);
            match placed {
                true => view.jump_to(whole),
                false => view.fly_to(whole),
            }
        }
        if let Some(place) = self.turned.take() {
            view.set_flat(place.flat);
            match place.camera {
                Some((mut seen, at)) => {
                    let [east, north] = local.from_world(at);
                    (seen.target[0], seen.target[1]) = (east, north);
                    view.jump_to(seen);
                    // Tilted as it was
                    view.set_camera(seen);
                }
                None => view.jump_to(whole(flown, view.store(), &local, &line)),
            }
            // Nothing fades: it is another map to the eye
            self.outside = if camera == Camera::Fpv { 0.0 } else { 1.0 };
            self.curtained = if camera == Camera::Pilot { 0.0 } else { 1.0 };
        }
        let taken = [
            (Taken::Photo, Layer::Photos),
            (Taken::Snapshot, Layer::Snapshots),
        ];
        let taken = taken
            .into_iter()
            .filter(|(_, layer)| shows(*layer))
            .map(|(taken, _)| (taken, flown.shots(view.store(), &line, taken)));
        let taken: Vec<_> = taken.collect();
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
            mut frame,
            names,
            projector,
        } = view.frame(Style {
            background: bytes(BEHIND),
            // Over the imagery only: a map has no sky
            sky: view.painted().is_none().then_some(Sky { stars: scale }),
            ground: bytes(GROUND),
            light,
            windows: look.windows,
            shadows: look.shadows,
            trees,
        })?;
        // From the top the flight lies on its land, where a map in 2D has it
        let stands = match inside {
            true => 1.0,
            false => 1.0 - flatness(frame.camera.pitch),
        };
        let shown = match path {
            _ if inside => LineShown::Hidden,
            PathShown::Whole => LineShown::All,
            PathShown::Flown => LineShown::Until(t),
            PathShown::Trail => LineShown::Trail {
                until: t,
                span: TRAIL,
            },
            PathShown::None => LineShown::Hidden,
        };
        frame.lines = vec![LineLayer {
            line: line.clone(),
            shown,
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
        // Near only, and far enough from each other
        let scale_of = frame.camera.meters_per_point(height);
        let mut photos = Vec::new();
        for (taken, shots) in taken {
            if inside || frame.globe > 0.0 {
                break;
            }
            let shots = self.standing.at(taken, shots, stands);
            // Without the path, all of them are what is left of it
            let range = captures::shown(
                &shots,
                match path {
                    PathShown::None => LineShown::All,
                    _ => shown,
                },
            );
            if !captures::pinholes(&shots, &range, scale_of) {
                continue;
            }
            let photos_shown = Photos {
                taken,
                last: captures::last(&shots, &range, t),
                shown: range,
                shots,
            };
            photos.push(ModelLayer {
                origin: line.origin,
                models: self.models.photos(&photos_shown, size, outside),
            });
        }
        let near = globe::zoom(&local, scale_of) >= around::FARTHEST;
        let spotted = match flown.takeoff() {
            Some(takeoff) if near && shows(Layer::Traffic) => {
                spot(&projector, takeoff, &around::planes(&self.flight, t))
            }
            _ => Vec::new(),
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
        // Under the home point and the aircraft
        photos.push(ModelLayer {
            origin: line.origin,
            models: home.into_iter().chain(aircraft).collect(),
        });
        frame.models = photos;
        Some(Drawing {
            frame,
            names,
            around: spotted,
            again: again || self.view.is_moving(),
        })
    }

    /// The aircraft as it stands, with the obstacles around it and its camera
    fn around(&self, mut pose: Pose, stands: f32, t: f64) -> Pose {
        pose.position[2] = sink(pose.position[2], pose.floor, stands);
        pose.recording = self.flight.recording_at(t).is_some();
        let display = &self.choices.display;
        if !display.shows(Layer::Camera) {
            pose.gimbal = None;
        }
        if display.shows(Layer::Obstacles) && self.choices.camera != Camera::Fpv {
            pose.obstacles = obstacles_at(&self.flight, t)
                .map(|side| Some(bytes(if side?.close { RED } else { AMBER })));
        }
        pose
    }
}

fn bytes(color: u32) -> [u8; 4] {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b, 0xff]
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
