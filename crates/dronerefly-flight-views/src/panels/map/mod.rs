//! The map: the flight's land in aerial imagery, the track colored by a channel, the home
//! point and the aircraft at the playhead, all drawn by the 3D scene.
//! In 2D, its camera looks straight down, north up; in 3D, it tilts and turns. A click on the
//! track moves the playhead.

use dronerefly_flight_display::track::Track;
pub use dronerefly_map::vector::schema::Schema;
pub use dronerefly_map::TileServer;
use dronerefly_model::Flight;
use dronerefly_session::{Call, Session};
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
pub use dronerefly_flight_display::map_value::MapValue;
pub use dronerefly_flight_display::track::ColorBy;
pub use maps::{MapChoices, Maps};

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

/// The color of a level of the track's gradient, from 0 to 1
fn ramp(level: f32) -> Color32 {
    let [r, g, b] = dronerefly_flight_display::track::ramp(level);
    Color32::from_rgb(r, g, b)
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
    let stale = !view
        .track
        .as_ref()
        .is_some_and(|track| track.is_of(flight, ground, view.color_by));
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
                color: track
                    .level(p.value)
                    .map_or(theme::ink_3(), ramp)
                    .to_srgba_unmultiplied(),
                breaks: p.breaks,
            })
            .collect()
    };
    let path_key = track.key();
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
    fn mapbox_satellite_takes_the_users_token() {
        let server = TileServer::mapbox_satellite("pk.abc");
        assert_eq!(
            server.tile_url(7, 3, 5),
            "https://api.mapbox.com/v4/mapbox.satellite/7/3/5@2x.jpg90?access_token=pk.abc"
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
