//! What every view of a viewer follows, as JavaScript writes it: merged over the current
//! settings and checked, as the options of the views. The elevation is apart: given to
//! `createViewer` only, as the ground it makes is that of every flight opened.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_flight_views::panels::map::{MapSources, Schema, TileServer};
use dronerefly_flight_views::theme::{Choice, Palette, Palettes, DARK, LIGHT};
use dronerefly_flight_views::units::Units;
use dronerefly_flight_views::StickMode;
use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Settings checked
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub theme: Choice,
    pub palettes: Palettes,
    pub units: Units,
    pub tiles: MapSources,
    pub hide_serials: bool,
    pub stick_mode: StickMode,
    pub shortcuts: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    theme: Choice,
    colors: Colors,
    units: Units,
    tiles: Tiles,
    hide_serials: bool,
    stick_mode: StickMode,
    shortcuts: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dark: Option<Overrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    light: Option<Overrides>,
}

/// The colors given over a palette, each `#rrggbb` or `#rrggbbaa`
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    panel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    controls: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sunken: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ink: Option<[String; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    success: Option<String>,
}

fn color(hex: &str) -> Result<Color32, String> {
    Color32::from_hex(hex).map_err(|_| format!("`{hex}` isn't a color: write #rrggbb or #rrggbbaa"))
}

impl Overrides {
    /// Over one of the viewer's
    fn over(&self, mut palette: Palette) -> Result<Palette, String> {
        let set = |to: &mut Color32, hex: &Option<String>| -> Result<(), String> {
            if let Some(hex) = hex {
                *to = color(hex)?;
            }
            Ok(())
        };
        set(&mut palette.accent, &self.accent)?;
        // The page is the frame of the views: behind them all
        set(&mut palette.bg, &self.background)?;
        set(&mut palette.chrome, &self.background)?;
        set(&mut palette.panel, &self.panel)?;
        set(&mut palette.controls, &self.controls)?;
        set(&mut palette.sunken, &self.sunken)?;
        set(&mut palette.line, &self.line)?;
        set(&mut palette.wash, &self.wash)?;
        set(&mut palette.warning, &self.warning)?;
        set(&mut palette.error, &self.error)?;
        set(&mut palette.success, &self.success)?;
        if let Some(ink) = &self.ink {
            for (to, hex) in palette.ink.iter_mut().zip(ink) {
                *to = color(hex)?;
            }
        }
        Ok(palette)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tiles {
    imagery: Option<Server>,
    vector: Option<Server>,
    trees: Option<Server>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Server {
    url: String,
    credit: String,
    #[serde(default)]
    credit_url: String,
    #[serde(default = "tile_size")]
    tile_size: u32,
    #[serde(default = "max_zoom")]
    max_zoom: u8,
    #[serde(default)]
    min_zoom: u8,
    #[serde(default)]
    schema: Layers,
}

fn tile_size() -> u32 {
    256
}

fn max_zoom() -> u8 {
    19
}

#[derive(Default, Serialize, Deserialize)]
enum Layers {
    #[default]
    #[serde(rename = "openmaptiles")]
    OpenMapTiles,
    #[serde(rename = "mapboxStreets")]
    MapboxStreets,
}

impl Server {
    fn of(server: &TileServer) -> Self {
        Server {
            url: server.url.clone(),
            credit: server.credit.clone(),
            credit_url: server.credit_url.clone(),
            tile_size: server.tile_size,
            max_zoom: server.max_zoom,
            min_zoom: server.min_zoom,
            schema: match server.schema {
                Schema::MapboxStreets => Layers::MapboxStreets,
                _ => Layers::OpenMapTiles,
            },
        }
    }

    fn server(self) -> TileServer {
        TileServer {
            url: self.url,
            credit: self.credit,
            credit_url: self.credit_url,
            tile_size: self.tile_size,
            max_zoom: self.max_zoom,
            min_zoom: self.min_zoom,
            schema: match self.schema {
                Layers::OpenMapTiles => Schema::OpenMapTiles,
                Layers::MapboxStreets => Schema::MapboxStreets,
            },
        }
    }
}

/// The settings before any is given
pub fn defaults() -> Value {
    let tiles = MapSources::default();
    let settings = Settings {
        theme: Choice::System,
        colors: Colors::default(),
        units: Units::Metric,
        tiles: Tiles {
            imagery: tiles.imagery.as_ref().map(Server::of),
            vector: tiles.vector.as_ref().map(Server::of),
            trees: tiles.trees.as_ref().map(Server::of),
        },
        hide_serials: false,
        stick_mode: StickMode::Mode2,
        shortcuts: false,
    };
    serde_json::to_value(settings).unwrap_or_default()
}

/// What the page's views are drawn with
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    WebGpu,
    WebGl,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::WebGpu => "webgpu",
            Backend::WebGl => "webgl",
        }
    }
}

/// The backend taken out of what `createViewer` was given: none when left out, WebGPU then
pub fn take_backend(given: &mut Value) -> Result<Option<Backend>, String> {
    let taken = given
        .as_object_mut()
        .and_then(|given| given.remove("backend"));
    match taken {
        None | Some(Value::Null) => Ok(None),
        Some(backend) => serde_json::from_value(backend)
            .map(Some)
            .map_err(|_| "backend is \"webgpu\" or \"webgl\"".to_string()),
    }
}

