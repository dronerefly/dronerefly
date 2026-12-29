//! The map: the flight's land in aerial imagery, the track colored by a channel, the home
//! point and the aircraft at the playhead, all drawn by the 3D scene.
//! In 2D, its camera looks straight down, north up; in 3D, it tilts and turns. A click on the
//! track moves the playhead.

use std::sync::Arc;

use dronerefly_flight_map::ground;
pub use dronerefly_map::vector::schema::Schema;
pub use dronerefly_map::TileServer;
use dronerefly_model::{BatteryChannel, BatteryId, Channel, Flight, Link, Quantity};
use dronerefly_session::{Call, Channels, Session};
use egui::{Color32, Rect, Ui};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::scene::{self, SceneView};
use super::ViewId;

pub(super) mod chrome;
mod hud;
mod maps;
mod values;

use crate::theme;
use crate::units::Units;
pub use maps::{MapChoices, Maps};
pub use values::MapValue;

/// Seconds of the Gaussian that smooths the track: the noise of the position, a meter or so
/// back and forth, goes away, and the turns stay
const SMOOTHING: f64 = 0.6;

/// What the track is colored by
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorBy {
    #[default]
    Speed,
    /// Above the takeoff
    Height,
    /// Above the ground under the aircraft
    Agl,
    /// The distance flown since the start
    Distance,
    /// The charge left
    Battery,
    /// The strength of the link with the remote
    Signal,
    Satellites,
    /// The time since the start, from the first color to the last
    Time,
}

impl ColorBy {
    pub(super) const ALL: [ColorBy; 8] = [
        ColorBy::Speed,
        ColorBy::Height,
        ColorBy::Agl,
        ColorBy::Distance,
        ColorBy::Battery,
        ColorBy::Signal,
        ColorBy::Satellites,
        ColorBy::Time,
    ];

    fn label(self) -> &'static str {
        match self {
            ColorBy::Speed => "Speed",
            ColorBy::Height => "Height",
            ColorBy::Agl => "Above ground",
            ColorBy::Distance => "Distance",
            ColorBy::Battery => "Battery",
            ColorBy::Signal => "Signal",
            ColorBy::Satellites => "Satellites",
            ColorBy::Time => "Time",
        }
    }

    /// The channels to read, the first one the flight has
    fn channels(self) -> &'static [Channel] {
        const CHARGE: Channel = Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel);
        match self {
            ColorBy::Speed => &[Channel::HorizontalSpeed],
            ColorBy::Height => &[Channel::HeightAboveTakeoff, Channel::AltitudeMsl],
            ColorBy::Agl => &[ground::ABOVE_GROUND],
            ColorBy::Distance => &[Channel::DistanceTraveled],
            ColorBy::Battery => &[CHARGE],
            ColorBy::Signal => &[
                Channel::Signal(Link::Uplink),
                Channel::Signal(Link::Downlink),
            ],
            ColorBy::Satellites => &[Channel::GnssSatellites],
            ColorBy::Time => &[],
        }
    }

    /// Whether its low values are the ones to see: a weak signal, a low battery, few
    /// satellites. They take the gradient's last colors, the red ones, and the high values
    /// its first.
    fn low_matters(self) -> bool {
        matches!(
            self,
            ColorBy::Battery | ColorBy::Signal | ColorBy::Satellites
        )
    }

    /// What colors the track of a flight that has nothing of this: the satellites for the radio
    /// link, both of what the aircraft receives, else the speed. A view's colors are its
    /// subject's, which not every log has.
    fn fallback(self) -> Option<ColorBy> {
        match self {
            ColorBy::Signal => Some(ColorBy::Satellites),
            ColorBy::Speed | ColorBy::Time => None,
            _ => Some(ColorBy::Speed),
        }
    }

    /// A value of it as the legend writes it, in the units shown: `72 m`, `4.0 km`, `86%`,
    /// `12:40`
    fn text(self, value: f32, units: Units) -> String {
        use crate::ui::widgets::number;
        let value = f64::from(value);
        let of = |quantity: Quantity| {
            let shown = number(units.convert(quantity, value), 0);
            format!("{shown} {}", units.unit(quantity))
        };
        match self {
            ColorBy::Speed => of(Quantity::Speed),
            ColorBy::Height | ColorBy::Agl => of(Quantity::Length),
            ColorBy::Distance => {
                let (far, unit) = units.distance(value);
                let precision = if far == 0.0 { 0 } else { 1 };
                format!("{} {unit}", number(far, precision))
            }
            ColorBy::Battery | ColorBy::Signal => format!("{}%", number(value, 0)),
            ColorBy::Satellites => number(value, 0),
            ColorBy::Time => dronerefly_flight_display::format::clock(value),
        }
    }

    /// What can color the track of a flight and its ground: the time always, the others with
    /// values in the flight
    pub fn offered(channels: &Channels) -> Vec<ColorBy> {
        ColorBy::ALL
            .into_iter()
            .filter(|by| *by == ColorBy::Time || by.channel(channels).is_some())
            .collect()
    }

    /// The channel it reads of a flight and its ground: the first with values; none for the
    /// time, or when they have none of them
    fn channel(self, channels: &Channels) -> Option<Channel> {
        self.channels()
            .iter()
            .copied()
            .find(|&c| channels.values(c).is_some_and(|s| s.has_values()))
    }
}

