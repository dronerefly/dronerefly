//! The servers the tiles of the land come from.

use serde::{Deserialize, Serialize};

use crate::geo::TileId;
use crate::vector::schema::Schema;

/// Mapbox's tileset of the trees, asked for in the same tiles as its map
const MAPBOX_TREES: &str = "mapbox.mapbox-models-v1";

/// A server of map tiles, and the credit its terms ask for
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileServer {
    /// With `{z}`, `{x}` and `{y}` in it, and `{a|b}` where it has several names. For vector tiles, it can be the address of their
    /// TileJSON instead, without any of these: it says where the tiles are, read before the first
    pub url: String,
    pub credit: String,
    #[serde(default)]
    pub credit_url: String,
    #[serde(default = "TileServer::default_size")]
    pub tile_size: u32,
    #[serde(default = "TileServer::default_zoom")]
    pub max_zoom: u8,
    /// The first zoom it has: for trees in tiles of their own, which may come near only
    #[serde(default)]
    pub min_zoom: u8,
    /// For vector tiles: the schema of their layers
    #[serde(default)]
    pub schema: Schema,
}

impl TileServer {
    fn default_size() -> u32 {
        256
    }

    fn default_zoom() -> u8 {
        19
    }

    /// A server of 256 pixel tiles up to zoom 19, the most common
    pub fn new(url: impl Into<String>, credit: impl Into<String>) -> Self {
        TileServer {
            url: url.into(),
            credit: credit.into(),
            credit_url: String::new(),
            tile_size: Self::default_size(),
            max_zoom: Self::default_zoom(),
            min_zoom: 0,
            schema: Schema::default(),
        }
    }

    /// Vector tiles of OpenMapTiles' schema, by OpenFreeMap: by the address that tells those of
    /// the day, as each of its versions has its own, which goes one day
    pub fn open_free_map() -> Self {
        TileServer {
            url: "https://tiles.openfreemap.org/planet".into(),
            credit: "OpenFreeMap © OpenMapTiles Data from OpenStreetMap".into(),
            credit_url: "https://openfreemap.org".into(),
            tile_size: 512,
            max_zoom: 14,
            min_zoom: 0,
            schema: Schema::OpenMapTiles,
        }
    }

    /// Vector tiles of Mapbox Streets v8, with the public token of the user's Mapbox account:
    /// all the buildings from zoom 16, with those of Microsoft's footprints where OpenStreetMap
    /// has none, and the trees
    pub fn mapbox_streets(token: &str) -> Self {
        TileServer {
            url: format!(
                "https://api.mapbox.com/v4/mapbox.mapbox-streets-v8,{MAPBOX_TREES}/{{z}}/{{x}}/{{y}}.mvt?access_token={token}"
            ),
            credit: "© Mapbox © OpenStreetMap".into(),
            credit_url: "https://www.mapbox.com/about/maps/".into(),
            tile_size: 512,
            max_zoom: 16,
            min_zoom: 0,
            schema: Schema::MapboxStreets,
        }
    }

    /// The trees of Mapbox alone, to go with another map, with the public token of the user's
    /// Mapbox account
    pub fn mapbox_trees(token: &str) -> Self {
        TileServer {
            url: format!(
                "https://api.mapbox.com/v4/{MAPBOX_TREES}/{{z}}/{{x}}/{{y}}.mvt?access_token={token}"
            ),
            max_zoom: 16,
            min_zoom: 15,
            ..Self::mapbox_streets(token)
        }
    }

    /// Whether its tiles hold trees, one by one
    pub fn has_trees(&self) -> bool {
        self.schema == Schema::MapboxStreets && self.url.contains(MAPBOX_TREES)
    }

    /// Elevation in Terrarium's encoding, by Mapterhorn
    pub fn mapterhorn() -> Self {
        TileServer {
            url: "https://tiles.mapterhorn.com/{z}/{x}/{y}.webp".into(),
            credit: "Mapterhorn".into(),
            credit_url: "https://mapterhorn.com/attribution".into(),
            tile_size: 512,
            // Only some places, the Alps for example; where a tile is missing, a lower zoom
            // level's is drawn instead
            max_zoom: 17,
            min_zoom: 0,
            schema: Schema::default(),
        }
    }

