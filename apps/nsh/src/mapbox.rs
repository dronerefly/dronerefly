//! Checks the token of the user's Mapbox account.

pub use dronerefly_flight_drawing::map::mapbox::Mapbox;
use dronerefly_map::TileServer;

use crate::tiles;

/// Where one gets a token
pub const TOKENS: &str = "https://account.mapbox.com/access-tokens/";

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
