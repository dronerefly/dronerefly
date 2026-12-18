//! The options of the views, as JavaScript writes them: read from the player, merged over the
//! current ones, checked, and written back. Apart from the browser, so that it is tested natively.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::collections::BTreeMap;

use dronerefly_player::panels::charts::{Chart, ChartOptions as Hidden};
use dronerefly_player::panels::frames::FramesOptions as Columns;
use dronerefly_player::panels::map::{
    Basemap, ColorBy, MapCamera, MapChoices, MapOverlays, MapValue, Projection,
};
use dronerefly_player::panels::{Pane, View};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a canvas shows, by the name JavaScript gives it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Map,
    Chart,
    States,
    Timeline,
    Attitude,
    Sticks,
    Proximity,
    Events,
    Details,
    Frames,
}

impl Kind {
    pub fn from_name(name: &str) -> Option<Kind> {
        Some(match name {
            "map" => Kind::Map,
            "chart" => Kind::Chart,
            "states" => Kind::States,
            "timeline" => Kind::Timeline,
            "attitude" => Kind::Attitude,
            "sticks" => Kind::Sticks,
            "proximity" => Kind::Proximity,
            "events" => Kind::Events,
            "details" => Kind::Details,
            "frames" => Kind::Frames,
            _ => return None,
        })
    }

    /// The options a view of this kind has before any is given
    pub fn defaults(self) -> Value {
        match self {
            Kind::Map => read_map(&MapOverlays::default(), &MapChoices::default()),
            Kind::Chart => json(&ChartOptions {
                preset: Preset::Height,
                hidden: Vec::new(),
            }),
            Kind::Details => json(&DetailsOptions { part: Part::All }),
            Kind::Frames => json(&FramesOptions {
                columns: None,
                widths: BTreeMap::new(),
            }),
            _ => Value::Object(Map::new()),
        }
    }
}

fn json(options: &impl Serialize) -> Value {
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

/// Options checked, ready to write into a view
pub enum Checked {
    Map(MapOverlays, MapChoices),
    Chart(Chart, Hidden),
    Details(Pane),
    Frames(Columns),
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
        Kind::Details => {
            let details: DetailsOptions = serde_json::from_value(options.clone()).map_err(error)?;
            Checked::Details(match details.part {
                Part::All => Pane::Details,
                Part::Batteries => Pane::BatteryDetails,
            })
        }
        Kind::Frames => {
            let frames: FramesOptions = serde_json::from_value(options.clone()).map_err(error)?;
            Checked::Frames(Columns {
                columns: frames.columns,
                widths: frames.widths,
            })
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
            (Checked::Details(pane), _) => *pane,
            (_, Kind::Map) => Pane::Map,
            (_, Kind::States) => Pane::Chart(Chart::States),
            (_, Kind::Attitude) => Pane::Attitude,
            (_, Kind::Sticks) => Pane::Sticks,
            (_, Kind::Proximity) => Pane::Proximity,
            (_, Kind::Events) => Pane::Events,
            (_, Kind::Frames) => Pane::Frames,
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
            Checked::Frames(columns) => view.frames = Some(columns),
            Checked::Details(_) | Checked::None => {}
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
        (Kind::Chart, Pane::Chart(chart)) => json(&ChartOptions {
            preset: Preset::of(chart),
            hidden: view
                .chart
                .as_ref()
                .map_or_else(Vec::new, |options| options.hidden.iter().cloned().collect()),
        }),
        (Kind::Details, pane) => json(&DetailsOptions {
            part: match pane {
                Pane::BatteryDetails => Part::Batteries,
                _ => Part::All,
            },
        }),
        (Kind::Frames, _) => {
            let frames = view.frames.clone().unwrap_or_default();
            json(&FramesOptions {
                columns: frames.columns,
                widths: frames.widths,
            })
        }
        (kind, _) => kind.defaults(),
    }
}

fn read_map(overlays: &MapOverlays, choices: &MapChoices) -> Value {
    json(&MapOptions {
        three_d: overlays.three_d,
        camera: Camera::of(choices.camera),
        style: choices.basemap,
        projection: Flatness::of(choices.projection),
        colors: overlays.colors,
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
    colors: ColorBy,
    scene: MapScene,
    hud: MapHud,
    telemetry: Vec<Telemetry>,
}

impl MapOptions {
    fn split(self) -> (MapOverlays, MapChoices) {
        let overlays = MapOverlays {
            three_d: self.three_d,
            colors: self.colors,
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

/// Pairs of a name of JavaScript and a value of the player, both ways
macro_rules! names {
    ($name:ident, $of:ty, $to:ident, { $($js:literal => $variant:ident = $value:expr),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        enum $name {
            $(#[serde(rename = $js)] $variant,)*
        }

        impl $name {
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

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    All,
    Batteries,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DetailsOptions {
    part: Part,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FramesOptions {
    columns: Option<Vec<String>>,
    widths: BTreeMap<String, f32>,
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
        });
        let (read, view) = round_trip(Kind::Map, given).unwrap();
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
        for name in [
            "map", "chart", "states", "timeline", "events", "details", "frames",
        ] {
            let kind = Kind::from_name(name).unwrap();
            let (read, _) = round_trip(kind, json!({})).unwrap();
            assert_eq!(read, kind.defaults(), "{name}");
        }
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
        let (_, view) = round_trip(Kind::Details, json!({ "part": "batteries" })).unwrap();
        assert_eq!(view.pane, Pane::BatteryDetails);
    }

    #[test]
    fn what_isnt_an_option_is_refused() {
        assert!(round_trip(Kind::Map, json!({ "camera": "drone" })).is_err());
        assert!(round_trip(Kind::Map, json!({ "hud": { "clock": true } })).is_err());
        assert!(round_trip(Kind::Events, json!({ "limit": 3 })).is_err());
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
