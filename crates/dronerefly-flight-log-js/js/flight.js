// Flights read from logs, whatever loads the files of the package: index.js in a page or a worker,
// node.js in Node.

import init, * as wasm from "./wasm/dronerefly_flight_log_js.js";

/** @param load gives the bytes, or a URL for wasm-bindgen to fetch, of the package's own files */
export function reader(load) {
  let ready;

  /** The wasm, loaded once: again when it failed, as offline */
  function start() {
    ready ??= load.wasm().then((module) => init({ module_or_path: module }));
    return ready.catch((error) => {
      ready = undefined;
      throw error;
    });
  }

  async function open(log, options = {}) {
    const name = String(options.name ?? (isBlob(log) ? log.name : undefined) ?? "this file");
    const bytes = await bytesOf(log);
    await start();
    return freeing(async (free, keep) => {
      const file = free(run(() => new wasm.Log(name, bytes, options.format)));
      const requests = run(() => file.requests());
      const keychains = requests.length > 0 ? await fetchKeychains(requests, options) : undefined;
      const flight = free(run(() => file.import(keychains)));
      if (options.timeZones !== false && flight.needsLocalTime()) {
        await loadTimeZones(options.timeZones);
        run(() => flight.findLocalTime());
      }
      return new Flight(keep(flight));
    });
  }

  /** Once for all flights. Without the map a flight keeps its dates in UTC, which is no error. */
  async function loadTimeZones(from) {
    if (wasm.hasTimeZones()) return;
    try {
      wasm.setTimeZones(await load.timeZones(from));
    } catch (error) {
      console.warn("@dronerefly/flight-log: no local time, as the map of the time zones is missing.", error);
    }
  }

  async function readHeader(refly) {
    const bytes = toBytes(refly);
    await start();
    const { meta, summary } = run(() => wasm.readHeader(bytes));
    return { meta, summary: dated(summary) };
  }

  async function logId(log) {
    const bytes = await bytesOf(log);
    await start();
    return run(() => wasm.logId(bytes));
  }

  return { open, readHeader, logId };
}

const isBlob = (log) => typeof Blob !== "undefined" && log instanceof Blob;

const bytesOf = async (log) => (isBlob(log) ? new Uint8Array(await log.arrayBuffer()) : toBytes(log));

/** A flight in the wasm's memory, freed with this object, or before by `free` */
class Flight {
  #raw;
  #analysis;
  #channels;
  #events;

  constructor(raw) {
    this.#raw = raw;
    this.meta = run(() => raw.meta());
    this.summary = dated(run(() => raw.summary()));
  }

  #open() {
    if (!this.#raw) throw failure("freed", "this flight was freed");
    return this.#raw;
  }

  get analysis() {
    return (this.#analysis ??= run(() => this.#open().analysis()));
  }

  get channels() {
    return (this.#channels ??= run(() => this.#open().channels()));
  }

  get events() {
    return (this.#events ??= run(() => this.#open().events()));
  }

  frames(options) {
    const { t, columns } = run(() => this.#open().frames(options));
    // The objects are all of one shape, which engines keep in little room
    const frames = Array.from(t, (time) => ({ t: time }));
    for (const { id, values, labels, rows } of columns) {
      if (values) {
        for (let i = 0; i < frames.length; i++) {
          frames[i][id] = Number.isNaN(values[i]) ? null : values[i];
        }
      } else {
        for (let i = 0; i < frames.length; i++) frames[i][id] = labels[rows[i]] ?? null;
      }
    }
    return frames;
  }

  series(channel, options) {
    return run(() => {
      const raw = this.#open();
      return Array.isArray(channel)
        ? raw.seriesOf(channel.map(String), options)
        : raw.series(String(channel), options);
    });
  }

  export(format, options) {
    return run(() => this.#open().export(String(format), options));
  }

  free() {
    this.#raw?.free();
    this.#raw = undefined;
  }
}

// `using flight = await open(log)`, where the engine has it
if (Symbol.dispose) Flight.prototype[Symbol.dispose] = Flight.prototype.free;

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

/** Frees what `body` gave to `free` in the wasm's memory, however it ends, but what it keeps */
async function freeing(body) {
  const used = [];
  const keep = (object) => {
    used.splice(used.indexOf(object), 1);
    return object;
  };
  const free = (object) => {
    used.push(object);
    return object;
  };
  try {
    return await body(free, keep);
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
  throw new TypeError("expected a File, a Blob, a Uint8Array or an ArrayBuffer");
}