/// The elevation's server taken out of what `createViewer` was given: ours when left out, none
/// for null
pub fn take_elevation(given: &mut Value) -> Result<Option<TileServer>, String> {
    let taken = given
        .as_object_mut()
        .and_then(|given| given.remove("elevation"));
    match taken {
        None => Ok(MapSources::default().elevation),
        Some(Value::Null) => Ok(None),
        Some(server) => {
            let server: Server = serde_json::from_value(server).map_err(|e| e.to_string())?;
            Ok(Some(server.server()))
        }
    }
}

/// Checks settings merged: why not, for the host. Their tiles have no elevation, which is apart.
pub fn check(settings: &Value) -> Result<Checked, String> {
    let settings: Settings =
        serde_json::from_value(settings.clone()).map_err(|error| error.to_string())?;
    let Colors { dark, light } = settings.colors;
    let palettes = Palettes {
        dark: dark.map_or(Ok(DARK), |colors| colors.over(DARK))?,
        light: light.map_or(Ok(LIGHT), |colors| colors.over(LIGHT))?,
    };
    let Tiles {
        imagery,
        vector,
        trees,
    } = settings.tiles;
    Ok(Checked {
        theme: settings.theme,
        palettes,
        units: settings.units,
        tiles: MapSources {
            imagery: imagery.map(Server::server),
            elevation: None,
            vector: vector.map(Server::server),
            trees: trees.map(Server::server),
        },
        hide_serials: settings.hide_serials,
        stick_mode: settings.stick_mode,
        shortcuts: settings.shortcuts,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::options::merge;

    fn given(settings: Value) -> Result<Checked, String> {
        check(&merge(&defaults(), &settings))
    }

    #[test]
    fn the_defaults_are_the_views() {
        let checked = given(json!({})).unwrap();
        assert_eq!(checked.theme, Choice::System);
        let tiles = MapSources::default();
        assert_eq!(checked.tiles.imagery, tiles.imagery);
        assert_eq!(checked.tiles.vector, tiles.vector);
        assert_eq!(checked.palettes, Palettes::default());
        assert!(!checked.shortcuts && !checked.hide_serials);
        assert_eq!(checked.stick_mode, StickMode::Mode2);
        let mode = given(json!({ "stickMode": "mode1" })).unwrap();
        assert_eq!(mode.stick_mode, StickMode::Mode1);
        assert!(given(json!({ "stickMode": "1" })).is_err());
    }

    #[test]
    fn colors_go_over_the_theme_they_are_given_for() {
        let colors =
            json!({ "colors": { "dark": { "accent": "#ff8800", "background": "#000000" } } });
        let checked = given(colors).unwrap();
        assert_eq!(
            checked.palettes.dark.accent,
            Color32::from_rgb(0xff, 0x88, 0)
        );
        assert_eq!(checked.palettes.dark.chrome, Color32::BLACK);
        assert_eq!(checked.palettes.light, LIGHT);
        assert!(given(json!({ "colors": { "dark": { "accent": "orange" } } })).is_err());
    }

    #[test]
    fn a_server_set_to_null_makes_no_request() {
        let server = json!({ "url": "https://tiles/{z}/{x}/{y}.png", "credit": "Tiles" });
        let checked = given(json!({ "tiles": { "imagery": server, "vector": null } })).unwrap();
        let imagery = checked.tiles.imagery.unwrap();
        assert_eq!((imagery.tile_size, imagery.max_zoom), (256, 19));
        assert!(checked.tiles.vector.is_none());
        assert!(given(json!({ "units": "feet" })).is_err());
        assert!(given(json!({ "zoom": 2 })).is_err());
    }

    #[test]
    fn trees_come_from_a_server_of_their_own_when_given() {
        assert!(given(json!({})).unwrap().tiles.trees.is_none());
        let server = json!({ "url": "https://trees/{z}/{x}/{y}.pbf", "credit": "Trees", "minZoom": 15, "maxZoom": 16 });
        let checked = given(json!({ "tiles": { "trees": server } })).unwrap();
        let trees = checked.tiles.trees.unwrap();
        assert_eq!((trees.min_zoom, trees.max_zoom), (15, 16));
        assert_eq!(checked.tiles.vector, MapSources::default().vector);
    }

    #[test]
    fn the_elevation_is_given_apart_from_the_settings() {
        let server = json!({ "url": "https://dem/{z}/{x}/{y}.png", "credit": "Dem" });
        let mut created = json!({ "theme": "dark", "elevation": server });
        let elevation = take_elevation(&mut created).unwrap().unwrap();
        assert_eq!(elevation.url, "https://dem/{z}/{x}/{y}.png");
        assert_eq!(created, json!({ "theme": "dark" }));
        assert!(take_elevation(&mut json!({ "elevation": null }))
            .unwrap()
            .is_none());
        assert_eq!(
            take_elevation(&mut json!({})).unwrap(),
            MapSources::default().elevation
        );
        // Not a setting: set() refuses it
        assert!(given(json!({ "elevation": server })).is_err());
        assert!(given(json!({ "tiles": { "elevation": server } })).is_err());
    }

    #[test]
    fn the_backend_is_given_apart_from_the_settings() {
        let mut created = json!({ "theme": "dark", "backend": "webgl" });
        assert_eq!(take_backend(&mut created), Ok(Some(Backend::WebGl)));
        assert_eq!(created, json!({ "theme": "dark" }));
        assert_eq!(take_backend(&mut json!({})), Ok(None));
        assert_eq!(
            take_backend(&mut json!({ "backend": "webgpu" })),
            Ok(Some(Backend::WebGpu))
        );
        assert!(take_backend(&mut json!({ "backend": "gl" })).is_err());
        // Not a setting: set() refuses it
        assert!(given(json!({ "backend": "webgl" })).is_err());
    }
}