    /// Esri's World Imagery, free to use with its credit
    pub fn esri_world_imagery() -> Self {
        TileServer {
            // Under two names: a browser asks a server like this one, on HTTP/1.1, for six tiles
            // at once at most. Rows before columns. Where it has no image, a 404 rather than its grey tile that
            // says "Map data not yet available": the tile of a lower zoom is drawn there instead
            url: "https://{services|server}.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}?blankTile=false".into(),
            credit: "Esri, Maxar, Earthstar Geographics, and the GIS User Community".into(),
            credit_url: "https://www.esri.com/en-us/legal/terms/full-master-agreement".into(),
            tile_size: 256,
            max_zoom: 19,
            min_zoom: 0,
            schema: Schema::default(),
        }
    }

    /// Mapbox Satellite, with the public token of the user's Mapbox account: 512 pixel tiles up
    /// to zoom 22, their requests counted on that account
    pub fn mapbox_satellite(token: &str) -> Self {
        TileServer {
            url: format!(
                "https://api.mapbox.com/v4/mapbox.satellite/{{z}}/{{x}}/{{y}}@2x.jpg90?access_token={token}"
            ),
            credit: "© Mapbox © Maxar".into(),
            credit_url: "https://www.mapbox.com/about/maps/".into(),
            tile_size: 512,
            max_zoom: 22,
            min_zoom: 0,
            schema: Schema::default(),
        }
    }

    /// Whether its address is the one of its tiles, not of the description that tells it
    pub(crate) fn names_tiles(&self) -> bool {
        self.url.contains("{z}")
    }

    /// The address of a tile
    pub fn tile_url(&self, z: u8, x: u32, y: u32) -> String {
        TileId { z, x, y }.url(&self.url)
    }
}

/// The address of the tiles a TileJSON describes, with `{z}`, `{x}` and `{y}` in it
pub(crate) fn described(json: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(json).ok()?;
    let url = json["tiles"][0].as_str()?;
    let whole = ["{z}", "{x}", "{y}"].iter().all(|part| url.contains(part));
    (whole && url.starts_with("http")).then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_tells_where_the_tiles_are() {
        let tiles = |json: &str| described(json.as_bytes());
        assert_eq!(
            tiles(r#"{"tilejson": "3.0.0", "tiles": ["https://t/v2/{z}/{x}/{y}.pbf"]}"#).as_deref(),
            Some("https://t/v2/{z}/{x}/{y}.pbf")
        );
        for wrong in [
            "",
            "<html>",
            "{}",
            r#"{"tiles": []}"#,
            r#"{"tiles": ["https://t/"]}"#,
        ] {
            assert_eq!(tiles(wrong), None, "{wrong}");
        }
        assert!(!TileServer::open_free_map().names_tiles());
        assert!(TileServer::mapterhorn().names_tiles());
    }

    #[test]
    fn a_server_is_kept_with_its_schema_by_name_and_the_most_common_values_left_out() {
        let server: TileServer =
            serde_json::from_str(r#"{"url": "https://tiles/{z}/{x}/{y}", "credit": "Someone"}"#)
                .unwrap();
        assert_eq!(
            server,
            TileServer::new("https://tiles/{z}/{x}/{y}", "Someone")
        );
        assert_eq!(server.tile_url(3, 2, 1), "https://tiles/3/2/1");
        let kept = serde_json::to_value(TileServer::mapbox_streets("token")).unwrap();
        assert_eq!(kept["schema"], "mapbox_streets");
        let kept = serde_json::to_value(TileServer::open_free_map()).unwrap();
        assert_eq!(kept["schema"], "openmaptiles");
        assert_eq!(
            serde_json::from_value::<TileServer>(kept).unwrap(),
            TileServer::open_free_map()
        );
    }
}
