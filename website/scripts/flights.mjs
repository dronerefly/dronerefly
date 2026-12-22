// Builds the demo flights of the tour from logs of VTO Inc.'s Drone Forensics Program (MIT, via NIST
// CFReDS): public/flights/<id>.refly for the viewer, and src/data/flights.json, its figures and what
// the docs draw of it (the track, the flight modes).
//
//   LOGS=<folder of the VTO logs, as DF082/…> npm run flights
//
// Read with the CLI: the flight file, the flight's totals (`info --json`) and a CSV of its track and
// flight modes.

import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const logs = process.env.LOGS;
if (!logs) throw new Error("LOGS: the folder of the VTO logs");

const FLIGHTS = {
  df082: "DF082/DJIFlightRecord_2018-11-20_16-27-41.txt",
};

/** The CLI, its standard output as text */
function dronerefly(...args) {
  return execFileSync("cargo", ["run", "--release", "--quiet", "-p", "dronerefly-cli", "--", ...args], {
    cwd: `${site}..`,
    stdio: ["ignore", "pipe", "inherit"],
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });
}

/** The flight file of a log, its totals, and its rows: position and flight mode, 10 a second */
function convert(id, log) {
  const path = join(logs, log);
  dronerefly("convert", path, "-o", `${site}public/flights/${id}.refly`);
  const { summary } = JSON.parse(dronerefly("info", "--json", path));
  const [, ...lines] = dronerefly("convert", path, "-t", "csv", "--channels", "latitude,longitude,flight_mode", "-o", "-").trim().split("\n");
  const rows = lines.map((line) => {
    const [, , latitude, longitude, mode] = line.split(",");
    return { latitude: Number(latitude), longitude: Number(longitude), mode };
  });
  return { summary, rows };
}

/** The track seen from above in a box of 600 × 400 */
function track(rows) {
  const frames = rows.filter((row) => row.latitude && row.longitude);
  const lat = frames.map((f) => f.latitude);
  const lon = frames.map((f) => f.longitude);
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
function modes(rows) {
  const frames = rows.filter((row) => row.mode);
  const out = [];
  let start = 0;
  for (let i = 1; i <= frames.length; i++) {
    if (i === frames.length || frames[i].mode !== frames[start].mode) {
      out.push({ mode: frames[start].mode, share: ((i - start) / frames.length) * 100 });
      start = i;
    }
  }
  return out;
}

const { summary, rows } = convert("df082", FLIGHTS.df082);

const data = {
  df082: {
    duration: summary.duration,
    distance: summary.distanceTraveled,
    maxHeight: summary.maxHeight,
    track: track(rows),
    modes: modes(rows),
  },
};

writeFileSync(`${site}src/data/flights.json`, `${JSON.stringify(data, null, 1)}\n`);
console.log("flights: public/flights/df082.refly, src/data/flights.json");
