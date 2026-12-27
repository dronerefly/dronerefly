//! A flight on the map: where it took off, its track on the land, the aircraft and the home
//! point at a time. Built from the flight and the land alone, in the frame of its track,
//! wherever the view is; its heights are the land's, asked of the tiles of the map.

use std::sync::Arc;

use dronerefly_map::geo::{mercator, Area, Local, TileId};
use dronerefly_map::math::Vec3;
use dronerefly_map::store::{Store, ALONG_ZOOM};
use dronerefly_map::{Line, OrbitCamera, PathPoint, TileServer};
use dronerefly_model::{Channel, EventKind, Flight};

use crate::photos::{Shot, Taken};
use crate::pose::{self, Pose};

/// Room around the track, in meters, and the smallest area
const MARGIN: f64 = 150.0;
const MIN_SIZE: f64 = 600.0;
/// Meters the pilot stands behind the takeoff, against the aircraft's heading there, and the
/// height of their eyes above the land
const PILOT_BACK: f32 = 8.0;
const PILOT_EYES: f32 = 1.7;

/// A flight on the map
pub struct Flown {
    /// The flight
    pub log: Arc<Flight>,
    /// The area its track covers, with room around it
    pub area: Area,
    /// The home point where the aircraft took off; without one, its first position
    takeoff_at: (f64, f64),
    /// The takeoff's height above the sea, once the land there came: the flight is drawn from
    /// then, placed once, so that it doesn't jump
    takeoff: Option<f32>,
    /// The tiles of land kept along the track, for the key of the track they are under
    along: (u64, Vec<TileId>),
    /// The track on the land, for the key of its path and the revision of the land it was
    /// placed on, with the box of the world it covers
    track: Option<Built>,
    /// The photos taken and the snapshots, placed on the track they were placed for
    shots: [Option<Placed>; 2],
}

/// Photos on the track they were placed for
type Placed = (Arc<Line>, Arc<[Shot]>);

/// A track placed on the land
struct Built {
    key: u64,
    revision: u64,
    /// West, north, east, south, in the world's coordinates
    area: [f64; 4],
    track: Arc<Line>,
}

impl Flown {
    /// The flight on the map; none without a position
    pub fn of(log: &Arc<Flight>) -> Option<Flown> {
        let positions: Vec<(f64, f64)> = log
            .track()
            .iter()
            .map(|p| (p.latitude, p.longitude))
            .collect();
        let home = match (
            log.values(Channel::HomeLatitude),
            log.values(Channel::HomeLongitude),
        ) {
            (Some(lat), Some(lon)) => (0..lat.len().min(lon.len()))
                .map(|i| (lat.get(i), lon.get(i)))
                .find(|(lat, lon)| lat.is_finite() && lon.is_finite()),
            _ => None,
        };
        let first = positions
            .iter()
            .copied()
            .find(|(lat, lon)| lat.is_finite() && lon.is_finite());
        let area = Area::around(positions, MARGIN, MIN_SIZE)?;
        let takeoff_at = home.or(first).unwrap_or_else(|| area.center());
        Some(Flown {
            log: log.clone(),
            area,
            takeoff_at,
            takeoff: None,
            along: (0, Vec::new()),
            track: None,
            shots: [None, None],
        })
    }

    /// The frame of its track, around the takeoff
    pub fn local(&self) -> Local {
        Local::new(self.takeoff_at.0, self.takeoff_at.1)
    }

    /// The camera that shows the whole flight from the south, in `local`: its track, or
    /// without a point, its area, on the land at its middle where it came. The track is taken
    /// over the land kept along it, not the land drawn: that one may still be a coarse tile,
    /// tens of meters off, and a map in 2D, whose camera stays as high when the sharper land
    /// comes, would end nearer or farther as the tiles came in one order or another.
    pub fn fit(&self, store: &Store, local: &Local, track: &Line) -> OrbitCamera {
        if !track.points.is_empty() {
            let takeoff = self.takeoff.unwrap_or_default();
            let ground = |world: [f64; 2]| store.land_along(world).unwrap_or(takeoff);
            return over(track, &ground).fit(local);
        }
        let (lat, lon) = self.area.center();
        let [east, north] = local.to_local(lat, lon);
        let height = store
            .land_at(local.to_world(east, north))
            .unwrap_or_default();
        OrbitCamera::fit([east, north, f64::from(height)], self.radius() * 0.6)
    }

