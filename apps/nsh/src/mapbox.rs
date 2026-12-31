//! The user's own Mapbox account: its token, and what of the maps comes from there.

use dronerefly_map::{Servers, TileServer};
use serde::{Deserialize, Serialize};

use crate::tiles;

/// Where one gets a token
pub const TOKENS: &str = "https://account.mapbox.com/access-tokens/";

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

/// The token typed, once Mapbox gave a tile with it; else why not
pub async fn check(typed: &str) -> Result<String, String> {
    let token = typed.trim();
    if token.is_empty() {
        return Err("Enter a token.".to_owned());
    }
    if token.starts_with("sk.") {
        return Err("This is a secret token. Use a public token, which starts with pk.".to_owned());
    }
    let refused = || "Mapbox rejected this token. Check it in your Mapbox account.".to_owned();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if !token.chars().all(is_plain) {
        return Err(refused());
    }
    let world = TileServer::mapbox_satellite(token).tile_url(0, 0, 0);
    match ask(world).await {
        Ok((200, _)) => Ok(token.to_owned()),
        Ok((401 | 403, _)) => Err(refused()),
        Ok((status, _)) => Err(format!(
            "Mapbox returned an error ({status}). Try again later."
        )),
        // Not why: it may tell the address, which has the token
        Err(_) => Err("Couldn't reach Mapbox. Check your network and try again.".to_owned()),
    }
}

/// Away from the engine's thread, which the request would hold
#[cfg(not(target_arch = "wasm32"))]
async fn ask(url: String) -> Result<(u16, Vec<u8>), String> {
    let asked = nsh_core::element::blocking(move || pollster::block_on(tiles::ask(url))).await;
    asked.map_err(|error| error.to_string())?
}

#[cfg(target_arch = "wasm32")]
use tiles::ask;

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
