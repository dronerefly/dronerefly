//! The images of the tiles decoded in workers of the page, which the package's JS starts, each
//! with this wasm of its own: the frames of a turning map waited for them on the page's thread.
//! A tile goes there as its bytes and comes back packed; without workers, it is decoded here.

use std::rc::Rc;

use dronerefly_map::geo::TileId;
use dronerefly_map::raster::{self, Raster};
use dronerefly_viewer::Decoder;
use js_sys::{Array, Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// In a worker: the tile in an image, packed; none if it isn't one
#[wasm_bindgen(js_name = decodeTile)]
pub fn decode_tile(raster: u8, z: u8, x: u32, y: u32, bytes: &[u8]) -> Option<Vec<u8>> {
    let raster = Raster::from_number(raster)?;
    let tile = raster::decode(raster, TileId { z, x, y }, bytes)?;
    Some(raster::pack(&tile))
}

/// On the page: what sends the tiles to the workers, `(raster, z, x, y, bytes)` to a promise
/// of the packed tile, null for an image that isn't one, undefined where no worker decodes
#[wasm_bindgen(js_name = setTileDecoder)]
pub fn set_tile_decoder(decode: Function) {
    let decoder: Decoder = Rc::new(move |raster: Raster, id: TileId, bytes: Vec<u8>| {
        let arguments = Array::of5(
            &raster.number().into(),
            &id.z.into(),
            &id.x.into(),
            &id.y.into(),
            &Uint8Array::from(bytes.as_slice()),
        );
        let promise = decode.apply(&JsValue::NULL, &arguments);
        Box::pin(async move {
            let answer = match promise {
                Ok(promise) => JsFuture::from(Promise::from(promise)).await.ok(),
                Err(_) => None,
            };
            match answer {
                Some(answer) if answer.is_null() => None,
                Some(answer) if answer.is_instance_of::<Uint8Array>() => {
                    raster::unpack(raster, id, &Uint8Array::from(answer).to_vec())
                }
                _ => raster::decode(raster, id, &bytes),
            }
        })
    });
    dronerefly_viewer::set_tile_decoder(decoder);
}