    /// Half the diagonal of the area, in meters
    pub fn radius(&self) -> f32 {
        let (w, h) = self.area.size();
        ((w * w + h * h).sqrt() / 2.0) as f32
    }

    /// The takeoff's height above the sea, once its land came
    pub fn takeoff(&self) -> Option<f32> {
        self.takeoff
    }

    /// Keeps the land along its track, the takeoff's first, and takes the takeoff's height
    /// once it came; whether it came now
    pub fn keep_land(
        &mut self,
        store: &mut Store,
        elevation: Option<&TileServer>,
        path_key: u64,
        path: &dyn Fn() -> Vec<PathPoint>,
    ) -> bool {
        let takeoff = mercator(self.takeoff_at.0, self.takeoff_at.1);
        if self.along.0 != path_key || self.along.1.is_empty() {
            let points = path();
            let world = std::iter::once([takeoff.0, takeoff.1]).chain(
                points
                    .iter()
                    .filter(|p| p.lat.is_finite() && p.lon.is_finite())
                    .map(|p| {
                        let (x, y) = mercator(p.lat, p.lon);
                        [x, y]
                    }),
            );
            self.along = (path_key, tiles_under(world, ALONG_ZOOM));
        }
        store.keep_along(&self.along.1, elevation);
        if self.takeoff.is_some() {
            return false;
        }
        self.takeoff = store.land_along([takeoff.0, takeoff.1]);
        self.takeoff.is_some()
    }

    /// The height of the land at a place of the world, as drawn; until it came, the takeoff's,
    /// a guess for what stands on it out of the view
    fn ground_at(&self, store: &Store, world: [f64; 2]) -> f32 {
        store
            .land_at(world)
            .unwrap_or(self.takeoff.unwrap_or_default())
    }

