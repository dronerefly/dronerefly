// The images of the map's tiles decoded in a few workers of the page rather than between the
// frames, as the viewer's package does: the page compiled the wasm, and sends each worker the
// module, which it only instantiates. A tile a worker can't decode, or all of them where workers
// don't start, are decoded on the page's thread.

/**
 * Starts the workers: `module` is the page's wasm, `glue` the address of its JS, `script` that of
 * the workers'. Gives what sends them the tiles, or undefined where workers don't start.
 */
export function startTileWorkers(module, glue, script) {
  if (typeof Worker === "undefined") return undefined;
  const count = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
  const workers = [];
  const waiting = new Map();
  let next = 0;
  let broken = false;
  const stop = () => {
    broken = true;
    for (const { resolve } of waiting.values()) resolve(undefined);
    waiting.clear();
  };
  for (let i = 0; i < count; i++) {
    let worker;
    try {
      worker = new Worker(script, { type: "module" });
    } catch {
      break;
    }
    const entry = { worker, busy: 0 };
    worker.onmessage = ({ data }) => {
      if (data.broken) return stop();
      const asked = waiting.get(data.n);
      if (!asked) return;
      waiting.delete(data.n);
      asked.entry.busy--;
      asked.resolve(data.failed ? undefined : data.tile);
    };
    worker.onerror = stop;
    worker.postMessage({ wasm: module, glue });
    workers.push(entry);
  }
  if (workers.length === 0) return undefined;
  return (raster, z, x, y, bytes) => {
    if (broken) return Promise.resolve(undefined);
    const entry = workers.reduce((a, b) => (b.busy < a.busy ? b : a));
    const n = next++;
    entry.busy++;
    return new Promise((resolve) => {
      waiting.set(n, { resolve, entry });
      entry.worker.postMessage({ n, raster, z, x, y, bytes }, [bytes.buffer]);
    });
  };
}
