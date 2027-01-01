//! The page as the map's platform: its tiles fetched, and their images decoded in workers of the
//! page, which the package's JS starts, each with this wasm of its own: the frames of a turning map
//! waited for them on the page's thread. Without workers, they are decoded here.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dronerefly_map::geo::TileId;
use dronerefly_map::platform::{Decoding, Failure, Fetching, Platform, Work};
use dronerefly_map::raster::{self, Raster, RasterTile};
use js_sys::{Array, Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};

use super::wake;

/// The page, which draws a viewer or a view again when something came for it
struct Page(u32);

pub fn platform(id: u32) -> Arc<dyn Platform> {
    Arc::new(Page(id))
}

impl Platform for Page {
    fn fetch(&self, url: String) -> Fetching {
        Box::pin(async {
            let response = ehttp::fetch_async(ehttp::Request::get(url)).await;
            let response = response.map_err(Failure::Failed)?;
            match response.status {
                204 | 404 | 410 => Err(Failure::Missing),
                200..=299 => Ok(response.bytes),
                status => Err(Failure::Failed(format!(
                    "{status} {}",
                    response.status_text
                ))),
            }
        })
    }

    fn spawn(&self, work: Work) {
        spawn_local(work);
    }

    fn wake(&self, after: Duration) {
        wake::ask(self.0, after.as_secs_f64() * 1000.0);
    }

    /// The browser draws and answers the user before the next timer
    fn pause(&self) -> Work {
        let next = Promise::new(&mut |resolve: Function, _| {
            let later = web_sys::window().map(|w| w.set_timeout_with_callback(&resolve));
            if !matches!(later, Some(Ok(_))) {
                drop(resolve.call0(&JsValue::NULL));
            }
        });
        Box::pin(async {
            drop(JsFuture::from(next).await);
        })
    }

    fn decode(&self, raster: Raster, id: TileId, bytes: Vec<u8>) -> Decoding {
        match DECODER.with_borrow(Clone::clone) {
            Some(decoder) => Box::pin(elsewhere(decoder, raster, id, bytes)),
            None => Box::pin(async move { raster::decode(raster, id, &bytes) }),
        }
    }
}

thread_local! {
    static DECODER: RefCell<Option<Rc<Function>>> = const { RefCell::new(None) };
}

/// On the page: what sends the tiles to the workers, `(raster, z, x, y, bytes)` to a promise
/// of the packed tile, null for an image that isn't one, undefined where no worker decodes
#[wasm_bindgen(js_name = setTileDecoder)]
pub fn set_tile_decoder(decode: Function) {
    DECODER.set(Some(Rc::new(decode)));
}

/// In a worker of the page, with a wasm of its own: the tile in an image, packed for the page;
/// none if it isn't one
#[wasm_bindgen(js_name = decodeTile)]
pub fn decode_tile(raster: u8, z: u8, x: u32, y: u32, bytes: &[u8]) -> Option<Vec<u8>> {
    let raster = Raster::from_number(raster)?;
    let tile = raster::decode(raster, TileId { z, x, y }, bytes)?;
    Some(raster::pack(&tile))
}

async fn elsewhere(
    decoder: Rc<Function>,
    raster: Raster,
    id: TileId,
    bytes: Vec<u8>,
) -> Option<RasterTile> {
    let arguments = Array::of5(
        &raster.number().into(),
        &id.z.into(),
        &id.x.into(),
        &id.y.into(),
        &Uint8Array::from(bytes.as_slice()),
    );
    let answer = match decoder.apply(&JsValue::NULL, &arguments) {
        Ok(promise) => JsFuture::from(Promise::from(promise)).await.ok(),
        Err(_) => None,
    };
    match answer {
        Some(answer) if answer.is_null() => None,
        Some(answer) if answer.is_instance_of::<Uint8Array>() => {
            let packed = answer.unchecked_into::<Uint8Array>().to_vec();
            raster::unpack(raster, id, &packed)
        }
        _ => raster::decode(raster, id, &bytes),
    }
}