/// How the 3D map's camera moves with the aircraft
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MapCamera {
    /// Where the user puts it
    #[default]
    Free,
    /// Around the aircraft, wherever it goes, turning with its heading in 3D: the user still
    /// turns, tilts and zooms around it
    Follow,
    /// In the aircraft's place, looking where its camera looks: a drag looks around, back once
    /// let go
    Fpv,
    /// On the ground by the takeoff, where the pilot stands, looking at the aircraft: a drag
    /// looks around, back to the aircraft once let go
    Pilot,
}

impl MapCamera {
    pub const ALL: [MapCamera; 4] = [
        MapCamera::Free,
        MapCamera::Follow,
        MapCamera::Fpv,
        MapCamera::Pilot,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MapCamera::Free => "Free camera",
            MapCamera::Follow => "Follow",
            MapCamera::Fpv => "FPV",
            MapCamera::Pilot => "Pilot",
        }
    }

    /// Its name in the commands
    pub fn name(self) -> &'static str {
        match self {
            MapCamera::Free => "free",
            MapCamera::Follow => "follow",
            MapCamera::Fpv => "fpv",
            MapCamera::Pilot => "pilot",
        }
    }

    /// Seen from someone's eyes, the aircraft's or the pilot's: a drag looks around from there,
    /// and there is no 2D
    pub fn from_eyes(self) -> bool {
        matches!(self, MapCamera::Fpv | MapCamera::Pilot)
    }

    pub fn from_name(name: &str) -> Option<MapCamera> {
        MapCamera::ALL
            .into_iter()
            .find(|camera| camera.name() == name)
    }
}

/// What the land is painted with
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Basemap {
    /// Aerial imagery
    #[default]
    Satellite,
    /// A map of roads, water and land, painted from the vector tiles
    Map,
}

impl Basemap {
    const ALL: [Basemap; 2] = [Basemap::Satellite, Basemap::Map];

    fn label(self) -> &'static str {
        match self {
            Basemap::Satellite => "Satellite",
            Basemap::Map => "Map",
        }
    }
}

/// How the map draws the world far out
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    /// On the globe, which turns into the flat map near the land
    #[default]
    Globe,
    /// Flat at every zoom, in Mercator
    Mercator,
}

impl Projection {
    pub const ALL: [Projection; 2] = [Projection::Globe, Projection::Mercator];

    pub fn label(self) -> &'static str {
        match self {
            Projection::Globe => "Globe",
            Projection::Mercator => "Flat",
        }
    }
}

impl From<Projection> for dronerefly_map::Projection {
    fn from(projection: Projection) -> Self {
        match projection {
            Projection::Globe => dronerefly_map::Projection::Globe,
            Projection::Mercator => dronerefly_map::Projection::Mercator,
        }
    }
}

impl From<dronerefly_map::Projection> for Projection {
    fn from(projection: dronerefly_map::Projection) -> Self {
        match projection {
            dronerefly_map::Projection::Globe => Projection::Globe,
            dronerefly_map::Projection::Mercator => Projection::Mercator,
        }
    }
}

/// The light of the scene: of the hour of the flight, where the sun was where and when it
/// flew, of the theme, or of an hour chosen. A map is dark at night, and light else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    /// As the sun was at the playhead: night, dawn, day or dusk, and from one to the next as it
    /// rose or set; by day without a flight, or one without its date or place
    #[default]
    Auto,
    /// Of the theme around the map: by day in a light one, at night in a dark one
    Theme,
    Dawn,
    Day,
    Dusk,
    Night,
}

impl Lighting {
    pub const ALL: [Lighting; 6] = [
        Lighting::Auto,
        Lighting::Theme,
        Lighting::Dawn,
        Lighting::Day,
        Lighting::Dusk,
        Lighting::Night,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Lighting::Auto => "Flight time",
            Lighting::Theme => "Theme",
            Lighting::Dawn => "Dawn",
            Lighting::Day => "Day",
            Lighting::Dusk => "Dusk",
            Lighting::Night => "Night",
        }
    }
}

/// Where the map's tiles come from. A source left out leaves out what it gives: the imagery
/// leaves the land in a plain color, the elevation leaves it flat, the vector tiles leave out the
/// buildings. Without any, the map draws the track alone and makes no request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSources {
    /// Aerial imagery, draped on the land
    pub imagery: Option<TileServer>,
    /// Elevation in Terrarium's encoding, for the relief
    pub elevation: Option<TileServer>,
    /// Vector tiles, for the map and the buildings: of OpenMapTiles' schema or Mapbox Streets'
    pub vector: Option<TileServer>,
    /// Trees in vector tiles of their own, the points of a layer `tree`: none by default. Those
    /// the vector tiles hold need none.
    pub trees: Option<TileServer>,
}

impl Default for MapSources {
    fn default() -> Self {
        MapSources {
            imagery: Some(TileServer::esri_world_imagery()),
            elevation: Some(TileServer::mapterhorn()),
            vector: Some(TileServer::open_free_map()),
            trees: None,
        }
    }
}

impl MapSources {
    /// No tile, and no request
    pub fn none() -> Self {
        MapSources {
            imagery: None,
            elevation: None,
            vector: None,
            trees: None,
        }
    }
}

