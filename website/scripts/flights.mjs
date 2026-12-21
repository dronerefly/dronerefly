// Builds the demo flights of the tour from logs of VTO Inc.'s Drone Forensics Program (MIT, via NIST
// CFReDS): public/flights/<id>.refly for the viewer, and src/data/flights.json, the drawings shown while
// the viewer loads or where it can't draw (the track, a few series, the flight modes).
//
//   LOGS=<folder of the VTO logs, as DF082/…> npm run flights
//
// A DJI log: its series are read from the CLI's JSON of the log.

import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const logs = process.env.LOGS;
if (!logs) throw new Error("LOGS: the folder of the VTO logs");

const FLIGHTS = {
  df082: "DF082/DJIFlightRecord_2018-11-20_16-27-41.txt",
};

const tmp = mkdtempSync(join(tmpdir(), "flights-"));

function convert(id, log) {
  const json = join(tmp, `${id}.json`);
  execFileSync(
    "cargo",
    ["run", "--release", "--quiet", "-p", "dronerefly-cli", "--", join(logs, log), "--refly", `${site}public/flights/${id}.refly`, "-o", json],
    { cwd: `${site}..`, stdio: "inherit" },
  );
  return JSON.parse(readFileSync(json, "utf8")).frames.filter((f) => f.osd.flyTime != null);
}

/** A line of `values` over the frames in a box of `width` × `height`, about `points` long */
function line(values, { width = 600, height = 120, pad = 4, min, max, points = 110 } = {}) {
  const lo = min ?? Math.min(...values);
  const hi = max ?? Math.max(...values);
  const step = Math.max(1, Math.floor(values.length / points));
  const out = [];
  for (let i = 0; i < values.length; i += step) {
    const x = pad + (i / (values.length - 1)) * (width - 2 * pad);
    const y = height - pad - ((values[i] - lo) / (hi - lo || 1)) * (height - 2 * pad);
    out.push(`${Math.round(x)} ${Math.round(y)}`);
  }
  return `M${out.join(" L")}`;
}

/** The track seen from above in a box of 600 × 400 */
function track(frames) {
  const lat = frames.map((f) => f.osd.latitude);
  const lon = frames.map((f) => f.osd.longitude);
  const k = Math.cos((lat[0] * Math.PI) / 180);
  const x = lon.map((l) => (l - Math.min(...lon)) * k);
  const y = lat.map((l) => l - Math.min(...lat));
  const s = Math.min(560 / Math.max(...x), 360 / Math.max(...y));
  const step = Math.max(1, Math.floor(frames.length / 160));
  const out = [];
  for (let i = 0; i < frames.length; i += step) out.push(`${Math.round(20 + x[i] * s)} ${Math.round(380 - y[i] * s)}`);
  return `M${out.join(" L")}`;
}

/** The share of the flight in each flight mode, in order */
function modes(frames) {
  const out = [];
  let start = 0;
  for (let i = 1; i <= frames.length; i++) {
    if (i === frames.length || frames[i].osd.flycState !== frames[start].osd.flycState) {
      out.push({ mode: frames[start].osd.flycState, share: ((i - start) / frames.length) * 100 });
      start = i;
    }
  }
  return out;
}

const a = convert("df082", FLIGHTS.df082);
const n = (v) => v ?? 0;

const data = {
  df082: {
    duration: a.length / 10,
    distance: n(a.at(-1).osd.mileage),
    maxHeight: Math.max(...a.map((f) => f.osd.height)),
    track: track(a),
    series: {
      height: line(a.map((f) => f.osd.height)),
      speed: line(a.map((f) => n(f.osd.hSpeed))),
      battery: line(a.map((f) => n(f.battery.chargeLevel)), { min: 0, max: 100 }),
      signal: line(a.map((f) => n(f.rc.downlinkSignal)), { min: 0, max: 100 }),
      satellites: line(a.map((f) => n(f.osd.gpsNum)), { min: 0, max: 20 }),
      pitchStick: line(a.map((f) => n(f.rc.elevatorNormalized)), { min: -1, max: 1 }),
      rollStick: line(a.map((f) => n(f.rc.aileronNormalized)), { min: -1, max: 1 }),
      gimbal: line(a.map((f) => n(f.gimbal.pitch))),
      cellDeviation: line(a.map((f) => n(f.battery.cellVoltageDeviation)), { min: 0, max: 0.1 }),
      distance: line(a.map((f) => n(f.osd.mileage))),
      voltage: line(a.map((f) => n(f.battery.voltage))),
      current: line(a.map((f) => n(f.battery.current))),
      pitch: line(a.map((f) => n(f.osd.pitch))),
      roll: line(a.map((f) => n(f.osd.roll))),
    },
    // Taller, for the forensic chapter
    speed: line(a.map((f) => n(f.osd.hSpeed)), { height: 160 }),
    height: line(a.map((f) => f.osd.height), { height: 160 }),
    modes: modes(a),
  },
};

writeFileSync(`${site}src/data/flights.json`, `${JSON.stringify(data, null, 1)}\n`);
console.log("flights: public/flights/df082.refly, src/data/flights.json");
