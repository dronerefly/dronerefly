// A worker of the page that decodes the images of the map's tiles, with a wasm of its own: started
// by index.js, which sends it the wasm's module first, compiled once for all, then the tiles.

import init, { decodeTile } from "./wasm/dronerefly_flight_views_js.js";

let ready;

onmessage = async ({ data }) => {
  if (data.wasm) {
    ready = init({ module_or_path: data.wasm }).catch(() => postMessage({ broken: true }));
    return;
  }
  const { n, raster, z, x, y, bytes } = data;
  try {
    await ready;
    const tile = decodeTile(raster, z, x, y, bytes) ?? null;
    postMessage({ n, tile }, tile ? [tile.buffer] : []);
  } catch {
    postMessage({ n, failed: true });
  }
};