/// How much of the track the map draws
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Full,
    /// The part flown up to the playhead
    Flown,
    /// The last seconds up to the playhead, fading out
    Trail,
    None,
}

impl Shown {
    const ALL: [Shown; 4] = [Shown::Full, Shown::Flown, Shown::Trail, Shown::None];

    fn label(self) -> &'static str {
        match self {
            Shown::Full => "Full",
            Shown::Flown => "Flown",
            Shown::Trail => "Trail",
            Shown::None => "None",
        }
    }
}

/// Seconds of the trail
const TRAIL: f64 = 5.0;

/// The controls of the stack down the map's right side that a host leaves to the user: all by
/// default. One left out is in the layers' panel neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapControls {
    /// Nearer and further
    pub zoom: bool,
    /// Back to the whole track
    pub fit: bool,
    /// How the camera moves with the aircraft
    pub camera: bool,
    /// The layers' panel
    pub layers: bool,
    /// 2D or 3D
    pub dimension: bool,
    /// Back to the north
    pub compass: bool,
}

impl Default for MapControls {
    fn default() -> Self {
        MapControls {
            zoom: true,
            fit: true,
            camera: true,
            layers: true,
            dimension: true,
            compass: true,
        }
    }
}

/// What a view shows of the map: in 2D or 3D, what its track's colors show, and what is over
/// it. Each view has its own; the other choices go with the map ([`MapChoices`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapOverlays {
    pub three_d: bool,
    /// What the track's colors show: the subject of the view
    pub colors: ColorBy,
    /// What the colors show and between which values, over the map
    pub legend: bool,
    pub status: bool,
    pub telemetry: bool,
    pub attitude: bool,
    pub battery: bool,
    pub obstacles: bool,
    pub gimbal: bool,
    pub traffic: bool,
    pub sticks: bool,
    pub camera: bool,
    pub photos: bool,
    pub snapshots: bool,
}

impl Default for MapOverlays {
    /// Everything over a map in 2D
    fn default() -> Self {
        MapOverlays {
            three_d: false,
            colors: ColorBy::default(),
            legend: true,
            status: true,
            telemetry: true,
            attitude: true,
            battery: true,
            obstacles: true,
            gimbal: true,
            traffic: true,
            sticks: true,
            camera: true,
            photos: true,
            snapshots: true,
        }
    }
}

/// The map's state between frames
pub struct MapView {
    color_by: ColorBy,
    /// How much of the track is drawn
    shown: Shown,
    /// The controls the host leaves to the user
    controls: MapControls,
    /// What the track's colors show, over the map: their name, their gradient and its ends
    pub legend: bool,
    /// The sticks of the remote controller over the map
    pub sticks: bool,
    /// Which axes each stick moves, as the viewer's settings say
    stick_mode: crate::panels::sticks::StickMode,
    /// The flight at the playhead over the map: the status bar, the values and the attitude
    pub status: bool,
    pub telemetry: bool,
    pub attitude: bool,
    /// The charge and the flight time left, centered at the top
    pub battery: bool,
    /// The nearby obstacles: around the aircraft, on the attitude's rim, and ahead in FPV
    pub obstacles: bool,
    /// The gimbal's pitch, on a scale down the right side
    pub gimbal: bool,
    /// The aircraft around, as the drone received them
    pub traffic: bool,
    /// The camera at the playhead: its pinhole on the aircraft, and a badge by it while it
    /// records
    pub camera: bool,
    /// The photos taken: pinholes where they were taken, but from far
    pub photos: bool,
    /// The images the log holds: pinholes of another color where they were taken
    pub snapshots: bool,
    /// The values of the telemetry under the map, in their order
    pub telemetry_values: Vec<MapValue>,
    /// Whether the menu of the telemetry's values is open, under its line of the layers' panel
    telemetry_open: bool,
    scene: SceneView,
    track: Option<Track>,
    /// Whether the layers' panel is open: kept here, as egui keeps one popup open at a time and
    /// its lists are popups too
    layers_open: bool,
}

impl MapView {
    pub fn new(ctx: &egui::Context, sources: &MapSources) -> Self {
        let mut scene = SceneView::new(
            ctx,
            sources.elevation.clone(),
            sources.imagery.clone(),
            sources.vector.clone(),
            sources.trees.clone(),
        );
        // In 2D until told otherwise
        scene.set_flat(true);
        MapView {
            color_by: ColorBy::Speed,
            shown: Shown::default(),
            controls: MapControls::default(),
            legend: true,
            sticks: true,
            stick_mode: Default::default(),
            status: true,
            telemetry: true,
            attitude: true,
            battery: true,
            obstacles: true,
            gimbal: true,
            traffic: true,
            camera: true,
            photos: true,
            snapshots: true,
            telemetry_values: MapValue::defaults(),
            telemetry_open: false,
            scene,
            track: None,
            layers_open: false,
        }
    }

    /// What the user chose of it that its view doesn't keep
    pub(super) fn choices(&self) -> MapChoices {
        MapChoices {
            camera: self.camera(),
            buildings: self.buildings(),
            basemap: self.basemap(),
            projection: self.projection(),
            lighting: self.lighting(),
            windows: self.windows(),
            shadows: self.shadows(),
            trees: self.trees(),
            tilt: self.tilt(),
            distance: self.follow_distance(),
            padding: self.padding(),
            telemetry: self.telemetry_values.clone(),
            track: self.shown,
            controls: self.controls,
        }
    }

