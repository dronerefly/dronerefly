//! The user's own Mapbox account: its token, and what of the maps comes from there.

use dronerefly_map::{Servers, TileServer};
use serde::{Deserialize, Serialize};

/// What is kept of it. The token is a public one, made to be read in pages: it needs no keychain
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mapbox {
    pub token: Option<String>,
    pub satellite: bool,
    /// The drawn map, and the buildings
    pub map: bool,
    /// Only Mapbox has some. They are many to draw: for those who ask
    pub trees: bool,
}

impl Default for Mapbox {
    fn default() -> Mapbox {
        Mapbox {
            token: None,
            satellite: true,
            map: true,
            trees: false,
        }
    }
}

impl Mapbox {
    fn token(&self, used: bool) -> Option<&str> {
        self.token.as_deref().filter(|_| used)
    }

    pub fn imagery(&self) -> TileServer {
        let token = self.token(self.satellite);
        token.map_or_else(TileServer::esri_world_imagery, TileServer::mapbox_satellite)
    }

    pub fn vector(&self) -> TileServer {
        let token = self.token(self.map);
        token.map_or_else(TileServer::open_free_map, TileServer::mapbox_streets)
    }

    /// Whether the maps have trees
    pub fn has_trees(&self) -> bool {
        self.token(self.trees).is_some()
    }

    /// The servers of a map of a flight, with the heights of the land
    pub fn servers(&self) -> Servers {
        // Its map has them in its own tiles
        let apart = self.token(self.trees && !self.map);
        Servers {
            elevation: Some(TileServer::mapterhorn()),
            imagery: Some(self.imagery()),
            vector: Some(self.vector()),
            trees: apart.map(TileServer::mapbox_trees),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_maps_take_from_mapbox_what_was_chosen() {
        let mut mapbox = Mapbox::default();
        let ours = mapbox.servers();
        assert_eq!(ours.imagery, Some(TileServer::esri_world_imagery()));
        assert!(ours.trees.is_none() && !mapbox.has_trees());

        mapbox.token = Some("pk.abc".to_owned());
        let theirs = mapbox.servers();
        assert_eq!(theirs.imagery, Some(TileServer::mapbox_satellite("pk.abc")));
        assert_eq!(theirs.vector, Some(TileServer::mapbox_streets("pk.abc")));
        assert!(theirs.trees.is_none() && !mapbox.has_trees());

        mapbox.trees = true;
        assert!(mapbox.has_trees() && mapbox.servers().trees.is_none());
        mapbox.map = false;
        let trees = mapbox.servers();
        assert_eq!(trees.vector, Some(TileServer::open_free_map()));
        assert_eq!(trees.trees, Some(TileServer::mapbox_trees("pk.abc")));
        mapbox.trees = false;
        assert!(mapbox.servers().trees.is_none());
    }
}
