// Writes src/data/flights.json from the app's example flights (apps/app/assets/examples): the figures
// of each for the home, and what the site draws of the first: its track, its flight modes, and charts of it.
//
//   npm run flights
//
// Read with the CLI: the flight's totals (`info --json`) and a CSV of the channels drawn.

import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));

const FLIGHTS = ["foothills", "rockies", "plains"];
/** The one the site draws */
const DRAWN = "foothills";

const file = (id) => `${site}../apps/app/assets/examples/${id}.refly`;

/** The CLI, its standard output as text */
function dronerefly(...args) {
  return execFileSync("cargo", ["run", "--release", "--quiet", "-p", "dronerefly-cli", "--", ...args], {
    cwd: `${site}..`,
    stdio: ["ignore", "pipe", "inherit"],
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });
}

/** The rows of a flight: position and flight mode, 10 a second */
function rowsOf(id) {
  const csv = dronerefly("convert", file(id), "-t", "csv", "--channels", "latitude,longitude,flight_mode", "-o", "-");
  const [, ...lines] = csv.trim().split("\n");
  return lines.map((line) => {
    const [, , latitude, longitude, mode] = line.split(",");
    return { latitude: Number(latitude), longitude: Number(longitude), mode };
  });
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

/** A chart of a channel over the flight, in a box of 1000 × 100, from 0 to `top`, a value over all of it:
 * nothing is cut. The battery's first records, before its first values, are left out. */
function chart(id, channel, top, unit) {
  const csv = dronerefly("convert", file(id), "-t", "csv", "--rate", "1", "--channels", channel, "-o", "-");
  const rows = csv.trim().split("\n").slice(1).map((line) => line.split(","));
  const values = rows.filter((row) => row[2] !== "").map((row) => [Number(row[0]), Number(row[2])]);
  const known = channel.startsWith("battery") ? values.slice(values.findIndex(([, v]) => v !== 0)) : values;
  const end = values.at(-1)[0];
  const most = Math.max(...known.map(([, v]) => v));
  if (most > top) throw new Error(`${channel}: ${most} is over the chart's top, ${top}`);
  const d = known.map(([t, v]) => `${((t / end) * 1000).toFixed(1)} ${(100 - (v / top) * 100).toFixed(1)}`);
  return {
    d: `M${d.join(" L")}`,
    y: [{ at: 1, label: `0${unit}` }, { at: 0, label: `${top}${unit}` }],
    x: [{ at: 0, label: "0:00" }, { at: 180 / end, label: "3:00" }],
  };
}

const data = {};
for (const id of FLIGHTS) {
  const { summary } = JSON.parse(dronerefly("info", "--json", file(id)));
  data[id] = { duration: summary.duration, distance: summary.distanceTraveled, maxHeight: summary.maxHeight };
  if (id === DRAWN) {
    const rows = rowsOf(id);
    const charts = {
      height: chart(id, "height_above_takeoff", 50, " m"),
      charge: chart(id, "battery_charge_level", 100, "%"),
      current: chart(id, "battery_current", 16, " A"),
    };
    Object.assign(data[id], { track: track(rows), modes: modes(rows), charts });
  }
}

writeFileSync(`${site}src/data/flights.json`, `${JSON.stringify(data, null, 1)}\n`);
console.log("flights: src/data/flights.json");