    pub(super) fn set_choices(&mut self, choices: &MapChoices) {
        self.set_camera(choices.camera);
        self.set_buildings(choices.buildings);
        self.set_basemap(choices.basemap);
        self.set_projection(choices.projection);
        self.set_lighting(choices.lighting);
        self.set_windows(choices.windows);
        self.set_shadows(choices.shadows);
        self.set_trees(choices.trees);
        self.set_tilt(choices.tilt);
        self.set_follow_distance(choices.distance);
        self.set_padding(choices.padding);
        self.telemetry_values = choices.telemetry.clone();
        self.shown = choices.track;
        self.controls = choices.controls;
    }

    /// What it shows, as its view keeps it
    pub fn overlays(&self) -> MapOverlays {
        MapOverlays {
            three_d: self.three_d(),
            colors: self.color_by,
            legend: self.legend,
            status: self.status,
            telemetry: self.telemetry,
            attitude: self.attitude,
            battery: self.battery,
            obstacles: self.obstacles,
            gimbal: self.gimbal,
            traffic: self.traffic,
            sticks: self.sticks,
            camera: self.camera,
            photos: self.photos,
            snapshots: self.snapshots,
        }
    }

    /// What its view says, at once
    pub fn set_overlays(&mut self, overlays: MapOverlays) {
        self.set_three_d(overlays.three_d);
        self.set_layers(overlays);
    }

    /// The same without its dimension, which the camera may be on its way to
    fn set_layers(&mut self, overlays: MapOverlays) {
        self.color_by = overlays.colors;
        self.legend = overlays.legend;
        self.status = overlays.status;
        self.telemetry = overlays.telemetry;
        self.attitude = overlays.attitude;
        self.battery = overlays.battery;
        self.obstacles = overlays.obstacles;
        self.gimbal = overlays.gimbal;
        self.traffic = overlays.traffic;
        self.sticks = overlays.sticks;
        self.camera = overlays.camera;
        self.photos = overlays.photos;
        self.snapshots = overlays.snapshots;
    }

    /// How the 3D map's camera moves with the aircraft
    pub fn camera(&self) -> MapCamera {
        self.scene.mode
    }

    /// Another camera; back to the free one, the view of the whole track again
    pub fn set_camera(&mut self, camera: MapCamera) {
        self.scene.choose_camera(camera);
    }

    /// Whether the 3D map shows the buildings
    pub fn buildings(&self) -> bool {
        self.scene.shows_buildings()
    }

    pub fn set_buildings(&mut self, shown: bool) {
        self.scene.show_buildings(shown);
    }

    /// Whether the walls of the buildings have windows
    pub fn windows(&self) -> bool {
        self.scene.windows()
    }

    pub fn set_windows(&mut self, windows: bool) {
        self.scene.set_windows(windows);
    }

    /// Whether the buildings cast shadows, away from the light of the scene
    pub fn shadows(&self) -> bool {
        self.scene.shadows()
    }

    pub fn set_shadows(&mut self, shadows: bool) {
        self.scene.set_shadows(shadows);
    }

    /// Whether the trees show, where the vector tiles hold them
    pub fn trees(&self) -> bool {
        self.scene.trees()
    }

    pub fn set_trees(&mut self, trees: bool) {
        self.scene.set_trees(trees);
    }

    /// Leaves the shadows and the trees out whatever was chosen, which stays as it is, or not
    pub(super) fn keep_simple(&mut self, simple: bool) {
        self.scene.keep_simple(simple);
    }

    /// What the land is painted with
    pub fn basemap(&self) -> Basemap {
        self.scene.basemap()
    }

    pub fn set_basemap(&mut self, basemap: Basemap) {
        self.scene.set_basemap(basemap);
    }

    /// Back to the whole track, as its button
    pub fn fit(&mut self) {
        self.scene.reset_camera();
    }

    /// Nearer for a factor below 1, farther above, as the zoom buttons: in a short glide
    pub fn zoom_by(&mut self, factor: f32) {
        self.scene.zoom_by(factor);
    }

    /// How the map draws the world far out
    pub fn projection(&self) -> Projection {
        self.scene.projection()
    }

    pub fn set_projection(&mut self, projection: Projection) {
        self.scene.set_projection(projection);
    }