    /// Its track on the land, placed again as the land drawn changes; empty until the
    /// takeoff's height is known
    pub fn track(
        &mut self,
        store: &Store,
        path_key: u64,
        path: &dyn Fn() -> Vec<PathPoint>,
    ) -> Arc<Line> {
        let key = path_key ^ u64::from(self.takeoff.is_some());
        let revision = store.revision();
        // The land drawn changes as the view moves: the track is placed again only when it
        // does under it
        if let Some(built) = &mut self.track {
            if built.key == key && !store.changed_since(built.revision, built.area) {
                built.revision = revision;
                return built.track.clone();
            }
        }
        let path = path();
        let area = path.iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[west, north, east, south], point| {
                let (x, y) = mercator(point.lat, point.lon);
                [west.min(x), north.min(y), east.max(x), south.max(y)]
            },
        );
        let track = Arc::new(match self.takeoff {
            Some(height) => Line::new(self.local(), height, &path, &|lat, lon| {
                let (x, y) = mercator(lat, lon);
                self.ground_at(store, [x, y])
            }),
            None => Line {
                origin: self.local(),
                points: Vec::new(),
            },
        });
        self.track = Some(Built {
            key,
            revision,
            area,
            track: track.clone(),
        });
        track
    }

    /// The aircraft at a time, in the frame of its track, once it is placed on the land
    pub fn pose(&self, store: &Store, track: &Line, t: f64) -> Option<Pose> {
        let height = self.takeoff?;
        let land = |world: [f64; 2]| self.ground_at(store, world);
        pose::pose_at(track, height, &land, &self.log, t)
    }

    /// The aircraft while the log has no position yet: a ghost where the track starts, turned as
    /// it is at that time. None from the track's start on.
    pub fn waiting(&self, store: &Store, track: &Line, t: f64) -> Option<Pose> {
        let first = track.points.first().filter(|first| t < first.t)?;
        let [roll, pitch, yaw] = pose::radians(self.log.attitude_at(t));
        Some(Pose {
            roll,
            pitch,
            yaw,
            ghost: true,
            ..self.pose(store, track, first.t)?
        })
    }

    /// Where the cameras on the aircraft are at a time: on it, or while the log has no position
    /// yet, or no more, where the track starts or ends
    pub fn carrier(&self, store: &Store, track: &Line, t: f64) -> Option<Pose> {
        self.pose(store, track, t).or_else(|| {
            let (first, last) = (track.points.first()?, track.points.last()?);
            self.pose(store, track, t.clamp(first.t, last.t))
        })
    }

    /// The photos taken, or the snapshots, where the aircraft was on its track and where its gimbal looked: made
    /// again only with the track
    pub fn shots(&mut self, store: &Store, track: &Arc<Line>, taken: Taken) -> Arc<[Shot]> {
        let kind = match taken {
            Taken::Photo => EventKind::Photo,
            Taken::Snapshot => EventKind::Snapshot,
        };
        if let Some((of, shots)) = &self.shots[taken as usize] {
            if Arc::ptr_eq(of, track) {
                return shots.clone();
            }
        }
        let shots: Arc<[Shot]> = self
            .log
            .events()
            .iter()
            .filter(|event| event.kind == kind)
            .filter_map(|event| {
                let pose = self.pose(store, track, event.t)?;
                // Without a gimbal, ahead of the aircraft
                let (pitch, heading, _) = pose.gimbal.unwrap_or((0.0, pose.yaw, 0.0));
                Some(Shot {
                    t: event.t,
                    position: pose.position,
                    floor: pose.floor,
                    pitch,
                    heading,
                    attitude: [pose.yaw, pose.pitch, pose.roll],
                    photos: event.count,
                })
            })
            .collect();
        self.shots[taken as usize] = Some((track.clone(), shots.clone()));
        shots
    }

    /// Where the pilot's eyes are, in the frame of its track: behind the takeoff, against the
    /// aircraft's heading there, over the land, or over the takeoff's until the land there
    /// came
    pub fn pilot(&self, store: &Store, track: &Line) -> Option<Vec3> {
        let first = track.points.first()?;
        let start = self.pose(store, track, first.t)?;
        let (east, north) = start.yaw.sin_cos();
        let [x, y, _] = first.position;
        let at = [x - east * PILOT_BACK, y - north * PILOT_BACK];
        let land = store.land_at(track.origin.to_world(f64::from(at[0]), f64::from(at[1])));
        Some([at[0], at[1], land.unwrap_or(start.floor) + PILOT_EYES])
    }

    /// The home point at a time, on the land, in the frame of its track
    pub fn home(&self, store: &Store, track: &Line, t: f64) -> Option<Vec3> {
        self.takeoff?;
        let land = |world: [f64; 2]| self.ground_at(store, world);
        pose::home_at(&track.origin, &land, &self.log, t)
    }
}

/// The tiles of a zoom under the points, each once, in their order
pub fn tiles_under(points: impl IntoIterator<Item = [f64; 2]>, z: u8) -> Vec<TileId> {
    let n = f64::from(1u32 << z);
    let last = (1u32 << z) - 1;
    let index = |v: f64| ((v * n).floor().max(0.0) as u32).min(last);
    let mut seen = std::collections::HashSet::new();
    points
        .into_iter()
        .map(|[x, y]| TileId {
            z,
            x: index(x),
            y: index(y),
        })
        .filter(|id| seen.insert(*id))
        .collect()
}

/// A track over another ground than the one it was placed on, given at a place of the world:
/// its points that follow the ground on it, the others at their height
fn over(track: &Line, ground: &dyn Fn([f64; 2]) -> f32) -> Line {
    let mut track = track.clone();
    for point in &mut track.points {
        let [east, north, height] = point.position;
        let under = ground(track.origin.to_world(f64::from(east), f64::from(north)));
        if height == point.ground {
            point.position[2] = under;
        }
        point.ground = under;
    }
    track
}

