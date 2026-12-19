//! The ground under the flight: the elevation tiles under its track, fetched once per flight
//! whatever the panels shown, and the channels they give, the height above the ground, the
//! ground's height above the takeoff's, and the altitude where the log has none. They come a moment after the flight, and never without
//! an elevation source or its tiles.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dronerefly_map::geo::{mercator, TileId};
use dronerefly_map::platform::{Failure, Jobs, Platform, PARALLEL};
use dronerefly_map::terrain::Dem;
use dronerefly_map::TileServer;
use dronerefly_model::{Channel, Derived, FlightData, FlightLog, Series, Stream};

/// The zoom of the elevation tiles asked for: a few meters a pixel in tiles of 512, sharper than
/// the land is known in most places; where the server has none, the zooms under it
const ZOOM: u8 = 14;

/// The aircraft's height above the ground under it
pub const ABOVE_GROUND: Channel = Channel::Derived(Derived::HeightAboveGround);
/// The height of the ground under the aircraft above the takeoff's
pub const GROUND_HEIGHT: Channel = Channel::Derived(Derived::GroundHeight);

type Fetched = (TileId, Result<Option<Dem>, Failure>);

/// The ground under the open flight, its tiles fetched by the platform
pub struct Ground {
    platform: Arc<dyn Platform>,
    elevation: Option<TileServer>,
    /// The flight the rest is for
    flight: Option<Arc<FlightLog>>,
    /// To ask for, and asked for without an answer yet
    queue: Vec<TileId>,
    asked: BTreeSet<TileId>,
    in_flight: usize,
    dems: HashMap<TileId, Dem>,
    fetching: Jobs<Fetched>,
    /// No tile is left to come: the channels are made, or can't be
    done: bool,
}

impl Ground {
    /// The ground from the tiles of an elevation server, fetched by `platform`; without a
    /// server, no ground
    pub fn new(platform: Arc<dyn Platform>, elevation: Option<TileServer>) -> Self {
        Ground {
            fetching: Jobs::new(&platform),
            platform,
            elevation,
            flight: None,
            queue: Vec::new(),
            asked: BTreeSet::new(),
            in_flight: 0,
            dems: HashMap::new(),
            done: true,
        }
    }

    /// Whether tiles are still to come
    pub fn is_loading(&self) -> bool {
        !self.done
    }

    /// Follows the open flight: asks for the tiles under a new one, takes those that came, and
    /// gives the channels of its ground once none is left to come, for the session
    pub fn update(&mut self, flight: Option<&Arc<FlightLog>>) -> Option<Arc<FlightLog>> {
        let same = match (flight, &self.flight) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.start(flight);
        }
        for ended in self.fetching.poll() {
            self.in_flight -= 1;
            // A job that panics ends as a failed tile: `spawn_or` below
            let Ok((id, result)) = ended else { continue };
            match result {
                Ok(Some(dem)) => {
                    self.dems.insert(id, dem);
                }
                // The server has none there: the one over it, coarser
                Err(Failure::Missing) => {
                    if let Some(parent) = id.parent() {
                        self.ask(parent);
                    }
                }
                // Not an image, or the request failed: no heights there
                Ok(None) | Err(Failure::Failed(_)) => {}
            }
        }
        self.send();
        if !self.done && self.in_flight == 0 && self.queue.is_empty() {
            self.done = true;
            return self
                .flight
                .as_deref()
                .and_then(|f| self.channels(f))
                .map(Arc::new);
        }
        None
    }

    fn start(&mut self, flight: Option<&Arc<FlightLog>>) {
        // The answers for the flight before are dropped as they come
        self.fetching = Jobs::new(&self.platform);
        self.in_flight = 0;
        self.queue.clear();
        self.asked.clear();
        self.dems.clear();
        self.done = false;
        self.flight = flight.cloned();
        let (Some(flight), Some(server)) = (flight, &self.elevation) else {
            return;
        };
        let zoom = ZOOM.min(server.max_zoom);
        let under: BTreeSet<TileId> = takeoff(flight)
            .into_iter()
            .chain(positions(flight).map(|(_, p)| p))
            .map(|(lat, lon)| tile_at(lat, lon, zoom))
            .collect();
        for id in under {
            self.ask(id);
        }
    }

    fn ask(&mut self, id: TileId) {
        if self.asked.insert(id) {
            self.queue.push(id);
        }
    }

    /// Asks for the tiles queued, a few at a time
    fn send(&mut self) {
        let Some(server) = &self.elevation else {
            self.queue.clear();
            return;
        };
        while self.in_flight < PARALLEL {
            let Some(id) = self.queue.pop() else { break };
            let url = server.tile_url(id.z, id.x, id.y);
            self.in_flight += 1;
            let fetching = self.platform.fetch(url);
            self.fetching.spawn_or(
                async move {
                    let fetched = fetching.await;
                    (id, fetched.map(|bytes| Dem::decode(id, &bytes)))
                },
                move |message| (id, Err(Failure::Failed(message))),
            );
        }
    }

    /// Meters above the sea at a place, from the sharpest tile there that came
    fn height(&self, lat: f64, lon: f64) -> Option<f32> {
        (0..=ZOOM).rev().find_map(|z| {
            let dem = self.dems.get(&tile_at(lat, lon, z))?;
            Some(dem.height_at(lat, lon))
        })
    }

    /// The ground's channels of a flight, from the tiles that came, at the records of its
    /// position; none without the takeoff's ground
    fn channels(&self, flight: &FlightLog) -> Option<FlightLog> {
        let (lat, lon) = takeoff(flight)?;
        let base = self.height(lat, lon)?;
        let timeline = flight.timeline(Channel::Latitude)?;
        let frames = timeline.len();
        let mut ground = vec![f32::NAN; frames];
        let mut above = vec![f32::NAN; frames];
        let height = flight.series_on(Channel::HeightAboveTakeoff, Channel::Latitude);
        let height = height.as_deref();
        for (i, (lat, lon)) in positions(flight) {
            let Some(here) = self.height(lat, lon) else {
                continue;
            };
            ground[i] = here - base;
            if let Some(height) = height {
                above[i] = height.get(i) as f32 - ground[i];
            }
        }
        let mut series = vec![
            (GROUND_HEIGHT, Series::F32(ground)),
            (ABOVE_GROUND, Series::F32(above)),
        ];
        if let Some(height) = height.filter(|_| !flight.has(Channel::AltitudeMsl)) {
            let altitude = height.iter().map(|height| height as f32 + base);
            series.push((Channel::AltitudeMsl, Series::F32(altitude.collect())));
        }
        let mut data = FlightData::default();
        let t = timeline.t.clone();
        data.streams
            .push(Stream::sampled("ground", t, series.into_iter().collect()));
        Some(FlightLog::new(data))
    }
}

