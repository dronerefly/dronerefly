//! The images of the tiles decoded in workers of the page, which the package's JS starts, each
//! with this wasm of its own: the frames of a turning map waited for them on the page's thread.
//! The workers call `decodeTile`, which the viewer exports; without them, a tile is decoded here.

use js_sys::Function;
use wasm_bindgen::prelude::*;

/// On the page: what sends the tiles to the workers, `(raster, z, x, y, bytes)` to a promise
/// of the packed tile, null for an image that isn't one, undefined where no worker decodes
#[wasm_bindgen(js_name = setTileDecoder)]
pub fn set_tile_decoder(decode: Function) {
    dronerefly_flight_views::internal::set_tile_decoder(
        dronerefly_flight_views::internal::decoder_of(decode),
    );
}
