// A worker of the page that decodes the images of the map's tiles, with the app's wasm: started by
// tiles.js, which sends it the wasm's module, compiled once for all, and the address of its JS,
// then the tiles. The app's start finds no page here and does nothing.

let ready;

onmessage = async ({ data }) => {
  if (data.wasm) {
    ready = import(data.glue)
      .then(async ({ default: init, decodeTile }) => {
        await init({ module_or_path: data.wasm });
        return decodeTile;
      })
      .catch(() => postMessage({ broken: true }));
    return;
  }
  const { n, raster, z, x, y, bytes } = data;
  try {
    const decodeTile = await ready;
    const tile = decodeTile(raster, z, x, y, bytes) ?? null;
    postMessage({ n, tile }, tile ? [tile.buffer] : []);
  } catch {
    postMessage({ n, failed: true });
  }
};
