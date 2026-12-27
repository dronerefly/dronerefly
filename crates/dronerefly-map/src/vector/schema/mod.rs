//! The schemas of vector tiles: how the layers and properties of a tile name what the scene
//! draws. Each schema reads its tiles into the same paints, names and buildings, so that the map
//! and the buildings don't depend on the server the tiles come from.
//!
//! A schema is a type that implements `TileSchema`, its layers and properties read without a
//! lookup per feature; `Schema` names one at run time. Another schema is a module here and a
//! variant of `Schema`.

mod mapbox_streets;
mod openmaptiles;

pub use mapbox_streets::MapboxStreets;
pub use openmaptiles::OpenMapTiles;
use serde::{Deserialize, Serialize};

use super::drawing::{Drawing, LabelKind};
use super::mvt::{Feature, Layer};
use super::style::Paint;
use crate::buildings::Footprint;
use crate::geo::TileId;
use crate::language::Language;
use crate::trees::Place;

/// What a layer of a tile holds for the map
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Role {
    /// Its features are painted
    pub painted: bool,
    pub labels: Labels,
}

/// The names a layer holds
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Labels {
    #[default]
    None,
    /// Names of places, at points: towns, waters, peaks
    Places,
    /// Names of roads, along their lines
    Roads,
}

impl Role {
    pub const PAINTED: Role = Role {
        painted: true,
        labels: Labels::None,
    };
    pub const PLACES: Role = Role {
        painted: false,
        labels: Labels::Places,
    };
}

/// A building of a tile: its top and its bottom, in meters above the ground; its top unknown
/// where the tile doesn't tell
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Storeys {
    pub height: Option<f32>,
    pub min_height: f32,
}

/// The zooms of a schema's buildings: where all of them are, and where those that stand out
/// from afar are, the lower
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingZooms {
    pub all: u8,
    pub tall: u8,
}

/// The names of a layer's features, by its properties: found once per layer
pub struct Names<'l> {
    language: &'l Language,
    /// In the language, the preferred first
    own: Vec<u32>,
    /// As written there
    local: Option<u32>,
    /// In Latin letters
    latin: Option<u32>,
}

impl<'l> Names<'l> {
    /// In a layer whose names in a language are under `name`, `between` and its code
    fn new(layer: &Layer, language: &'l Language, between: char, latin: &str) -> Self {
        let own = language.codes();
        Names {
            language,
            own: own
                .filter_map(|code| layer.key(&format!("name{between}{code}")))
                .collect(),
            local: layer.key("name"),
            latin: layer.key(latin),
        }
    }

    /// The name of a feature its reader knows best: in the language, else as written there in
    /// letters they read, else in Latin letters
    pub fn of<'a>(&self, layer: &Layer<'a>, feature: &Feature<'a>) -> Option<&'a str> {
        let text = |key| feature.text(layer, key).filter(|text| !text.is_empty());
        let local = text(self.local);
        let own = self.own.iter().map(|&key| text(Some(key)));
        own.chain([local])
            .flatten()
            .find(|name| self.language.reads(name))
            .or_else(|| text(self.latin))
            .or(local)
    }
}

/// A schema of vector tiles: what its layers and properties are to the scene
pub trait TileSchema {
    /// The properties read in a layer, found once per layer
    type Keys;
    /// The layer of the buildings
    const BUILDINGS: &'static str;
    const BUILDING_ZOOMS: BuildingZooms;

    fn keys(layer: &Layer) -> Self::Keys;
    /// What a layer is for, by its name
    fn role(layer: &str) -> Role;
    /// What a feature of a painted layer is painted as; none for what the map leaves out
    fn paint(layer: &Layer, keys: &Self::Keys, feature: &Feature) -> Option<Paint>;
    /// Whether trees stand all over a feature painted as a wood
    fn wooded(_layer: &Layer, _keys: &Self::Keys, _feature: &Feature) -> bool {
        true
    }
    /// The names of a layer, for a reader of the language
    fn names<'l>(layer: &Layer, language: &'l Language) -> Names<'l>;
    /// What the name of a place is and its rank, the lower the more it matters; none for the
    /// names the map leaves out, as those of countries
    fn place(layer: &Layer, keys: &Self::Keys, feature: &Feature) -> Option<(LabelKind, u32)>;
    /// How much the name of a road matters, the lower the more; none for lines that aren't
    /// roads
    fn road(layer: &Layer, keys: &Self::Keys, feature: &Feature) -> Option<u32>;
    /// A building's heights; none for one not raised: under the ground, or the outline of a
    /// building raised from its parts
    fn building(layer: &Layer, keys: &Self::Keys, feature: &Feature) -> Option<Storeys>;
}

/// A schema, chosen at run time; by its name in settings, `openmaptiles` or `mapbox_streets`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schema {
    /// OpenMapTiles', as OpenFreeMap and MapTiler serve
    #[default]
    #[serde(rename = "openmaptiles")]
    OpenMapTiles,
    /// Mapbox Streets v8's
    MapboxStreets,
}

impl Schema {
    /// What the map draws of a tile, from its bytes, its names for a reader of the language;
    /// none if they aren't a tile's
    pub fn drawing(self, bytes: &[u8], language: &Language) -> Option<Drawing> {
        match self {
            Schema::OpenMapTiles => Drawing::new::<OpenMapTiles>(bytes, language),
            Schema::MapboxStreets => Drawing::new::<MapboxStreets>(bytes, language),
        }
    }

    /// The trees of a tile, and places for others in its woods
    pub fn trees(self, id: TileId, bytes: &[u8]) -> Vec<Place> {
        use crate::trees::places;
        match self {
            Schema::OpenMapTiles => places::<OpenMapTiles>(id, bytes),
            Schema::MapboxStreets => places::<MapboxStreets>(id, bytes),
        }
    }

    /// The buildings of a tile at least `lowest` meters high
    pub fn footprints(self, id: TileId, bytes: &[u8], lowest: f32) -> Vec<Footprint> {
        use super::footprints::footprints;
        match self {
            Schema::OpenMapTiles => footprints::<OpenMapTiles>(id, bytes, lowest),
            Schema::MapboxStreets => footprints::<MapboxStreets>(id, bytes, lowest),
        }
    }

    pub fn building_zooms(self) -> BuildingZooms {
        match self {
            Schema::OpenMapTiles => OpenMapTiles::BUILDING_ZOOMS,
            Schema::MapboxStreets => MapboxStreets::BUILDING_ZOOMS,
        }
    }
}