    /// The light of the scene
    pub fn lighting(&self) -> Lighting {
        self.scene.lighting()
    }

    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.scene.set_lighting(lighting);
    }

    /// The camera's tilt in 3D, in radians down from the horizon; none for the fitted one
    pub fn tilt(&self) -> Option<f32> {
        self.scene.tilt()
    }

    /// The camera at once at this tilt in 3D, and the next ones; the user still tilts it
    pub fn set_tilt(&mut self, tilt: Option<f32>) {
        self.scene.set_tilt(tilt);
    }

    /// How far the camera that follows stays from the aircraft, in meters; none for the default
    pub fn follow_distance(&self) -> Option<f32> {
        self.scene.follow_distance()
    }

    /// The camera that follows at this distance from the aircraft; the user still zooms it
    pub fn set_follow_distance(&mut self, distance: Option<f32>) {
        self.scene.set_follow_distance(distance);
    }

    /// What the host covers of the map, in points from its top, right, bottom and left edges
    pub fn padding(&self) -> [f32; 4] {
        self.scene.padding()
    }

    /// The camera's target, the aircraft it follows, in the middle of what the host leaves
    pub fn set_padding(&mut self, padding: [f32; 4]) {
        self.scene.set_padding(padding);
    }

    /// Whether the map is in 3D: its camera tilted, by the user or from the controls; in 2D
    /// it looks straight down
    pub fn three_d(&self) -> bool {
        !self.scene.is_flat()
    }

    /// In 3D or in 2D at once, without the camera going from one to the other
    pub fn set_three_d(&mut self, three_d: bool) {
        self.scene.set_flat(!three_d);
    }

    /// The imagery draped on the land, from the next frame on; none leaves the land in a plain
    /// color. The land is fetched again.
    pub fn set_imagery(&mut self, imagery: Option<TileServer>) {
        self.scene.set_imagery(imagery);
    }

    /// The vector tiles the map and the buildings are made of, from the next frame on; none
    /// leaves out the buildings and the map
    pub fn set_vector(&mut self, vector: Option<TileServer>) {
        self.scene.set_vector(vector);
    }

    /// Takes the trees from tiles of their own, or from the vector tiles
    pub fn set_tree_tiles(&mut self, trees: Option<TileServer>) {
        self.scene.set_tree_tiles(trees);
    }

    /// To 3D or back to 2D, the camera going from one to the other
    pub(crate) fn switch_dimension(&mut self, three_d: bool) {
        if three_d != self.three_d() {
            self.scene.glide_flat(!three_d);
        }
    }

    /// Whether tiles are being fetched or the camera moves
    pub fn is_loading(&self) -> bool {
        self.scene.is_loading()
    }
}

/// The track of a flight, ready to draw
struct Track {
    flight: Arc<Flight>,
    /// Its ground's channels, by where they are: none, until they come
    ground: Option<*const Flight>,
    /// What its colors are asked to show, and what they show: the next the flight has, when it
    /// has nothing of what is asked
    color_by: ColorBy,
    drawn_by: ColorBy,
    /// What the flight has to color it by
    offered: Vec<ColorBy>,
    /// Without the noise of the position
    points: Vec<TrackPoint>,
    /// The lowest and highest values, for the gradient
    range: Option<(f32, f32)>,
}

struct TrackPoint {
    t: f64,
    lat: f64,
    lon: f64,
    /// Meters above the takeoff, NaN when unknown
    height: f32,
    /// NaN when unknown
    value: f32,
    /// The line breaks before this point: a gap in the log or frames without position
    breaks: bool,
}

impl Track {
    fn new(flight: &Arc<Flight>, ground: Option<&Flight>, color_by: ColorBy) -> Self {
        let channels = Channels { flight, ground };
        let drawn_by = std::iter::successors(Some(color_by), |by| by.fallback())
            .find(|by| *by == ColorBy::Time || by.channel(&channels).is_some())
            .unwrap_or(color_by);
        let drawn = drawn_by
            .channel(&channels)
            .filter(|c| channels.values(*c).is_some());
        let offered = ColorBy::offered(&channels);
        // At the records of the position
        let heights = flight
            .values_on(Channel::HeightAboveTakeoff, Channel::Latitude)
            .filter(|s| s.has_values());
        let value = |t: f64| match drawn_by {
            ColorBy::Time => t as f32,
            _ => drawn
                .and_then(|channel| channels.value_at(channel, t))
                .map_or(f32::NAN, |v| v as f32),
        };
        let positions = flight.timeline(Channel::Latitude);
        let mut previous: Option<usize> = None;
        let mut points: Vec<TrackPoint> = flight
            .track()
            .into_iter()
            .map(|p| {
                let gap = |f| positions.is_some_and(|timeline| timeline.is_gap(f));
                let breaks = previous.is_none_or(|f| f + 1 != p.frame || gap(f));
                previous = Some(p.frame);
                TrackPoint {
                    t: p.t,
                    lat: p.latitude,
                    lon: p.longitude,
                    height: heights.as_ref().map_or(f32::NAN, |s| s.get(p.frame) as f32),
                    value: value(p.t),
                    breaks,
                }
            })
            .collect();
        smoothed(&mut points);
        let range = points.iter().map(|p| p.value).filter(|v| !v.is_nan()).fold(
            None,
            |range: Option<(f32, f32)>, v| {
                Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
            },
        );
        Track {
            flight: flight.clone(),
            ground: ground.map(std::ptr::from_ref),
            color_by,
            drawn_by,
            offered,
            points,
            range,
        }
    }

    /// What its colors show at `t`: the value of its nearest point, none when the aircraft has
    /// no position within two seconds, or no value there
    fn at(&self, t: f64) -> Option<f32> {
        let after = self.points.partition_point(|p| p.t < t);
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|index| self.points.get(index))
            .min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()))
            .filter(|p| (p.t - t).abs() <= 2.0 && !p.value.is_nan())
            .map(|p| p.value)
    }

    /// The color of a point's value, on the gradient
    fn color(&self, value: f32) -> Color32 {
        self.level(value).map_or(theme::ink_3(), ramp)
    }

    /// Where the value falls on the gradient, from 0 to 1: between the lowest and the highest,
    /// or the other way where the low values are the ones to see
    fn level(&self, value: f32) -> Option<f32> {
        let (lo, hi) = self.range?;
        if value.is_nan() {
            return None;
        }
        let level = if hi > lo {
            (value - lo) / (hi - lo)
        } else {
            0.5
        };
        Some(if self.drawn_by.low_matters() {
            1.0 - level
        } else {
            level
        })
    }
}