/// The frames with a position, by their index
fn positions(flight: &FlightLog) -> impl Iterator<Item = (usize, (f64, f64))> + '_ {
    let lat = flight.series(Channel::Latitude);
    let lon = flight.series(Channel::Longitude);
    let frames = lat.zip(lon).map_or(0, |(a, b)| a.len().min(b.len()));
    (0..frames).filter_map(move |i| {
        let (lat, lon) = (lat?.get(i), lon?.get(i));
        (lat.is_finite() && lon.is_finite()).then_some((i, (lat, lon)))
    })
}

/// Where the height above takeoff starts from: the home point, else the first position, as the
/// map places the track
fn takeoff(flight: &FlightLog) -> Option<(f64, f64)> {
    let home = match (
        flight.series(Channel::HomeLatitude),
        flight.series(Channel::HomeLongitude),
    ) {
        (Some(lat), Some(lon)) => (0..lat.len().min(lon.len()))
            .map(|i| (lat.get(i), lon.get(i)))
            .find(|(lat, lon)| lat.is_finite() && lon.is_finite()),
        _ => None,
    };
    home.or_else(|| positions(flight).next().map(|(_, p)| p))
}

/// The tile of a zoom a place is on
fn tile_at(lat: f64, lon: f64, z: u8) -> TileId {
    let (x, y) = mercator(lat, lon);
    let n = f64::from(1u32 << z);
    let last = (1u32 << z) - 1;
    TileId {
        z,
        x: ((x * n).floor().max(0.0) as u32).min(last),
        y: ((y * n).floor().max(0.0) as u32).min(last),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::task::{Context, Waker};
    use std::time::Duration;

    use dronerefly_map::platform::{Fetching, Work};
    use dronerefly_model::{Frames, LogMeta};

    use super::*;

    /// A platform whose servers have no tile, which runs its work at once and keeps the addresses
    /// asked of it
    #[derive(Default)]
    struct Bare {
        asked: Mutex<Vec<String>>,
    }

    impl Platform for Bare {
        fn fetch(&self, url: String) -> Fetching {
            self.asked.lock().unwrap().push(url);
            Box::pin(async { Err(Failure::Missing) })
        }

        fn spawn(&self, mut work: Work) {
            let mut cx = Context::from_waker(Waker::noop());
            assert!(work.as_mut().poll(&mut cx).is_ready(), "the job waits");
        }

        fn wake(&self, _: Duration) {}
    }

    #[test]
    fn where_the_server_has_no_tile_the_ones_over_it_are_asked_for_then_none() {
        let platform = Arc::new(Bare::default());
        let server = TileServer::new("tiles/{z}/{x}/{y}", "");
        let zoom = ZOOM.min(server.max_zoom);
        let mut ground = Ground::new(platform.clone(), Some(server));
        // A flight that stays over Paris
        let series = [
            (Channel::Latitude, Series::F64(vec![48.8566, 48.8566])),
            (Channel::Longitude, Series::F64(vec![2.3522, 2.3522])),
        ];
        let frames = Frames {
            t: vec![0.0, 1.0],
            series: series.into_iter().collect(),
            ..Frames::default()
        };
        let flight = Arc::new(FlightLog::new(FlightData::from_frames(
            LogMeta::default(),
            frames,
        )));
        let mut frames = 0;
        // No channel comes of it: the takeoff has no ground
        assert!(ground.update(Some(&flight)).is_none());
        while ground.is_loading() {
            assert!(ground.update(Some(&flight)).is_none());
            frames += 1;
            assert!(frames < 100, "the ground never ends");
        }
        // One tile a zoom, from the sharpest to the whole world
        let asked = platform.asked.lock().unwrap();
        assert_eq!(asked.len(), usize::from(zoom) + 1);
        let last = tile_at(48.8566, 2.3522, zoom);
        assert_eq!(asked[0], format!("tiles/{zoom}/{}/{}", last.x, last.y));
        assert_eq!(asked.last().map(String::as_str), Some("tiles/0/0/0"));
    }

    #[test]
    fn a_place_is_on_the_tile_that_covers_it() {
        // Paris at zoom 14
        assert_eq!(
            tile_at(48.8566, 2.3522, 14),
            TileId {
                z: 14,
                x: 8299,
                y: 5636
            }
        );
        // The edges of the world stay on it
        assert_eq!(tile_at(89.9, 180.0, 2), TileId { z: 2, x: 3, y: 0 });
        assert_eq!(tile_at(-89.9, -180.0, 2), TileId { z: 2, x: 0, y: 3 });
    }
}
