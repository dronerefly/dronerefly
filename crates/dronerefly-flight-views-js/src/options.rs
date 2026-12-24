//! The options of the views, as JavaScript writes them: read from the viewer, merged over the
//! current ones, checked, and written back. Apart from the browser, so that it is tested natively.
//! The views of text (the details, the events, the table) and the timeline aren't among them: a
//! host writes them in its own HTML, from the flight's data and the viewer's clock.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_flight_views::{
    Basemap, ColorBy, Lighting, MapCamera, MapChoices, MapControls, MapOverlays, MapValue,
    Projection, TrackShown,
};
use dronerefly_flight_views::{
    Chart, ChartOptions as Drawn, LineSpec, LineStyle, Tone, ValueRange, Zone,
};
use dronerefly_flight_views::{Pane, View};
use dronerefly_model::{Airframe, Angle};
use dronerefly_session::Channels;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// What a canvas shows, by the name JavaScript gives it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Map,
    Chart,
    States,
    Attitude,
    Sticks,
    Proximity,
}

impl Kind {
    const ALL: [(&'static str, Kind); 6] = [
        ("map", Kind::Map),
        ("chart", Kind::Chart),
        ("states", Kind::States),
        ("attitude", Kind::Attitude),
        ("sticks", Kind::Sticks),
        ("proximity", Kind::Proximity),
    ];

    pub fn from_name(name: &str) -> Option<Kind> {
        let mut all = Kind::ALL.into_iter();
        all.find(|(n, _)| *n == name).map(|(_, kind)| kind)
    }

    /// The options a view of this kind has before any is given
    pub fn defaults(self) -> Value {
        match self {
            Kind::Map => read_map(
                &MapOverlays::default(),
                &MapChoices::default(),
                Wheel::default(),
            ),
            Kind::Chart => to_json(&ChartOptions {
                preset: Some(Preset::Height),
                lines: None,
                range: None,
                zones: None,
                hidden: Vec::new(),
                legend: true,
                modes: true,
                wheel: Wheel::default(),
            }),
            Kind::States => to_json(&StatesOptions {
                wheel: Wheel::default(),
            }),
            _ => Value::Object(Map::new()),
        }
    }
}

fn to_json(options: &impl Serialize) -> Value {
    serde_json::to_value(options).unwrap_or_default()
}

/// Options given over a view's: merged, but a chart's preset and lines are two ways to say what it
/// draws, so that one given drops the other
pub fn over(kind: Kind, current: &Value, given: &Value) -> Result<Value, String> {
    let mut current = current.clone();
    if let (Kind::Chart, Value::Object(given), Value::Object(current)) = (kind, given, &mut current)
    {
        if let Some(key) = ["preset", "lines"]
            .into_iter()
            .find(|key| given.get(*key).is_some_and(Value::is_null))
        {
            return Err(format!(
                "a chart's {key} can't be null: give a preset or lines"
            ));
        }
        let has = |key: &str| given.contains_key(key);
        match (has("preset"), has("lines")) {
            (true, true) => return Err("a chart has a preset or lines, not both".to_owned()),
            (true, false) => {
                current.remove("lines");
            }
            (false, true) => {
                current.remove("preset");
            }
            (false, false) => {}
        }
    }
    Ok(merge(&current, given))
}

/// `given` over `current`: an object over an object is merged, a boolean over an object of
/// booleans sets them all, anything else replaces what was there
pub fn merge(current: &Value, given: &Value) -> Value {
    match (current, given) {
        (Value::Object(current), Value::Object(given)) => {
            let mut merged = current.clone();
            for (key, value) in given {
                let value = match current.get(key) {
                    Some(before) => merge(before, value),
                    None => value.clone(),
                };
                merged.insert(key.clone(), value);
            }
            Value::Object(merged)
        }
        (Value::Object(flags), Value::Bool(on)) if flags.values().all(Value::is_boolean) => {
            let all = flags.keys().map(|key| (key.clone(), Value::Bool(*on)));
            Value::Object(all.collect())
        }
        _ => given.clone(),
    }
}

/// What a flight and its ground can show: the kinds of views, the charts, and what can color a
/// map's track. A host's menus are made of them.
pub fn available(channels: &Channels) -> Value {
    let flight = Some(channels.flight);
    let charts: Vec<Preset> = Preset::ALL
        .iter()
        .copied()
        .filter(|preset| Pane::Chart(preset.chart()).has_data(flight))
        .collect();
    let views: Vec<&str> = Kind::ALL
        .into_iter()
        .filter(|(_, kind)| match kind {
            Kind::Chart => !charts.is_empty(),
            _ => Checked::None.pane(*kind).has_data(flight),
        })
        .map(|(name, _)| name)
        .collect();
    json!({ "views": views, "charts": charts, "colorBy": ColorBy::offered(channels) })
}

/// What the wheel does over a view that zooms with it: the map, the charts
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wheel {
    /// It zooms, and the page doesn't scroll over the view
    #[default]
    Always,
    /// It zooms with Ctrl or Cmd held, or a pinch; else the page scrolls
    Modifier,
    /// The page scrolls
    Never,
}

impl Wheel {
    /// Whether the view takes a turn of the wheel, with Ctrl or Cmd held or not; a pinch on a
    /// trackpad is a turn with Ctrl
    pub fn takes(self, held: bool) -> bool {
        match self {
            Wheel::Always => true,
            Wheel::Modifier => held,
            Wheel::Never => false,
        }
    }

