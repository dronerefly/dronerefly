//! The servers the tiles of the land come from.

use serde::{Deserialize, Serialize};

use crate::geo::TileId;
use crate::vector::schema::Schema;

/// A server of map tiles, and the credit its terms ask for
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileServer {
    /// With `{z}`, `{x}` and `{y}` in it
    pub url: String,
    pub credit: String,
    #[serde(default)]
    pub credit_url: String,
    #[serde(default = "TileServer::default_size")]
    pub tile_size: u32,
    #[serde(default = "TileServer::default_zoom")]
    pub max_zoom: u8,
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
            schema: Schema::default(),
        }
    }

    /// Vector tiles of OpenMapTiles' schema, by OpenFreeMap
    pub fn open_free_map() -> Self {
        TileServer {
            url: "https://tiles.openfreemap.org/planet/20251217_001001_pt/{z}/{x}/{y}.pbf".into(),
            credit: "OpenFreeMap © OpenMapTiles Data from OpenStreetMap".into(),
            credit_url: "https://openfreemap.org".into(),
            tile_size: 512,
            max_zoom: 14,
            schema: Schema::OpenMapTiles,
        }
    }

    /// Vector tiles of Mapbox Streets v8, with the public token of the user's Mapbox account:
    /// all the buildings from zoom 16, with those of Microsoft's footprints where OpenStreetMap
    /// has none
    pub fn mapbox_streets(token: &str) -> Self {
        TileServer {
            url: format!(
                "https://api.mapbox.com/v4/mapbox.mapbox-streets-v8/{{z}}/{{x}}/{{y}}.mvt?access_token={token}"
            ),
            credit: "© Mapbox © OpenStreetMap".into(),
            credit_url: "https://www.mapbox.com/about/maps/".into(),
            tile_size: 512,
            max_zoom: 16,
            schema: Schema::MapboxStreets,
        }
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
            schema: Schema::default(),
        }
    }

    /// Esri's World Imagery, free to use with its credit
    pub fn esri_world_imagery() -> Self {
        TileServer {
            // Rows before columns. Where it has no image, a 404 rather than its grey tile that
            // says "Map data not yet available": the tile of a lower zoom is drawn there instead
            url: "https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}?blankTile=false".into(),
            credit: "Esri, Maxar, Earthstar Geographics, and the GIS User Community".into(),
            credit_url: "https://www.esri.com/en-us/legal/terms/full-master-agreement".into(),
            tile_size: 256,
            max_zoom: 19,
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
            schema: Schema::default(),
        }
    }

    /// The address of a tile
    pub fn tile_url(&self, z: u8, x: u32, y: u32) -> String {
        TileId { z, x, y }.url(&self.url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