/// The positions and heights fitted by a line over a Gaussian in time, run by run between the
/// breaks: in a run, the mean of the points around; at its ends, where only one side is there, the
/// line goes on as the aircraft did, where a mean would lag behind it, and the aircraft would seem
/// to slow down before the break and to rush across it
fn smoothed(points: &mut [TrackPoint]) {
    let reach = 3.0 * SMOOTHING;
    let weight = |dt: f64| (-dt * dt / (2.0 * SMOOTHING * SMOOTHING)).exp();
    let mut start = 0;
    while start < points.len() {
        let end = (start + 1..points.len())
            .find(|&i| points[i].breaks)
            .unwrap_or(points.len());
        let run = &points[start..end];
        let fitted: Vec<(f64, f64, f32)> = (0..run.len())
            .map(|i| {
                let (t, lat, lon) = (run[i].t, run[i].lat, run[i].lon);
                let from = run.partition_point(|p| p.t < t - reach);
                let near = run[from..].iter().take_while(|p| p.t <= t + reach);
                // From the point itself, for the precision of the sums
                let fit_lat = Fit::of(
                    near.clone()
                        .map(|p| (p.t - t, p.lat - lat, weight(p.t - t))),
                );
                let fit_lon = Fit::of(
                    near.clone()
                        .map(|p| (p.t - t, p.lon - lon, weight(p.t - t))),
                );
                let height = Fit::of(
                    near.filter(|p| p.height.is_finite())
                        .map(|p| (p.t - t, f64::from(p.height), weight(p.t - t))),
                );
                (
                    lat + fit_lat.map_or(0.0, |f| f.at(0.0)),
                    lon + fit_lon.map_or(0.0, |f| f.at(0.0)),
                    height.map_or(f32::NAN, |f| f.at(0.0) as f32),
                )
            })
            .collect();
        for (point, (lat, lon, height)) in points[start..end].iter_mut().zip(fitted) {
            (point.lat, point.lon, point.height) = (lat, lon, height);
        }
        start = end;
    }
}

/// A line fitted to weighted values by least squares
struct Fit {
    mean_t: f64,
    mean_v: f64,
    slope: f64,
}

impl Fit {
    /// The line through `(t, value, weight)`; flat through a single time, none without weight
    fn of(points: impl Iterator<Item = (f64, f64, f64)> + Clone) -> Option<Fit> {
        let sum: f64 = points.clone().map(|(_, _, w)| w).sum();
        if sum <= 0.0 {
            return None;
        }
        let mean_t = points.clone().map(|(t, _, w)| t * w).sum::<f64>() / sum;
        let mean_v = points.clone().map(|(_, v, w)| v * w).sum::<f64>() / sum;
        let (mut covariance, mut variance) = (0.0, 0.0);
        for (t, v, w) in points {
            covariance += w * (t - mean_t) * (v - mean_v);
            variance += w * (t - mean_t) * (t - mean_t);
        }
        let slope = if variance > 1e-12 * sum {
            covariance / variance
        } else {
            0.0
        };
        Some(Fit {
            mean_t,
            mean_v,
            slope,
        })
    }

    fn at(&self, t: f64) -> f64 {
        self.mean_v + self.slope * (t - self.mean_t)
    }
}

/// Stops of the track gradient: a rainbow from blue to red, after Google's turbo without its
/// dark ends, as flight maps color their tracks. Its many hues tell near values apart, where a
/// gradient of one or two hues leaves them alike; its greens, close to the imagery's, stand
/// out from it by the track's dark edge.
const RAMP: [Color32; 8] = [
    Color32::from_rgb(0x46, 0x62, 0xd7),
    Color32::from_rgb(0x36, 0xaa, 0xf9),
    Color32::from_rgb(0x1a, 0xe4, 0xb6),
    Color32::from_rgb(0x72, 0xfe, 0x5e),
    Color32::from_rgb(0xc7, 0xef, 0x34),
    Color32::from_rgb(0xfa, 0xba, 0x39),
    Color32::from_rgb(0xf6, 0x6b, 0x19),
    Color32::from_rgb(0xd2, 0x31, 0x05),
];

/// The color of a level of the gradient, from 0 to 1
fn ramp(level: f32) -> Color32 {
    let x = level.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32;
    let i = (x as usize).min(RAMP.len() - 2);
    lerp(RAMP[i], RAMP[i + 1], x - i as f32)
}