    /// What the fingers do over the view: move it, or scroll the page for a view the wheel
    /// doesn't always zoom, a pinch still for the view
    pub fn touch_action(self) -> &'static str {
        match self {
            Wheel::Always => "none",
            Wheel::Modifier | Wheel::Never => "pan-x pan-y",
        }
    }
}

/// Options checked, ready to write into a view
pub enum Checked {
    Map(MapOverlays, MapChoices, Wheel),
    Chart(Chart, Drawn, Wheel),
    States(Wheel),
    Attitude(Option<Airframe>),
    None,
}

/// Checks options merged for a view of this kind: why not, for the host
pub fn check(kind: Kind, options: &Value) -> Result<Checked, String> {
    let error = |error: serde_json::Error| error.to_string();
    Ok(match kind {
        Kind::Map => {
            let map: MapOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let wheel = map.wheel;
            let (overlays, choices) = map.split();
            Checked::Map(overlays, choices, wheel)
        }
        Kind::Chart => {
            let chart: ChartOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let wheel = chart.wheel;
            let (pane, drawn) = chart.split()?;
            Checked::Chart(pane, drawn, wheel)
        }
        Kind::States => {
            let states: StatesOptions = serde_json::from_value(options.clone()).map_err(error)?;
            Checked::States(states.wheel)
        }
        Kind::Attitude => {
            let attitude: AttitudeOptions =
                serde_json::from_value(options.clone()).map_err(error)?;
            Checked::Attitude(attitude.airframe.map(Frame::airframe))
        }
        _ => {
            let none: NoOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let NoOptions {} = none;
            Checked::None
        }
    })
}

impl Checked {
    /// What the wheel does over the view
    pub fn wheel(&self) -> Wheel {
        match self {
            Checked::Map(.., wheel) | Checked::Chart(.., wheel) | Checked::States(wheel) => *wheel,
            Checked::Attitude(_) | Checked::None => Wheel::Never,
        }
    }

    /// The panel of the view
    pub fn pane(&self, kind: Kind) -> Pane {
        match (self, kind) {
            (Checked::Chart(chart, ..), _) => Pane::Chart(*chart),
            (_, Kind::Map) => Pane::Map,
            (_, Kind::States) => Pane::Chart(Chart::States),
            (_, Kind::Attitude) => Pane::Attitude,
            (_, Kind::Sticks) => Pane::Sticks,
            (_, Kind::Proximity) => Pane::Proximity,
            _ => Pane::Unknown,
        }
    }

    /// Writes into the view what it keeps; gives what its map keeps apart
    pub fn write(self, kind: Kind, view: &mut View) -> Option<MapChoices> {
        view.pane = self.pane(kind);
        match self {
            Checked::Map(overlays, choices, _) => {
                view.map = Some(overlays);
                return Some(choices);
            }
            Checked::Chart(_, drawn, _) => view.chart = Some(drawn),
            Checked::Attitude(airframe) => view.airframe = airframe,
            Checked::States(_) | Checked::None => {}
        }
        None
    }
}

/// The options of a view as they are now: those its map keeps apart, and what the wheel does,
/// which the page keeps, with them
pub fn read(kind: Kind, view: &View, choices: Option<&MapChoices>, wheel: Wheel) -> Value {
    match (kind, view.pane) {
        (Kind::Map, _) => {
            let overlays = view.map.unwrap_or_default();
            read_map(&overlays, &choices.cloned().unwrap_or_default(), wheel)
        }
        (Kind::Chart, Pane::Chart(chart)) => {
            let drawn = view.chart.clone().unwrap_or_default();
            to_json(&ChartOptions::of(chart, drawn, wheel))
        }
        (Kind::States, _) => to_json(&StatesOptions { wheel }),
        (Kind::Attitude, _) => to_json(&AttitudeOptions {
            airframe: view.airframe.map(Frame::of),
        }),
        (kind, _) => kind.defaults(),
    }
}

