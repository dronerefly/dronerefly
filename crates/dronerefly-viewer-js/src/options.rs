//! The options of the views, as JavaScript writes them: read from the viewer, merged over the
//! current ones, checked, and written back. Apart from the browser, so that it is tested natively.
//! The views of text (the details, the events, the table) and the timeline aren't among them: a
//! host writes them in its own HTML, from the flight's data and the viewer's clock.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_session::Channels;
use dronerefly_viewer::panels::charts::{Chart, ChartOptions as Hidden};
use dronerefly_viewer::panels::map::{
    Basemap, ColorBy, MapCamera, MapChoices, MapOverlays, MapValue, Projection,
};
use dronerefly_viewer::panels::{Pane, View};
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
            Kind::Map => read_map(&MapOverlays::default(), &MapChoices::default()),
            Kind::Chart => to_json(&ChartOptions {
                preset: Preset::Height,
                hidden: Vec::new(),
            }),
            _ => Value::Object(Map::new()),
        }
    }
}

fn to_json(options: &impl Serialize) -> Value {
    serde_json::to_value(options).unwrap_or_default()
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

/// Options checked, ready to write into a view
pub enum Checked {
    Map(MapOverlays, MapChoices),
    Chart(Chart, Hidden),
    None,
}

/// Checks options merged for a view of this kind: why not, for the host
pub fn check(kind: Kind, options: &Value) -> Result<Checked, String> {
    let error = |error: serde_json::Error| error.to_string();
    Ok(match kind {
        Kind::Map => {
            let map: MapOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let (overlays, choices) = map.split();
            Checked::Map(overlays, choices)
        }
        Kind::Chart => {
            let chart: ChartOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let hidden = Hidden {
                hidden: chart.hidden.into_iter().collect(),
            };
            Checked::Chart(chart.preset.chart(), hidden)
        }
        _ => {
            let none: NoOptions = serde_json::from_value(options.clone()).map_err(error)?;
            let NoOptions {} = none;
            Checked::None
        }
    })
}

impl Checked {
    /// The panel of the view
    pub fn pane(&self, kind: Kind) -> Pane {
        match (self, kind) {
            (Checked::Chart(chart, _), _) => Pane::Chart(*chart),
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
            Checked::Map(overlays, choices) => {
                view.map = Some(overlays);
                return Some(choices);
            }
            Checked::Chart(_, hidden) => view.chart = Some(hidden),
            Checked::None => {}
        }
        None
    }
}

/// The options of a view as they are now: those its map keeps apart with them
pub fn read(kind: Kind, view: &View, choices: Option<&MapChoices>) -> Value {
    match (kind, view.pane) {
        (Kind::Map, _) => {
            let overlays = view.map.unwrap_or_default();
            read_map(&overlays, &choices.cloned().unwrap_or_default())
        }
        (Kind::Chart, Pane::Chart(chart)) => to_json(&ChartOptions {
            preset: Preset::of(chart),
            hidden: view
                .chart
                .as_ref()
                .map_or_else(Vec::new, |options| options.hidden.iter().cloned().collect()),
        }),
        (kind, _) => kind.defaults(),
    }
}

fn read_map(overlays: &MapOverlays, choices: &MapChoices) -> Value {
    to_json(&MapOptions {
        three_d: overlays.three_d,
        camera: Camera::of(choices.camera),
        style: choices.basemap,
        projection: Flatness::of(choices.projection),
        color_by: overlays.colors,
        scene: MapScene {
            buildings: choices.buildings,
            camera: overlays.camera,
            photos: overlays.photos,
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
    color_by: ColorBy,
    scene: MapScene,
    hud: MapHud,
    telemetry: Vec<Telemetry>,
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
        };
        let choices = MapChoices {
            camera: self.camera.camera(),
            buildings: self.scene.buildings,
            basemap: self.style,
            projection: self.projection.projection(),
            telemetry: self.telemetry.iter().map(|value| value.value()).collect(),
        };
        (overlays, choices)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapScene {
    buildings: bool,
    camera: bool,
    photos: bool,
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
    "rtk" => Rtk = Chart::Rtk,
    "obstacles" => Obstacles = Chart::Obstacles,
});

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChartOptions {
    preset: Preset,
    hidden: Vec<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Options given over the defaults, written into a view, and read back
    fn round_trip(kind: Kind, given: Value) -> Result<(Value, View), String> {
        let merged = merge(&kind.defaults(), &given);
        let checked = check(kind, &merged)?;
        let mut view = View::new(checked.pane(kind));
        let choices = checked.write(kind, &mut view);
        Ok((read(kind, &view, choices.as_ref()), view))
    }

    #[test]
    fn a_map_reads_back_what_it_was_given() {
        let given = json!({
            "threeD": true,
            "camera": "fpv",
            "projection": "flat",
            "hud": { "legend": false },
            "scene": false,
            "telemetry": ["wind", "height"],
            "colorBy": "battery",
        });
        let (read, view) = round_trip(Kind::Map, given).unwrap();
        assert_eq!(read["colorBy"], "battery");
        assert_eq!(read["threeD"], true);
        assert_eq!(read["camera"], "fpv");
        assert_eq!(read["projection"], "flat");
        assert_eq!(read["style"], "satellite");
        assert_eq!(read["hud"]["legend"], false);
        assert_eq!(read["hud"]["status"], true);
        assert_eq!(
            read["scene"],
            json!({
                "buildings": false, "camera": false, "photos": false, "obstacles": false, "traffic": false
            })
        );
        assert_eq!(read["telemetry"], json!(["wind", "height"]));
        assert!(!view.map.unwrap().legend);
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
        use dronerefly_model::{Channel, FlightData, FlightLog, Series, Timeline};

        let flight = FlightLog::new(FlightData {
            timeline: Timeline::new(None, vec![0.0, 1.0]),
            series: [(Channel::HeightAboveTakeoff, Series::F32(vec![0.0, 10.0]))].into(),
            ..FlightData::default()
        });
        let available = available(&Channels {
            flight: &flight,
            ground: None,
        });
        let has = |list: &str, name: &str| {
            let list = available[list].as_array().unwrap();
            list.iter().any(|value| value == name)
        };
        assert!(has("views", "map") && has("views", "chart"));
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
        assert_eq!(read, json!({ "preset": "cellImbalance", "hidden": ["a"] }));
    }

    #[test]
    fn what_isnt_an_option_is_refused() {
        assert!(round_trip(Kind::Map, json!({ "camera": "drone" })).is_err());
        assert!(round_trip(Kind::Map, json!({ "colors": "speed" })).is_err());
        assert!(round_trip(Kind::Map, json!({ "hud": { "clock": true } })).is_err());
        assert!(round_trip(Kind::Attitude, json!({ "limit": 3 })).is_err());
        // The views of text are the host's, from the flight's data
        let text = ["details", "events", "frames", "timeline"];
        assert!(text.iter().all(|name| Kind::from_name(name).is_none()));
        assert!(round_trip(Kind::Chart, json!({ "preset": null })).is_err());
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
