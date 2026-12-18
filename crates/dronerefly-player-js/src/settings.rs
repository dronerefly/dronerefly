//! What every view of a player follows, as JavaScript writes it: merged over the current
//! settings and checked, as the options of the views

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use dronerefly_player::panels::map::{MapSources, Schema, TileServer};
use dronerefly_player::theme::{Choice, Palette, Palettes, DARK, LIGHT};
use dronerefly_player::units::Units;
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
    /// Over one of the player's
    fn over(&self, mut palette: Palette) -> Result<Palette, String> {
        let set = |to: &mut Color32, hex: &Option<String>| -> Result<(), String> {
            if let Some(hex) = hex {
                *to = color(hex)?;
            }
            Ok(())
        };
        set(&mut palette.accent, &self.accent)?;
        // The page is the frame of the views: behind them and the timeline alike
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
    elevation: Option<Server>,
    vector: Option<Server>,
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
            elevation: tiles.elevation.as_ref().map(Server::of),
            vector: tiles.vector.as_ref().map(Server::of),
        },
        hide_serials: false,
        shortcuts: false,
    };
    serde_json::to_value(settings).unwrap_or_default()
}

/// Checks settings merged: why not, for the host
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
        elevation,
        vector,
    } = settings.tiles;
    Ok(Checked {
        theme: settings.theme,
        palettes,
        units: settings.units,
        tiles: MapSources {
            imagery: imagery.map(Server::server),
            elevation: elevation.map(Server::server),
            vector: vector.map(Server::server),
        },
        hide_serials: settings.hide_serials,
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
    fn the_defaults_are_the_players() {
        let checked = given(json!({})).unwrap();
        assert_eq!(checked.theme, Choice::System);
        assert_eq!(checked.tiles, MapSources::default());
        assert_eq!(checked.palettes, Palettes::default());
        assert!(!checked.shortcuts && !checked.hide_serials);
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
        assert!(checked.tiles.vector.is_none() && checked.tiles.elevation.is_some());
        assert!(given(json!({ "units": "feet" })).is_err());
        assert!(given(json!({ "zoom": 2 })).is_err());
    }
}