fn lerp(a: Color32, b: Color32, f: f32) -> Color32 {
    let f = f.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// The map pane, edge to edge; gives the time of the snapshot under the pointer
#[profiling::function]
pub fn ui(
    ui: &mut Ui,
    view: &mut MapView,
    session: &Session,
    ground: Option<&Flight>,
    units: Units,
    stick_mode: crate::panels::sticks::StickMode,
    calls: &mut Vec<Call>,
) -> Option<f64> {
    let flight = session.flight()?;
    view.stick_mode = stick_mode;
    // Made again when the ground's channels come: more to color it by
    let stale = !view.track.as_ref().is_some_and(|track| {
        Arc::ptr_eq(&track.flight, flight)
            && track.ground == ground.map(std::ptr::from_ref)
            && track.color_by == view.color_by
    });
    if stale {
        view.track = Some(Track::new(flight, ground, view.color_by));
    }
    let rect = ui.available_rect_before_wrap();
    // In the theme of the land rather than of the window: light over a light map, dark over the
    // imagery and a dark map. The window's is told first, for the light that follows it.
    view.scene.set_dark(theme::palette().dark);
    let land = if view.scene.light_land() {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    theme::drawn_in(ui, land, |ui| {
        let snapshot = draw_scene(ui, view, session, units, rect, calls);
        chrome::chrome(ui, view, session, ground, units, rect);
        snapshot
    })
}

/// The scene in the map's rectangle; gives the time of the snapshot under the pointer
fn draw_scene(
    ui: &mut Ui,
    view: &mut MapView,
    session: &Session,
    units: Units,
    rect: Rect,
    calls: &mut Vec<Call>,
) -> Option<f64> {
    let (flight, track) = session.flight().zip(view.track.as_ref())?;
    let playhead = session.playhead();
    let path = || -> Vec<dronerefly_map::PathPoint> {
        track
            .points
            .iter()
            .map(|p| dronerefly_map::PathPoint {
                t: p.t,
                lat: p.lat,
                lon: p.lon,
                height: p.height,
                color: track.color(p.value).to_srgba_unmultiplied(),
                breaks: p.breaks,
            })
            .collect()
    };
    let path_key = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(flight) as usize).hash(&mut hasher);
        (track.drawn_by as u8).hash(&mut hasher);
        // Its colors change with the ground's channels only when they are read
        if track.drawn_by == ColorBy::Agl {
            track.ground.hash(&mut hasher);
        }
        hasher.finish()
    };
    let input = scene::Input {
        flight: Some(flight),
        path: &path,
        path_key,
        playhead,
        playing: session.is_playing(),
        shown: match view.shown {
            Shown::Full => dronerefly_map::LineShown::All,
            Shown::Flown => dronerefly_map::LineShown::Until(playhead),
            Shown::Trail => dronerefly_map::LineShown::Trail {
                until: playhead,
                span: TRAIL,
            },
            Shown::None => dronerefly_map::LineShown::Hidden,
        },
        obstacles: view.obstacles.then_some(units),
        traffic: (view.traffic && !flight.traffic().is_empty()).then_some(units),
        camera: view.camera,
        photos: view.photos,
        snapshots: view.snapshots,
    };
    let pointed = scene::ui(ui, &mut view.scene, rect, &input);
    if let Some(t) = pointed.clicked {
        calls.push(Call::new("playback_seek", json!({ "t": t })));
    }
    pointed.snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_the_flight_has_nothing_of_ends_at_one_every_flight_has() {
        for by in ColorBy::ALL {
            let last = std::iter::successors(Some(by), |by| by.fallback())
                .take(ColorBy::ALL.len() + 1)
                .last();
            assert!(matches!(last, Some(ColorBy::Speed | ColorBy::Time)));
        }
        // What the aircraft receives, before how it flew
        assert_eq!(ColorBy::Signal.fallback(), Some(ColorBy::Satellites));
    }

    #[test]
    fn mapbox_satellite_takes_the_users_token() {
        let server = TileServer::mapbox_satellite("pk.abc");
        assert_eq!(
            server.tile_url(7, 3, 5),
            "https://api.mapbox.com/v4/mapbox.satellite/7/3/5@2x.jpg90?access_token=pk.abc"
        );
    }

    #[test]
    fn a_track_is_colored_by_what_its_flight_and_its_ground_have() {
        use dronerefly_model::{FlightData, FrameData, LogMeta, Values};

        let frames = 4;
        let log = |series: Vec<(Channel, Vec<f32>)>| {
            Flight::new(FlightData::from_frames(
                LogMeta::default(),
                FrameData {
                    t: (0..frames).map(f64::from).collect(),
                    series: series
                        .into_iter()
                        .map(|(channel, values)| (channel, Values::F32(values)))
                        .collect(),
                    ..FrameData::default()
                },
            ))
        };
        let flight = Arc::new(log(vec![
            (Channel::Latitude, vec![45.0, 45.001, 45.002, 45.003]),
            (Channel::Longitude, vec![6.0; 4]),
            (Channel::HorizontalSpeed, vec![0.0, 4.0, 8.0, 2.0]),
            (
                Channel::Signal(Link::Downlink),
                vec![100.0, 80.0, 40.0, 90.0],
            ),
            // Logged, but never known
            (Channel::GnssSatellites, vec![f32::NAN; 4]),
        ]));
        let ground = log(vec![(ground::ABOVE_GROUND, vec![0.0, 10.0, 30.0, 20.0])]);

        // Without its ground yet: what the flight has, the distance its speed tells, and the time
        let track = Track::new(&flight, None, ColorBy::Signal);
        assert_eq!(
            track.offered,
            [
                ColorBy::Speed,
                ColorBy::Distance,
                ColorBy::Signal,
                ColorBy::Time
            ]
        );
        // By the link it has: the weakest in the last color, the red, as what to look at
        assert_eq!(track.range, Some((40.0, 100.0)));
        assert_eq!(track.color(100.0), RAMP[0]);
        assert_eq!(track.color(40.0), RAMP[RAMP.len() - 1]);
        // By the speed: the fastest
        let by_speed = Track::new(&flight, None, ColorBy::Speed);
        assert_eq!(by_speed.color(8.0), RAMP[RAMP.len() - 1]);
        // What the legend marks at the playhead: the value of the nearest point, none far
        // from them all
        assert_eq!(by_speed.at(1.2), Some(4.0));
        assert_eq!(by_speed.at(-0.4), Some(0.0));
        assert_eq!(by_speed.at(9.0), None);
        // By what it has none of: by the speed, until its ground comes
        let track = Track::new(&flight, None, ColorBy::Agl);
        assert_eq!(
            (track.color_by, track.drawn_by),
            (ColorBy::Agl, ColorBy::Speed)
        );
        assert_eq!(track.range, Some((0.0, 8.0)));
        // Once its ground came
        let track = Track::new(&flight, Some(&ground), ColorBy::Agl);
        assert!(track.offered.contains(&ColorBy::Agl));
        assert_eq!(track.range, Some((0.0, 30.0)));
        // Their names, as the settings keep them
        let names = ColorBy::ALL.map(|by| serde_json::to_value(by).unwrap());
        assert_eq!(names[2], "agl");
        assert_eq!(names[4], "battery");
    }

    #[test]
    fn the_legend_writes_a_value_in_the_units_shown() {
        assert_eq!(ColorBy::Height.text(72.4, Units::Metric), "72 m");
        assert_eq!(ColorBy::Height.text(72.4, Units::Imperial), "238 ft");
        assert_eq!(ColorBy::Speed.text(10.0, Units::MetricKmh), "36 km/h");
        assert_eq!(ColorBy::Distance.text(0.0, Units::Metric), "0 km");
        assert_eq!(ColorBy::Distance.text(3980.0, Units::Metric), "4.0 km");
        assert_eq!(ColorBy::Signal.text(86.0, Units::Metric), "86%");
        assert_eq!(ColorBy::Satellites.text(15.0, Units::Metric), "15");
        assert_eq!(ColorBy::Time.text(760.0, Units::Metric), "12:40");
    }

    #[test]
    fn smoothing_takes_the_noise_away_but_not_across_a_break() {
        // Along a parallel, back and forth across it at each frame, and a jump after a break
        let mut points: Vec<TrackPoint> = (0..100)
            .map(|i| TrackPoint {
                t: f64::from(i) * 0.1,
                lat: 45.0 + if i % 2 == 0 { 1e-5 } else { -1e-5 },
                lon: f64::from(i) * 1e-5 + if i >= 50 { 1.0 } else { 0.0 },
                height: if i % 2 == 0 { 11.0 } else { 9.0 },
                value: 0.0,
                breaks: i == 0 || i == 50,
            })
            .collect();
        smoothed(&mut points);
        for p in &points[10..40] {
            assert!((p.lat - 45.0).abs() < 1e-6, "{}", p.lat);
            assert!((p.height - 10.0).abs() < 0.1, "{}", p.height);
        }
        // Each side of the break keeps its place, and its ends stay where the aircraft was: a
        // mean would pull them back into their runs, by about half a second of flight
        assert!(points[49].lon < 0.1 && points[50].lon > 0.9);
        assert!((points[49].lon - 49e-5).abs() < 2e-7, "{}", points[49].lon);
        assert!((points[50].lon - (1.0 + 50e-5)).abs() < 2e-7);
        assert!(
            (points[49].height - 10.0).abs() < 1.0,
            "{}",
            points[49].height
        );
    }

    #[test]
    fn a_server_puts_the_tile_in_its_url() {
        let url = TileServer::esri_world_imagery().tile_url(7, 3, 5);
        assert!(url.ends_with("/tile/7/5/3?blankTile=false"), "{url}");
    }

    #[test]
    fn a_host_gives_its_own_servers() {
        let sources: MapSources = serde_json::from_str(
            r#"{"vector": null, "imagery": {"url": "https://tiles.example/{z}/{x}/{y}.jpg", "credit": "Example"}}"#,
        )
        .unwrap();
        assert_eq!(sources.vector, None);
        assert_eq!(sources.elevation, Some(TileServer::mapterhorn()));
        let imagery = sources.imagery.unwrap();
        assert_eq!(
            imagery,
            TileServer::new("https://tiles.example/{z}/{x}/{y}.jpg", "Example")
        );
        assert_eq!(imagery.tile_url(2, 1, 3), "https://tiles.example/2/1/3.jpg");
    }

    #[test]
    fn the_map_starts_in_2d_and_goes_to_3d() {
        let ctx = egui::Context::default();
        let mut view = MapView::new(&ctx, &MapSources::none());
        assert!(!view.three_d());
        view.set_three_d(true);
        assert!(view.three_d());
        view.set_imagery(Some(TileServer::new("https://t/{z}/{x}/{y}", "T")));
        assert_eq!(view.scene.imagery().map(|s| s.credit.as_str()), Some("T"));
    }
}
