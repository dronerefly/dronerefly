// @dronerefly/flight-views: each view of a flight in a canvas of the page, one engine for all. The API of
// index.d.ts, written over the classes of the wasm (src/web/mod.rs), which merge and check the
// options and the settings.

import init, * as wasm from "./wasm/dronerefly_flight_views_js.js";

let ready;

/** Loads the wasm the first time, then starts a viewer. Rejects with "no_gpu" where it can't draw. */
export async function createViewer(options = {}) {
  const { assets, ...settings } = options;
  const folder = assets ? new URL(assets.endsWith("/") ? assets : `${assets}/`, location.href) : new URL("./wasm/", import.meta.url);
  if (!ready) {
    ready = compile(new URL("dronerefly_flight_views_js_bg.wasm", folder)).then(async (module) => {
      await init({ module_or_path: module });
      decodeInWorkers(module);
    });
  }
  await ready;
  return new Viewer(await wasm.createViewer(settings));
}

/**
 * The wasm fetched and compiled once, for the page and its workers alike: they are sent the module,
 * which they only instantiate. Compiled as it comes, but where the server doesn't say it is wasm.
 */
async function compile(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  if (response.headers.get("content-type")?.startsWith("application/wasm")) {
    return WebAssembly.compileStreaming(response);
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

/**
 * The images of the map's tiles decoded in workers, rather than between the frames: a few, each
 * with the wasm. A tile a worker can't decode, or all of them where workers don't start, are
 * decoded on the page's thread, as without them.
 */
function decodeInWorkers(module) {
  if (typeof Worker === "undefined") return;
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
      worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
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
    worker.postMessage({ wasm: module });
    workers.push(entry);
  }
  if (workers.length === 0) return;
  wasm.setTileDecoder((raster, z, x, y, bytes) => {
    if (broken) return Promise.resolve(undefined);
    const entry = workers.reduce((a, b) => (b.busy < a.busy ? b : a));
    const n = next++;
    entry.busy++;
    return new Promise((resolve) => {
      waiting.set(n, { resolve, entry });
      entry.worker.postMessage({ n, raster, z, x, y, bytes }, [bytes.buffer]);
    });
  });
}

class Viewer {
  #raw;
  #listeners = new Map();
  #views = new Map();
  #flight = null;
  /** Changes with each flight: a Flight of another answers no more */
  #generation = 0;

  constructor(raw) {
    this.#raw = raw;
    raw.onEvent((type, value) => this.#heard(type, value));
  }

  #heard(type, value) {
    switch (type) {
      case "change": {
        const [id, options] = value;
        this.#views.get(id)?._changed(options);
        return;
      }
      case "opened":
        return this.#emit("opened", this.#flight);
      case "updated":
        // The flight was completed: its ground came, with channels and figures of its own
        if (!this.#flight) return;
        this.#flight._refresh();
        return this.#emit("updated", this.#flight);
      case "message":
        // The error of something the user asked in a view: the view tells it already
        return console.warn(value);
      case "exportRequested":
        return;
      default:
        this.#emit(type, value);
    }
  }

  #emit(type, value) {
    for (const listener of this.#listeners.get(type) ?? []) {
      try {
        listener(value);
      } catch (error) {
        queueMicrotask(() => { throw error; });
      }
    }
  }

  #call(id, params) {
    return this.#raw.call(id, params);
  }

  async open(flight, options = {}) {
    // A flight of @dronerefly/flight-log, or the bytes of a .refly
    const refly = typeof flight?.export === "function" ? flight.export("refly") : flight;
    this.#raw.open(toBytes(refly), options.utcOffset ?? undefined);
    this.#generation += 1;
    this.#flight = new Flight(this.#raw, () => this.#generation);
    return this.#flight;
  }

  close() {
    this.#raw.close();
    this.#generation += 1;
    this.#flight = null;
  }

  get flight() {
    return this.#flight;
  }

  get backend() {
    return this.#raw.backend;
  }

  play() {
    if (this.#flight) this.#call("playback_play");
  }

  pause() {
    if (this.#flight) this.#call("playback_pause");
  }

  seek(t) {
    if (this.#flight) this.#call("playback_seek", { t });
  }

  step(direction, to = "event") {
    if (!this.#flight) return;
    this.#call(to === "flightMode" ? "playback_step_flight_mode" : "playback_step_event", { direction });
  }

  get time() {
    return this.#raw.time;
  }

  get playing() {
    return this.#raw.playing;
  }

  get speed() {
    return this.#raw.speed;
  }

  set speed(speed) {
    this.#call("playback_set_speed", { speed });
  }

  get selection() {
    return this.#raw.selection;
  }

  set selection(range) {
    if (!this.#flight) return;
    if (range) this.#call("selection_set", { from: range[0], to: range[1] });
    else this.#call("selection_clear");
  }

  createView(kind, canvas, options) {
    const id = this.#raw.mount(canvas, kind, options);
    const view = new (kind === "map" ? MapView : View)(this.#raw, id, kind, canvas, () => this.#views.delete(id));
    this.#views.set(id, view);
    return view;
  }

  get views() {
    return [...this.#views.values()];
  }

  set(settings) {
    this.#raw.set(settings);
  }

  get settings() {
    return this.#raw.settings();
  }

  on(event, listener) {
    const listeners = this.#listeners.get(event) ?? new Set();
    this.#listeners.set(event, listeners);
    listeners.add(listener);
    return () => listeners.delete(listener);
  }

  destroy() {
    this.#raw.destroy();
    this.#raw.free();
    this.#views.clear();
    this.#listeners.clear();
    this.#flight = null;
  }
}

class View {
  #raw;
  #id;
  #gone;
  #listeners = new Set();

  constructor(raw, id, kind, canvas, gone) {
    this.#raw = raw;
    this.#id = id;
    this.#gone = gone;
    this.kind = kind;
    this.canvas = canvas;
  }

  get options() {
    return this.#raw.options(this.#id);
  }

  set(options) {
    this.#raw.setOptions(this.#id, options);
  }

  on(event, listener) {
    if (event !== "change") throw new TypeError(`a view has no event "${event}"`);
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  destroy() {
    this.#raw.unmount(this.#id);
    this.#gone();
  }

  /** @internal */
  _changed(options) {
    for (const listener of this.#listeners) listener(options);
  }

  /** @internal */
  get _id() {
    return this.#id;
  }

  /** @internal */
  get _raw() {
    return this.#raw;
  }
}

class MapView extends View {
  fit() {
    this._raw.fit(this._id);
  }

  zoomBy(factor) {
    this._raw.zoomBy(this._id, factor);
  }
}

/** The most points of a series without `points`: those of a flight of more than half an hour are thinned */
const ALL_POINTS = 20000;

class Flight {
  #raw;
  #generation;
  #mine;
  #summary;
  #channels;
  #available;

  constructor(raw, generation) {
    this.#raw = raw;
    this.#generation = generation;
    this.#mine = generation();
    const { events } = raw.call("event_list", { limit: 1000000 });
    this.events = Object.freeze(events.map((e) => Object.freeze({
      t: e.t, kind: e.kind, severity: e.severity, message: e.message ?? null, count: e.count,
    })));
    this._refresh();
  }

  #call(id, params) {
    if (this.#generation() !== this.#mine) {
      throw Object.assign(new Error("another flight was opened since"), { code: "closed" });
    }
    return this.#raw.call(id, params);
  }

  get summary() {
    return this.#summary;
  }

  get channels() {
    return this.#channels;
  }

  get available() {
    return this.#available;
  }

  at(t) {
    const { values, states } = this.#call("telemetry_at", { t });
    return { ...values, ...states };
  }

  series(channel, options = {}) {
    const params = { channel, max_points: options.points ?? ALL_POINTS };
    if (options.from != null) params.from = options.from;
    if (options.to != null) params.to = options.to;
    const { t, values } = this.#call("channel_values", params);
    return { t: Float64Array.from(t), values: Float64Array.from(values, (v) => v ?? NaN) };
  }

  /** @internal What may change while the flight is open: read again before "updated" */
  _refresh() {
    if (this.#generation() !== this.#mine) return;
    const { meta, summary, analysis } = this.#raw.call("flight_summary");
    this.meta = Object.freeze(flightMeta(meta));
    this.#summary = Object.freeze(flightSummary(summary, analysis));
    const available = this.#raw.available;
    this.#available = Object.freeze({
      views: Object.freeze(available.views),
      charts: Object.freeze(available.charts),
      colorBy: Object.freeze(available.colorBy),
    });
    const { channels } = this.#raw.call("channel_list");
    this.#channels = Object.freeze(channels.map((c) => Object.freeze({
      id: c.id,
      label: c.label,
      description: c.description,
      kind: c.kind === "sampled" ? "number" : c.kind,
      unit: c.unit ?? null,
      precision: c.precision,
      computed: c.computed,
    })));
  }
}

/** The keys in camel case, as JavaScript writes them */
function camel(value) {
  if (Array.isArray(value)) return value.map(camel);
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(Object.entries(value).map(([key, v]) => [key.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase()), camel(v)]));
}

function flightMeta(meta) {
  const { source, reported, ...rest } = camel(meta);
  return { id: source?.sha256 ?? null, format: source?.format ?? null, formatName: source?.formatName ?? null, importer: source?.importer ?? null, ...rest };
}

/** What the file keeps, then what the channels come to */
function flightSummary(summary, analysis) {
  const camelled = { ...camel(summary), ...camel(analysis) };
  const date = (text) => (text == null ? null : new Date(text));
  return { ...camelled, start: date(camelled.start), end: date(camelled.end) };
}

function toBytes(data) {
  if (data instanceof Uint8Array) return data;
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  throw new TypeError("expected a flight, a Uint8Array or an ArrayBuffer");
}
