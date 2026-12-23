// The conversions, whatever loads the files of the package: index.js in a page or a worker,
// node.js in Node.

import init, * as wasm from "./wasm/dronerefly_convert_js.js";

/** @param load gives the bytes, or a URL for wasm-bindgen to fetch, of the package's own files */
export function converter(load) {
  let ready;

  /** The wasm, loaded once: again when it failed, as offline */
  function start() {
    ready ??= load.wasm().then((module) => init({ module_or_path: module }));
    return ready.catch((error) => {
      ready = undefined;
      throw error;
    });
  }

  async function convert(name, log, options = {}) {
    const bytes = toBytes(log);
    await start();
    return freeing(async (free) => {
      const file = free(run(() => new wasm.Log(String(name), bytes)));
      const requests = run(() => file.requests());
      const keychains = requests.length > 0 ? await fetchKeychains(requests, options) : undefined;
      const flight = free(run(() => file.import(keychains)));
      if (options.timeZones !== false && flight.needsLocalTime()) {
        await loadTimeZones(options.timeZones);
        run(() => flight.findLocalTime());
      }
      return {
        refly: run(() => flight.refly()),
        meta: flight.meta(),
        summary: dated(flight.summary()),
      };
    });
  }

  /** Once for all flights. Without the map a flight keeps its dates in UTC, which is no error. */
  async function loadTimeZones(from) {
    if (wasm.hasTimeZones()) return;
    try {
      wasm.setTimeZones(await load.timeZones(from));
    } catch (error) {
      console.warn("@dronerefly/convert: no local time, as the map of the time zones is missing.", error);
    }
  }

  async function exportFlight(refly, format, options = {}) {
    const bytes = toBytes(refly);
    await start();
    const { name, serials = true, images = true } = options;
    return run(() => wasm.exportFlight(bytes, format, name, serials, images));
  }

  async function readHeader(refly) {
    const bytes = toBytes(refly);
    await start();
    const { meta, summary } = run(() => wasm.readHeader(bytes));
    return { meta, summary: dated(summary) };
  }

  return { convert, exportFlight, readHeader };
}

/** The keys of an encrypted log: DJI refuses the requests made for another of its apps */
async function fetchKeychains(requests, options) {
  if (!options.keychains) {
    throw failure("keychains_needed", "this log is encrypted: give `keychains` to read it");
  }
  let cause;
  for (const request of requests) {
    try {
      const keychains = await options.keychains(request);
      if (keychains) return keychains;
    } catch (error) {
      cause = error;
    }
  }
  const why = cause?.message ? `: ${cause.message}` : "";
  throw failure("keychains_failed", `the keys of this log couldn't be fetched${why}`, cause);
}

function failure(code, message, cause) {
  return Object.assign(new Error(message, { cause }), { code });
}

/** A panic stops the wasm with an error of its own: the file is one we didn't foresee */
function run(call) {
  try {
    return call();
  } catch (error) {
    if (error instanceof WebAssembly.RuntimeError) {
      throw failure("damaged", "this file can't be read", error);
    }
    throw error;
  }
}

/** Frees what `body` gave to `free` in the wasm's memory, however it ends */
async function freeing(body) {
  const used = [];
  const free = (object) => {
    used.push(object);
    return object;
  };
  try {
    return await body(free);
  } finally {
    for (const object of used.reverse()) {
      try {
        object.free();
      } catch {
        // Held by a call that panicked
      }
    }
  }
}

function dated(summary) {
  const date = (text) => (text === null ? null : new Date(text));
  return { ...summary, start: date(summary.start), end: date(summary.end) };
}

function toBytes(data) {
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  throw new TypeError("expected a Uint8Array or an ArrayBuffer");
}