#[cfg(test)]
mod tests {
    use dronerefly_map::platform::{Failure, Fetching, Platform, Work};
    use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

    use super::*;

    #[test]
    fn the_camera_on_a_track_is_the_same_whatever_the_land_it_was_placed_on() {
        let origin = Local::new(45.0, 6.0);
        // In the air, then without a height, along the ground
        let path =
            [(45.0, 2.0), (45.0002, 5.0), (45.0004, f32::NAN)].map(|(lat, height)| PathPoint {
                t: 0.0,
                lat,
                lon: 6.0,
                height,
                color: [0; 4],
                breaks: false,
            });
        // On the land as it is, 36 m up, and on a coarse tile that has it at 15 m
        let placed = |ground: f32| Line::new(origin, 35.0, &path, &|_, _| ground);
        let (sharp, coarse) = (placed(36.0), placed(15.0));
        assert_ne!(sharp.fit(&origin), coarse.fit(&origin));
        assert_eq!(over(&coarse, &|_| 36.0), sharp);
        assert_eq!(over(&coarse, &|_| 36.0).fit(&origin), sharp.fit(&origin));
    }

    /// A platform that does nothing: no server is asked for the land
    struct Idle;

    impl Platform for Idle {
        fn fetch(&self, _: String) -> Fetching {
            Box::pin(async { Err(Failure::Missing) })
        }

        fn spawn(&self, _: Work) {}

        fn wake(&self, _: std::time::Duration) {}
    }

    #[test]
    fn the_cameras_wait_where_the_track_starts_until_the_log_has_a_position() {
        let (nan, t) = (f64::NAN, vec![0.0, 1.0, 2.0, 3.0]);
        let series = [
            (Channel::Latitude, vec![nan, nan, 45.0, 45.001]),
            (Channel::Longitude, vec![nan, nan, 6.0, 6.0]),
            (Channel::HeightAboveTakeoff, vec![0.0, 0.0, 10.0, 20.0]),
        ];
        let series = series.map(|(channel, values)| (channel, Values::F64(values)));
        let frames = FrameData {
            t,
            series: series.into_iter().collect(),
            ..FrameData::default()
        };
        let data = FlightData::from_frames(LogMeta::default(), frames);
        let mut flown = Flown::of(&Arc::new(Flight::new(data))).unwrap();
        let path = || {
            [(2.0, 45.0, 10.0), (3.0, 45.001, 20.0)]
                .map(|(t, lat, height)| PathPoint {
                    t,
                    lat,
                    lon: 6.0,
                    height,
                    color: [0; 4],
                    breaks: false,
                })
                .to_vec()
        };
        let mut store = Store::new(Arc::new(Idle));
        assert!(flown.keep_land(&mut store, None, 1, &path));
        let track = flown.track(&store, 1, &path);
        // No position before the first one, but a ghost there and a place for the cameras
        assert!(flown.pose(&store, &track, 0.0).is_none());
        let ghost = flown.waiting(&store, &track, 0.0).unwrap();
        assert!(ghost.ghost);
        assert!(flown.waiting(&store, &track, 2.0).is_none());
        let waiting = flown.carrier(&store, &track, 0.0).unwrap();
        let first = flown.pose(&store, &track, 2.0).unwrap();
        assert_eq!(waiting.position, first.position);
        assert_eq!(ghost.position, first.position);
        assert!(!first.ghost);
        // On the aircraft from then on
        let flying = flown.carrier(&store, &track, 2.5).unwrap();
        assert_eq!(
            flying.position,
            flown.pose(&store, &track, 2.5).unwrap().position
        );
        assert_ne!(flying.position, first.position);
    }

    #[test]
    fn the_tiles_under_points_come_once_each_in_their_order() {
        let tiles = tiles_under([[0.1, 0.1], [0.9, 0.1], [0.12, 0.13], [1.0, 1.0]], 1);
        assert_eq!(
            tiles,
            [
                TileId { z: 1, x: 0, y: 0 },
                TileId { z: 1, x: 1, y: 0 },
                TileId { z: 1, x: 1, y: 1 },
            ]
        );
    }
}