fn read_map(overlays: &MapOverlays, choices: &MapChoices, wheel: Wheel) -> Value {
    let controls = choices.controls;
    to_json(&MapOptions {
        three_d: overlays.three_d,
        camera: Camera::of(choices.camera),
        style: choices.basemap,
        projection: Flatness::of(choices.projection),
        lighting: choices.lighting,
        tilt: choices.tilt.map(f32::to_degrees),
        distance: choices.distance,
        padding: Padding::Edges(Edges::of(choices.padding)),
        track: Track::of(choices.track),
        color_by: overlays.colors,
        scene: MapScene {
            buildings: choices.buildings,
            windows: choices.windows,
            shadows: choices.shadows,
            trees: choices.trees,
            camera: overlays.camera,
            photos: overlays.photos,
            snapshots: overlays.snapshots,
            obstacles: overlays.obstacles,
            traffic: overlays.traffic,
        },
        hud: MapHud {
            status: overlays.status,
            battery: overlays.battery,
            telemetry: overlays.telemetry,
            attitude: overlays.attitude,
            gimbal: overlays.gimbal,
            sticks: overlays.sticks,
            legend: overlays.legend,
        },
        telemetry: choices
            .telemetry
            .iter()
            .map(|v| Telemetry::of(*v))
            .collect(),
        controls: Controls {
            zoom: controls.zoom,
            fit: controls.fit,
            camera: controls.camera,
            layers: controls.layers,
            dimension: controls.dimension,
            compass: controls.compass,
        },
        wheel,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoOptions {}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MapOptions {
    three_d: bool,
    camera: Camera,
    style: Basemap,
    projection: Flatness,
    lighting: Lighting,
    /// The camera's tilt in 3D, in degrees down from the horizon; null for the fitted one
    tilt: Option<f32>,
    /// How far the follow camera stays from the aircraft, in meters; null for the default
    distance: Option<f32>,
    /// What the page covers of the map, in CSS pixels: the aircraft shows in the rest
    padding: Padding,
    track: Track,
    color_by: ColorBy,
    scene: MapScene,
    hud: MapHud,
    telemetry: Vec<Telemetry>,
    controls: Controls,
    wheel: Wheel,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Controls {
    zoom: bool,
    fit: bool,
    camera: bool,
    layers: bool,
    dimension: bool,
    compass: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatesOptions {
    wheel: Wheel,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AttitudeOptions {
    /// The shape to draw the aircraft in, rather than the log's: none for the log's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    airframe: Option<Frame>,
}

/// An airframe, as JavaScript names it
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Frame {
    Quad,
    Hexa,
    Octo,
    OctoQuad,
    Wing,
}

impl Frame {
    fn airframe(self) -> Airframe {
        match self {
            Frame::Quad => Airframe::Quad,
            Frame::Hexa => Airframe::Hexa,
            Frame::Octo => Airframe::Octo,
            Frame::OctoQuad => Airframe::OctoQuad,
            Frame::Wing => Airframe::Wing,
        }
    }

    fn of(airframe: Airframe) -> Self {
        match airframe {
            Airframe::Hexa => Frame::Hexa,
            Airframe::Octo => Frame::Octo,
            Airframe::OctoQuad => Frame::OctoQuad,
            Airframe::Wing => Frame::Wing,
            // The shapes without a drawing of their own are a quad's
            _ => Frame::Quad,
        }
    }
}

impl MapOptions {
    fn split(self) -> (MapOverlays, MapChoices) {
        let overlays = MapOverlays {
            three_d: self.three_d,
            colors: self.color_by,
            legend: self.hud.legend,
            status: self.hud.status,
            telemetry: self.hud.telemetry,
            attitude: self.hud.attitude,
            battery: self.hud.battery,
            obstacles: self.scene.obstacles,
            gimbal: self.hud.gimbal,
            traffic: self.scene.traffic,
            sticks: self.hud.sticks,
            camera: self.scene.camera,
            photos: self.scene.photos,
            snapshots: self.scene.snapshots,
        };
        let choices = MapChoices {
            camera: self.camera.camera(),
            buildings: self.scene.buildings,
            windows: self.scene.windows,
            shadows: self.scene.shadows,
            trees: self.scene.trees,
            basemap: self.style,
            projection: self.projection.projection(),
            lighting: self.lighting,
            tilt: self.tilt.map(f32::to_radians),
            distance: self.distance,
            padding: self.padding.edges(),
            telemetry: self.telemetry.iter().map(|value| value.value()).collect(),
            track: self.track.shown(),
            controls: MapControls {
                zoom: self.controls.zoom,
                fit: self.controls.fit,
                camera: self.controls.camera,
                layers: self.controls.layers,
                dimension: self.controls.dimension,
                compass: self.controls.compass,
            },
        };
        (overlays, choices)
    }
}

/// The same on every edge, or each its own
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Padding {
    All(f32),
    Edges(Edges),
}

/// An edge left out covers nothing
#[derive(Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Edges {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
}

impl Edges {
    fn of([top, right, bottom, left]: [f32; 4]) -> Edges {
        Edges {
            top,
            right,
            bottom,
            left,
        }
    }
}

impl Padding {
    fn edges(&self) -> [f32; 4] {
        match self {
            Padding::All(all) => [*all; 4],
            Padding::Edges(edges) => [edges.top, edges.right, edges.bottom, edges.left],
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapScene {
    buildings: bool,
    windows: bool,
    shadows: bool,
    trees: bool,
    camera: bool,
    photos: bool,
    snapshots: bool,
    obstacles: bool,
    traffic: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapHud {
    status: bool,
    battery: bool,
    telemetry: bool,
    attitude: bool,
    gimbal: bool,
    sticks: bool,
    legend: bool,
}

/// Pairs of a name of JavaScript and a value of the viewer, both ways
macro_rules! names {
    ($name:ident, $of:ty, $to:ident, { $($js:literal => $variant:ident = $value:expr),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        enum $name {
            $(#[serde(rename = $js)] $variant,)*
        }

        impl $name {
            #[allow(dead_code)]
            const ALL: &'static [$name] = &[$($name::$variant,)*];

            fn of(value: $of) -> Self {
                $(if value == $value { return $name::$variant; })*
                unreachable!("every value has its name")
            }

            fn $to(self) -> $of {
                match self {
                    $($name::$variant => $value,)*
                }
            }
        }
    };
}

names!(Camera, MapCamera, camera, {
    "free" => Free = MapCamera::Free,
    "follow" => Follow = MapCamera::Follow,
    "fpv" => Fpv = MapCamera::Fpv,
    "pilot" => Pilot = MapCamera::Pilot,
});

names!(Flatness, Projection, projection, {
    "globe" => Globe = Projection::Globe,
    "flat" => Flat = Projection::Mercator,
});

names!(Track, TrackShown, shown, {
    "full" => Full = TrackShown::Full,
    "flown" => Flown = TrackShown::Flown,
    "trail" => Trail = TrackShown::Trail,
    "none" => None = TrackShown::None,
});

names!(Telemetry, MapValue, value, {
    "height" => Height = MapValue::Height,
    "distance" => Distance = MapValue::Dist,
    "verticalSpeed" => VerticalSpeed = MapValue::VSpeed,
    "horizontalSpeed" => HorizontalSpeed = MapValue::HSpeed,
    "vps" => Vps = MapValue::Vps,
    "agl" => Agl = MapValue::Agl,
    "altitude" => Altitude = MapValue::Altitude,
    "flown" => Flown = MapValue::Flown,
    "speed" => Speed = MapValue::Speed,
    "heading" => Heading = MapValue::Heading,
    "wind" => Wind = MapValue::Wind,
    "voltage" => Voltage = MapValue::Voltage,
});

names!(Preset, Chart, chart, {
    "height" => Height = Chart::Height,
    "speed" => Speed = Chart::Speed,
    "distance" => Distance = Chart::DistanceToHome,
    "battery" => Battery = Chart::Battery,
    "flightTime" => FlightTime = Chart::FlightTime,
    "voltage" => Voltage = Chart::Voltage,
    "current" => Current = Chart::Current,
    "temperature" => Temperature = Chart::Temperature,
    "cells" => Cells = Chart::Cells(1),
    "cellImbalance" => CellImbalance = Chart::CellImbalance,
    "attitude" => Attitude = Chart::Attitude,
    "gimbal" => Gimbal = Chart::Gimbal,
    "sticks" => Sticks = Chart::Sticks,
    "yawResponse" => YawResponse = Chart::YawResponse,
    "signal" => Signal = Chart::Signal,
    "gps" => Gps = Chart::Gps,
    "gpsAccuracy" => GpsAccuracy = Chart::GpsAccuracy,
    "gpsJamming" => GpsJamming = Chart::GpsJamming,
    "positionError" => PositionError = Chart::PositionError,
    "rtk" => Rtk = Chart::Rtk,
    "obstacles" => Obstacles = Chart::Obstacles,
    "attitudeTrackingRoll" => AttitudeTrackingRoll = Chart::AttitudeTracking(Angle::Roll),
    "attitudeTrackingPitch" => AttitudeTrackingPitch = Chart::AttitudeTracking(Angle::Pitch),
    "attitudeTrackingYaw" => AttitudeTrackingYaw = Chart::AttitudeTracking(Angle::Yaw),
    "trackingRoll" => TrackingRoll = Chart::Tracking(Angle::Roll),
    "trackingPitch" => TrackingPitch = Chart::Tracking(Angle::Pitch),
    "trackingYaw" => TrackingYaw = Chart::Tracking(Angle::Yaw),
    "pidRoll" => PidRoll = Chart::Pid(Angle::Roll),
    "pidPitch" => PidPitch = Chart::Pid(Angle::Pitch),
    "pidYaw" => PidYaw = Chart::Pid(Angle::Yaw),
    "filteringRoll" => FilteringRoll = Chart::Filtering(Angle::Roll),
    "filteringPitch" => FilteringPitch = Chart::Filtering(Angle::Pitch),
    "filteringYaw" => FilteringYaw = Chart::Filtering(Angle::Yaw),
    "dTerm" => DTerm = Chart::DTerm,
    "vibrationLevel" => VibrationLevel = Chart::VibrationLevel,
    "vibration" => Vibration = Chart::Vibration,
    "ekfTests" => EkfTests = Chart::EkfTests,
    "compass" => Compass = Chart::Compass,
    "motors" => Motors = Chart::Motors,
    "motorSpeed" => MotorSpeed = Chart::MotorSpeed,
});

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChartOptions {
    /// What the chart draws: a preset, or lines
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines: Option<Vec<GivenLine>>,
    range: Option<GivenRange>,
    zones: Option<Vec<GivenZone>>,
    hidden: Vec<String>,
    legend: bool,
    modes: bool,
    wheel: Wheel,
}

/// A line: its channel alone, or with how it is drawn
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum GivenLine {
    Channel(String),
    Drawn(LineObject),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LineObject {
    channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style: Option<LineStyle>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GivenZone {
    from: f64,
    to: f64,
    tone: Tone,
}

impl ChartOptions {
    /// The chart, and what its view draws: why not, for the host
    fn split(self) -> Result<(Chart, Drawn), String> {
        let lines: Option<Vec<LineSpec>> = self
            .lines
            .map(|lines| lines.into_iter().map(GivenLine::spec).collect())
            .transpose()?;
        let chart = match (self.preset, &lines) {
            (Some(_), Some(_)) => return Err("a chart has a preset or lines, not both".to_owned()),
            (Some(preset), None) => preset.chart(),
            (None, Some(lines)) if !lines.is_empty() => Chart::Lines,
            (None, Some(_)) => return Err("a chart's lines can't be none".to_owned()),
            (None, None) => return Err("a chart has a preset or lines".to_owned()),
        };
        let range = self.range.map(|range| ValueRange {
            min: range.min,
            max: range.max,
        });
        if let Some(ValueRange {
            min: Some(min),
            max: Some(max),
        }) = range
        {
            if min >= max {
                return Err(format!("the range's min {min} isn't under its max {max}"));
            }
        }
        let zones = self.zones.map(|zones| {
            zones
                .into_iter()
                .map(|zone| Zone {
                    from: zone.from,
                    to: zone.to,
                    tone: zone.tone,
                })
                .collect::<Vec<_>>()
        });
        if let Some(zone) = zones.iter().flatten().find(|zone| zone.from >= zone.to) {
            let (from, to) = (zone.from, zone.to);
            return Err(format!("a zone's from {from} isn't under its to {to}"));
        }
        let drawn = Drawn {
            hidden: self.hidden.into_iter().collect(),
            lines,
            range,
            zones,
            legend: self.legend,
            modes: self.modes,
        };
        Ok((chart, drawn))
    }

    /// As JavaScript reads them
    fn of(chart: Chart, drawn: Drawn, wheel: Wheel) -> Self {
        ChartOptions {
            preset: (chart != Chart::Lines).then(|| Preset::of(chart)),
            lines: drawn
                .lines
                .filter(|_| chart == Chart::Lines)
                .map(|lines| lines.into_iter().map(GivenLine::of).collect()),
            range: drawn.range.map(|range| GivenRange {
                min: range.min,
                max: range.max,
            }),
            zones: drawn.zones.map(|zones| {
                zones
                    .into_iter()
                    .map(|zone| GivenZone {
                        from: zone.from,
                        to: zone.to,
                        tone: zone.tone,
                    })
                    .collect()
            }),
            hidden: drawn.hidden.into_iter().collect(),
            legend: drawn.legend,
            modes: drawn.modes,
            wheel,
        }
    }
}

impl GivenLine {
    fn spec(self) -> Result<LineSpec, String> {
        Ok(match self {
            GivenLine::Channel(channel) => LineSpec {
                channel,
                label: None,
                color: None,
                style: LineStyle::Solid,
            },
            GivenLine::Drawn(line) => LineSpec {
                color: line.color.as_deref().map(color).transpose()?,
                channel: line.channel,
                label: line.label,
                style: line.style.unwrap_or_default(),
            },
        })
    }

    /// The channel alone when nothing else was given
    fn of(spec: LineSpec) -> Self {
        let plain = spec.label.is_none() && spec.color.is_none() && spec.style == LineStyle::Solid;
        if plain {
            return GivenLine::Channel(spec.channel);
        }
        GivenLine::Drawn(LineObject {
            channel: spec.channel,
            label: spec.label,
            color: spec.color.map(|[r, g, b, a]| {
                if a == 255 {
                    format!("#{r:02x}{g:02x}{b:02x}")
                } else {
                    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
                }
            }),
            style: (spec.style != LineStyle::Solid).then_some(spec.style),
        })
    }
}

/// A color as CSS writes it in hexadecimal: `#rgb`, `#rrggbb` or `#rrggbbaa`
fn color(text: &str) -> Result<[u8; 4], String> {
    let wrong = || format!("the color {text} isn't #rgb, #rrggbb or #rrggbbaa");
    let digits = text.strip_prefix('#').ok_or_else(wrong)?;
    let values: Vec<u8> = digits
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()
        .ok_or_else(wrong)?;
    let pair = |i: usize| values[i] * 16 + values[i + 1];
    match values.len() {
        3 => Ok([values[0] * 17, values[1] * 17, values[2] * 17, 255]),
        6 => Ok([pair(0), pair(2), pair(4), 255]),
        8 => Ok([pair(0), pair(2), pair(4), pair(6)]),
        _ => Err(wrong()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Options given over the defaults, written into a view, and read back
    fn round_trip(kind: Kind, given: Value) -> Result<(Value, View), String> {
        let merged = over(kind, &kind.defaults(), &given)?;
        let checked = check(kind, &merged)?;
        let wheel = checked.wheel();
        let mut view = View::new(checked.pane(kind));
        let choices = checked.write(kind, &mut view);
        Ok((read(kind, &view, choices.as_ref(), wheel), view))
    }

    #[test]
    fn a_map_s_padding_is_one_for_every_edge_or_its_edges() {
        let (read, _) = round_trip(Kind::Map, json!({ "padding": 24 })).unwrap();
        assert_eq!(
            read["padding"],
            json!({ "top": 24.0, "right": 24.0, "bottom": 24.0, "left": 24.0 })
        );
        assert!(round_trip(Kind::Map, json!({ "padding": { "middle": 3 } })).is_err());
        assert!(round_trip(Kind::Map, json!({ "padding": "wide" })).is_err());
    }

    #[test]
    fn a_map_reads_back_what_it_was_given() {
        let given = json!({
            "threeD": true,
            "camera": "fpv",
            "projection": "flat",
            "lighting": "dusk",
            "tilt": 12,
            "distance": 60,
            "padding": { "left": 400, "bottom": 120 },
            "hud": { "legend": false },
            "scene": false,
            "telemetry": ["wind", "height"],
            "colorBy": "battery",
            "track": "trail",
            "controls": { "layers": false },
            "wheel": "modifier",
        });
        let (read, view) = round_trip(Kind::Map, given).unwrap();
        assert_eq!(read["colorBy"], "battery");
        assert_eq!(read["track"], "trail");
        assert_eq!(read["wheel"], "modifier");
        assert_eq!(read["controls"]["layers"], false);
        assert_eq!(read["controls"]["zoom"], true);
        assert_eq!(read["threeD"], true);
        assert_eq!(read["camera"], "fpv");
        assert_eq!(read["projection"], "flat");
        assert_eq!(read["lighting"], "dusk");
        assert!((read["tilt"].as_f64().unwrap() - 12.0).abs() < 1e-4);
        assert_eq!(read["distance"], 60.0);
        assert_eq!(
            read["padding"],
            json!({ "top": 0.0, "right": 0.0, "bottom": 120.0, "left": 400.0 })
        );
        assert_eq!(read["style"], "satellite");
        assert_eq!(read["hud"]["legend"], false);
        assert_eq!(read["hud"]["status"], true);
        assert_eq!(
            read["scene"],
            json!({
                "buildings": false, "windows": false, "shadows": false, "trees": false, "camera": false, "photos": false, "snapshots": false, "obstacles": false, "traffic": false
            })
        );
        assert_eq!(read["telemetry"], json!(["wind", "height"]));
        assert!(!view.map.unwrap().legend);
    }

    #[test]
    fn an_attitude_draws_the_airframe_it_is_given() {
        let (read, view) = round_trip(Kind::Attitude, json!({ "airframe": "octoQuad" })).unwrap();
        assert_eq!(view.airframe, Some(dronerefly_model::Airframe::OctoQuad));
        assert_eq!(read, json!({ "airframe": "octoQuad" }));
        // null is the log's again
        let (read, view) = round_trip(Kind::Attitude, json!({ "airframe": null })).unwrap();
        assert_eq!(view.airframe, None);
        assert_eq!(read, json!({}));
        assert!(round_trip(Kind::Attitude, json!({ "airframe": "tricopter" })).is_err());
        assert!(round_trip(Kind::Attitude, json!({ "frame": "hexa" })).is_err());
    }

    #[test]
    fn the_defaults_read_back_as_they_are() {
        for name in ["map", "chart", "states", "attitude", "sticks", "proximity"] {
            let kind = Kind::from_name(name).unwrap();
            let (read, _) = round_trip(kind, json!({})).unwrap();
            assert_eq!(read, kind.defaults(), "{name}");
        }
    }

    #[test]
    fn a_flight_offers_what_it_has_values_for() {
        use dronerefly_model::{Channel, Flight, FlightData, FrameData, LogMeta, Values};

        let flight = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: [
                    (Channel::HeightAboveTakeoff, Values::F32(vec![0.0, 10.0])),
                    (Channel::Latitude, Values::F64(vec![48.0, 48.001])),
                    (Channel::Longitude, Values::F64(vec![2.0, 2.0])),
                ]
                .into(),
                ..FrameData::default()
            },
        ));
        let available = available(&Channels {
            flight: &flight,
            ground: None,
        });
        let has = |list: &str, name: &str| {
            let list = available[list].as_array().unwrap();
            list.iter().any(|value| value == name)
        };
        assert!(has("views", "map") && has("views", "chart"));
        // Without positions, no map
        let height = Flight::new(FlightData::from_frames(
            LogMeta::default(),
            FrameData {
                t: vec![0.0, 1.0],
                series: [(Channel::HeightAboveTakeoff, Values::F32(vec![0.0, 10.0]))].into(),
                ..FrameData::default()
            },
        ));
        let without = super::available(&Channels {
            flight: &height,
            ground: None,
        });
        assert!(!without["views"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "map"));
        assert!(!has("views", "proximity") && !has("views", "sticks"));
        assert!(has("charts", "height") && !has("charts", "rtk"));
        assert!(has("colorBy", "height") && has("colorBy", "time"));
        assert!(!has("colorBy", "agl") && !has("colorBy", "battery"));
    }

    #[test]
    fn a_preset_is_the_chart_of_the_app() {
        let (read, view) = round_trip(
            Kind::Chart,
            json!({ "preset": "cellImbalance", "hidden": ["a"] }),
        )
        .unwrap();
        assert_eq!(view.pane, Pane::Chart(Chart::CellImbalance));
        let expected = json!({
            "preset": "cellImbalance",
            "range": null,
            "zones": null,
            "hidden": ["a"],
            "legend": true,
            "modes": true,
            "wheel": "always",
        });
        assert_eq!(read, expected);
    }

    #[test]
    fn a_chart_of_lines_reads_back_as_given() {
        let given = json!({
            "lines": [
                "height_above_takeoff",
                { "channel": "battery_charge_level", "color": "#FB0", "style": "area" },
                { "channel": "horizontal_speed", "label": "Speed", "color": "#11223380" },
            ],
            "range": { "max": 120 },
            "zones": [{ "from": 100, "to": 120, "tone": "danger" }],
            "legend": false,
            "modes": false,
        });
        let (read, view) = round_trip(Kind::Chart, given).unwrap();
        assert_eq!(view.pane, Pane::Chart(Chart::Lines));
        let lines = view.chart.as_ref().unwrap().lines.as_ref().unwrap();
        assert_eq!(lines[1].color, Some([0xff, 0xbb, 0x00, 255]));
        assert_eq!(lines[1].style, LineStyle::Area);
        assert!(read.get("preset").is_none());
        assert_eq!(
            read["lines"],
            json!([
                "height_above_takeoff",
                { "channel": "battery_charge_level", "color": "#ffbb00", "style": "area" },
                { "channel": "horizontal_speed", "label": "Speed", "color": "#11223380" },
            ])
        );
        assert_eq!(read["range"], json!({ "max": 120.0 }));
        assert_eq!(
            read["zones"],
            json!([{ "from": 100.0, "to": 120.0, "tone": "danger" }])
        );
        assert_eq!(read["legend"], json!(false));
        assert_eq!(read["modes"], json!(false));
        // A preset whose scale the host sets
        let (read, view) = round_trip(
            Kind::Chart,
            json!({ "preset": "speed", "range": { "max": 20 } }),
        )
        .unwrap();
        assert_eq!(view.pane, Pane::Chart(Chart::Speed));
        assert_eq!(read["range"], json!({ "max": 20.0 }));
    }

    #[test]
    fn a_preset_or_lines_given_drops_the_other() {
        let lines = over(
            Kind::Chart,
            &Kind::Chart.defaults(),
            &json!({ "lines": ["a"] }),
        )
        .unwrap();
        assert!(lines.get("preset").is_none() && lines["lines"] == json!(["a"]));
        let preset = over(Kind::Chart, &lines, &json!({ "preset": "gps" })).unwrap();
        assert!(preset.get("lines").is_none() && preset["preset"] == json!("gps"));
        // What else they had stays
        let legend = over(Kind::Chart, &lines, &json!({ "legend": false })).unwrap();
        assert_eq!(legend["lines"], json!(["a"]));
    }

    #[test]
    fn lines_ranges_and_zones_that_cant_be_drawn_are_refused() {
        let refused = |given: Value| round_trip(Kind::Chart, given).is_err();
        assert!(refused(json!({ "lines": [] })));
        assert!(refused(json!({ "preset": "speed", "lines": ["a"] })));
        assert!(refused(
            json!({ "lines": [{ "channel": "a", "color": "red" }] })
        ));
        assert!(refused(
            json!({ "lines": [{ "channel": "a", "color": "#12345" }] })
        ));
        assert!(refused(
            json!({ "lines": [{ "channel": "a", "width": 2 }] })
        ));
        assert!(refused(
            json!({ "lines": [{ "channel": "a", "style": "dashed" }] })
        ));
        assert!(refused(json!({ "range": { "min": 5, "max": 1 } })));
        assert!(refused(json!({ "range": { "low": 5 } })));
        assert!(refused(
            json!({ "zones": [{ "from": 3, "to": 1, "tone": "danger" }] })
        ));
        assert!(refused(
            json!({ "zones": [{ "from": 1, "to": 3, "tone": "red" }] })
        ));
    }

    #[test]
    fn what_isnt_an_option_is_refused() {
        assert!(round_trip(Kind::Map, json!({ "camera": "drone" })).is_err());
        assert!(round_trip(Kind::Map, json!({ "colors": "speed" })).is_err());
        assert!(round_trip(Kind::Map, json!({ "wheel": "sometimes" })).is_err());
        assert!(round_trip(Kind::Attitude, json!({ "wheel": "never" })).is_err());
        let (read, _) = round_trip(Kind::States, json!({ "wheel": "never" })).unwrap();
        assert_eq!(read, json!({ "wheel": "never" }));
        assert!(round_trip(Kind::Map, json!({ "hud": { "clock": true } })).is_err());
        assert!(round_trip(Kind::Attitude, json!({ "limit": 3 })).is_err());
        // The views of text are the host's, from the flight's data
        let text = ["details", "events", "frames", "timeline"];
        assert!(text.iter().all(|name| Kind::from_name(name).is_none()));
        assert!(round_trip(Kind::Chart, json!({ "preset": null })).is_err());
        assert!(round_trip(Kind::Chart, json!({ "lines": null })).is_err());
        assert!(round_trip(Kind::Chart, json!({ "preset": "chart" })).is_err());
    }

    #[test]
    fn the_wheel_zooms_as_the_host_says() {
        assert!(Wheel::Always.takes(false) && Wheel::Always.takes(true));
        assert!(!Wheel::Modifier.takes(false) && Wheel::Modifier.takes(true));
        assert!(!Wheel::Never.takes(true));
        // A finger scrolls the page over a view the wheel doesn't always zoom
        assert_eq!(Wheel::Always.touch_action(), "none");
        assert_eq!(Wheel::Modifier.touch_action(), "pan-x pan-y");
    }

    #[test]
    fn objects_merge_and_lists_are_replaced() {
        let current = json!({ "a": { "x": true, "y": true }, "list": [1, 2], "n": 1 });
        let merged = merge(&current, &json!({ "a": { "y": false }, "list": [3] }));
        assert_eq!(
            merged,
            json!({ "a": { "x": true, "y": false }, "list": [3], "n": 1 })
        );
        let all = merge(&current, &json!({ "a": false }));
        assert_eq!(all["a"], json!({ "x": false, "y": false }));
    }
}
