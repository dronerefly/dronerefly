//! The images of the map's tiles decoded in a few workers of the page, as the viewer's package
//! does: the frames of a turning map no longer wait for them. The page sends each worker the wasm
//! it compiled, which the worker only instantiates, and the address of the app's JS, which it
//! imports. Without workers, the tiles are decoded on the page's thread, as before.

use js_sys::Function;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(module = "/js/tiles.js")]
extern "C" {
    #[wasm_bindgen(js_name = startTileWorkers)]
    fn start_tile_workers(module: JsValue, glue: &str, script: &str) -> JsValue;
}

#[wasm_bindgen]
extern "C" {
    /// The address of the app's JS, which wasm-bindgen wrote: the workers import it
    #[wasm_bindgen(thread_local_v2, js_namespace = ["import", "meta"], js_name = url)]
    static GLUE: String;
}

/// Starts the workers, for every map of the page
pub fn start() {
    let script = wasm_bindgen::link_to!(module = "/js/tile-worker.js");
    let glue = GLUE.with(Clone::clone);
    let decode = start_tile_workers(wasm_bindgen::module(), &glue, &script);
    if let Ok(decode) = decode.dyn_into::<Function>() {
        dronerefly_flight_views::internal::set_tile_decoder(
            dronerefly_flight_views::internal::decoder_of(decode),
        );
    }
}
