//! What every view of a viewer follows, as JavaScript writes it: merged over the current
//! settings and checked, as the options of the views. The elevation is apart: given to
//! `createViewer` only, as the ground it makes is that of every flight opened.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_flight_display::sticks::StickMode;
use dronerefly_flight_display::Units;
use dronerefly_map::vector::schema::Schema;
use dronerefly_map::{Servers, TileServer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::colors::{color, Colors};

/// The theme of the views
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
    /// The one of the system, followed when it changes
    System,
}

/// Settings checked
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub theme: Theme,
    /// In light, then in dark
    pub colors: [Colors; 2],
    pub units: Units,
    /// Without the elevation, which is apart
    pub tiles: Servers,
    pub stick_mode: StickMode,
    pub shortcuts: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    theme: Theme,
    colors: Given,
    units: Units,
    tiles: Tiles,
    hide_serials: bool,
    stick_mode: StickMode,
    shortcuts: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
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

impl Overrides {
    fn colors(&self) -> Result<Colors, String> {
        let of = |hex: &Option<String>| hex.as_deref().map(color).transpose();
        // Written as the others, though no view draws with it
        of(&self.sunken)?;
        let ink = match &self.ink {
            Some(ink) => {
                let [a, b, c, d] = ink;
                Some([color(a)?, color(b)?, color(c)?, color(d)?])
            }
            None => None,
        };
        Ok(Colors {
            accent: of(&self.accent)?,
            background: of(&self.background)?,
            panel: of(&self.panel)?,
            controls: of(&self.controls)?,
            ink,
            line: of(&self.line)?,
            wash: of(&self.wash)?,
            warning: of(&self.warning)?,
            error: of(&self.error)?,
            success: of(&self.success)?,
        })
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

/// Those of the views, without a tile of the elevation
fn servers() -> Servers {
    Servers {
        elevation: None,
        imagery: Some(TileServer::esri_world_imagery()),
        vector: Some(TileServer::open_free_map()),
        trees: None,
    }
}

/// The settings before any is given
pub fn defaults() -> Value {
    let tiles = servers();
    let settings = Settings {
        theme: Theme::System,
        colors: Given::default(),
        units: Units::METRIC,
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
        None => Ok(Some(TileServer::mapterhorn())),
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
    let Given { dark, light } = settings.colors;
    let colors = |given: Option<Overrides>| given.map_or(Ok(Colors::default()), |c| c.colors());
    let colors = [colors(light)?, colors(dark)?];
    let Tiles {
        imagery,
        vector,
        trees,
    } = settings.tiles;
    Ok(Checked {
        theme: settings.theme,
        colors,
        units: settings.units,
        tiles: Servers {
            imagery: imagery.map(Server::server),
            elevation: None,
            vector: vector.map(Server::server),
            trees: trees.map(Server::server),
        },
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
        assert_eq!(checked.theme, Theme::System);
        assert_eq!(checked.tiles, servers());
        assert_eq!(checked.colors, [Colors::default(); 2]);
        assert!(!checked.shortcuts);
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
        let [light, dark] = checked.colors;
        assert_eq!(dark.accent, Some([0xff, 0x88, 0, 255]));
        assert_eq!(dark.background, Some([0, 0, 0, 255]));
        assert_eq!(light, Colors::default());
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
        assert_eq!(checked.tiles.vector, servers().vector);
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
            Some(TileServer::mapterhorn())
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
