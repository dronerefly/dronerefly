// The built package, as a host uses it in Node: `node build.mjs` first.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { logId, open, readHeader } from "./pkg/node.js";

const fixture = (name) => readFile(new URL(`../../tests/fixtures/${name}`, import.meta.url));
const text = (bytes) => new TextDecoder().decode(bytes);
const code = (expected) => (error) => error instanceof Error && error.code === expected;

const spark = async () => open(await fixture("v11_spark.txt"));

test("the local time is left out when asked, and the package's map gives it", async () => {
  const log = await fixture("v11_mavic2enterprise.txt");
  const without = await open(log, { timeZones: false });
  assert.equal(without.meta.utcOffset, null);
  const { meta } = await open(log);
  assert.equal(meta.utcOffset, -7 * 3600);
});

test("a log becomes a flight, and a flight file the same again", async () => {
  const { meta, summary, ...flight } = await spark();
  assert.equal(meta.aircraft.model, "Spark");
  assert.match(meta.id, /^[0-9a-f]{64}$/);
  assert.equal(summary.takeoffs, 1);
  assert.ok(summary.start instanceof Date && summary.end > summary.start);
  assert.deepEqual(Object.keys(flight), []);
  const refly = (await spark()).export("refly");
  assert.equal(text(refly.subarray(0, 4)), "PAR1");
  assert.deepEqual(await readHeader(refly), { meta, summary });
  // From an ArrayBuffer and a File as well
  const buffer = refly.buffer.slice(refly.byteOffset, refly.byteOffset + refly.byteLength);
  assert.deepEqual((await open(buffer)).meta, meta);
  assert.deepEqual((await open(new File([refly], "flight.refly"))).meta, meta);
});

test("the analysis tells the modes and the batteries", async () => {
  const flight = await spark();
  assert.ok(flight.analysis.flightModes[0].time > 60);
  assert.equal(flight.analysis.batteries.length, flight.meta.batteries.length);
  assert.equal(flight.analysis, flight.analysis);
});

test("what a flight holds has the same types in the flight views", async () => {
  const shared = async (folder) => {
    const types = await readFile(new URL(`../${folder}/js/index.d.ts`, import.meta.url), "utf8");
    const [, same] = types.match(/\n\/\/ The same in @dronerefly.*?\n(.*)\n\/\/ The end of what is the same\n/s);
    return same;
  };
  assert.equal(await shared("dronerefly-flight-views-js"), await shared("dronerefly-flight-log-js"));
});

test("the id of a log is that of its flight files", async () => {
  const log = await fixture("v11_spark.txt");
  const { meta } = await spark();
  assert.equal(await logId(log), meta.id);
  assert.equal(await logId(new File([log], "log.txt")), meta.id);
  const shared = (await spark()).export("refly", { compact: true, serials: false });
  assert.equal(await logId(shared), meta.id);
  assert.notEqual(await logId(await fixture("v14_mini4pro.txt")), meta.id);
  await assert.rejects(logId("text"), TypeError);
});

test("a format given is not guessed", async () => {
  const log = await fixture("v11_spark.txt");
  assert.equal((await open(log, { format: "dji" })).meta.aircraft.model, "Spark");
  await assert.rejects(open(log, { format: "px4", name: "spark.txt" }), (error) => {
    return error.code === "damaged" && error.message.includes("spark.txt");
  });
  await assert.rejects(open(log, { format: "excel" }), code("unknown_format"));
});

test("the frames are at the rate asked, of the channels asked", async () => {
  const flight = await spark();
  const { duration } = flight.summary;
  const channels = ["height_above_takeoff", "flight_mode", "wind_speed"];
  for (const rate of [0.1, 1, 5]) {
    const frames = flight.frames({ rate, channels });
    assert.equal(frames.length, Math.floor(duration * rate) + 1);
    assert.deepEqual(Object.keys(frames[1]), ["t", ...channels]);
    assert.ok(Math.abs(frames[1].t - 1 / rate) < 1e-9);
  }
  const second = flight.frames({ rate: 1, channels });
  assert.ok(second.some((frame) => frame.height_above_takeoff > 5));
  assert.ok(second.some((frame) => typeof frame.flight_mode === "string"));
  // One the log doesn't have is there, without values
  assert.ok(second.every((frame) => frame.wind_speed === null));
  // Slower rows are among the faster ones
  const slow = flight.frames({ rate: 0.5, channels });
  assert.deepEqual(slow[3], second[6]);

  const all = flight.frames();
  assert.equal(all.length, Math.floor(duration * 10) + 1);
  assert.ok("latitude" in all[0] && "motors_on" in all[0]);
  assert.deepEqual(flight.frames({ rate: 2, from: 10.2, to: 12 }).map(({ t }) => t), [10.5, 11, 11.5, 12]);
  const { stream } = flight.channels.find(({ id }) => id === "height_above_takeoff");
  assert.ok(flight.frames({ stream }).length > 1000);
  // Never more than the log
  assert.ok(flight.frames({ rate: 1000, channels }).length < duration * 20);
});

test("a series is typed arrays, thinned with its peak kept", async () => {
  const flight = await spark();
  const { t, values } = flight.series("height_above_takeoff");
  assert.ok(t instanceof Float64Array && t.length === values.length && t.length > 1000);
  const thinned = flight.series("height_above_takeoff", { points: 100 });
  assert.ok(thinned.t.length <= 100);
  assert.equal(Math.max(...thinned.values), Math.max(...values));
  assert.equal(flight.series("height_above_takeoff", { rate: 1, to: 9 }).t.length, 10);
});

test("several series share their times, each with its peak", async () => {
  const flight = await spark();
  const channels = ["height_above_takeoff", "velocity_north", "battery_voltage"];
  const whole = flight.series(channels);
  assert.deepEqual(Object.keys(whole.values), channels);
  const { t, values } = flight.series(channels, { points: 100 });
  assert.ok(t instanceof Float64Array && t.length <= 100);
  const highest = (series) => Math.max(...series.filter((value) => !Number.isNaN(value)));
  for (const id of channels) {
    assert.equal(values[id].length, t.length);
    assert.equal(highest(values[id]), highest(whole.values[id]));
  }
  assert.throws(() => flight.series(channels, { points: 5 }), /6 or more/);
  assert.throws(() => flight.series(["height_above_takeoff", "flight_mode"]), RangeError);
});

test("the channels and the events are listed", async () => {
  const flight = await spark();
  const height = flight.channels.find(({ id }) => id === "height_above_takeoff");
  assert.deepEqual([height.kind, height.unit, height.computed], ["number", "m", false]);
  assert.ok(flight.events.some(({ kind }) => kind === "takeoff"));
});

test("what can't be asked is an error that tells it", async () => {
  const flight = await spark();
  assert.throws(() => flight.frames({ rate: 0 }), RangeError);
  assert.throws(() => flight.frames({ channels: ["altitude"] }), /no channel `altitude`/);
  assert.throws(() => flight.frames({ channels: ["events"] }), RangeError);
  assert.throws(() => flight.frames({ stream: "nope" }), /this flight has/);
  assert.throws(() => flight.frames({ rate: "fast" }), TypeError);
  assert.throws(() => flight.series("flight_mode"), RangeError);
  assert.throws(() => flight.export("pdf"), code("unknown_format"));
  // And the flight is still read
  assert.ok(flight.frames({ rate: 1 }).length > 0);
  flight.free();
  flight.free();
  assert.throws(() => flight.frames(), code("freed"));
});

test("a flight becomes a file of each format", async () => {
  const flight = await spark();
  assert.match(text(flight.export("gpx", { name: "Alps" })), /<name>Alps<\/name>/);
  assert.match(text(flight.export("kml")), /<LineString>/);
  assert.match(text(flight.export("csv")), /^time_s,date_time,/);
  const csv = text(flight.export("csv", { rate: 1, channels: ["latitude", "longitude"], from: 5, to: 9 }));
  assert.equal(csv.trim().split("\n").length, 6);
  assert.match(csv, /^time_s,date_time,latitude_deg,longitude_deg\n5\.000,/);
  const { serial } = flight.meta.aircraft;
  assert.ok(serial);
  assert.ok(text(flight.export("geojson")).includes(serial));
  assert.ok(!text(flight.export("geojson", { serials: false })).includes(serial));
  const compact = flight.export("refly", { compact: true });
  assert.ok(compact.length < flight.export("refly").length);
  assert.equal((await readHeader(compact)).meta.rounded, true);
});

test("an encrypted log is read with the keys the host fetches", async () => {
  const log = await fixture("v14_mini4pro.txt");
  const keys = JSON.parse(await fixture("v14_mini4pro.keychains.json"));
  await assert.rejects(open(log), code("keychains_needed"));

  const asked = [];
  const keychains = async (request) => {
    asked.push(request);
    // The first refused, as by DJI for another app's department
    if (asked.length === 1) throw new Error("department refused");
    return keys;
  };
  const { meta } = await open(log, { keychains });
  assert.equal(meta.aircraft.model, "Mini 4 Pro");
  assert.equal(asked.length, 2);
  assert.ok(asked[0].department !== asked[1].department && Array.isArray(asked[0].keychainsArray));

  const offline = async () => {
    throw new Error("offline");
  };
  await assert.rejects(open(log, { keychains: offline }), (error) => {
    return error.code === "keychains_failed" && error.message.includes("offline");
  });
  await assert.rejects(open(log, { keychains: async () => "no" }), code("keychains_failed"));
});

test("a wrong file is an error with its code, and the next file is read", async () => {
  await assert.rejects(open(new TextEncoder().encode("# Notes"), { name: "notes.md" }), code("unknown_format"));
  await assert.rejects(readHeader(new Uint8Array(8)), code("unknown_format"));
  await assert.rejects(open("text"), TypeError);

  // Damaged in the middle: an error, never a promise left pending
  const refly = (await spark()).export("refly");
  for (let at = 100; at < refly.length; at += Math.ceil(refly.length / 40)) {
    const damaged = refly.slice();
    damaged.fill(0xff, at, at + 64);
    await open(damaged).catch((error) => assert.ok(error.code, `${error}`));
  }
  const again = await spark();
  assert.equal(again.meta.aircraft.model, "Spark");
});

test("the dates stay in UTC when the map is missing", () => {
  // In a process of its own, whose package has no map yet
  const script = `
    import { readFile } from "node:fs/promises";
    import { open } from "./pkg/node.js";
    const log = await readFile("../../tests/fixtures/v11_mavic2enterprise.txt");
    const { meta } = await open(log, { timeZones: "/no/such/file" });
    console.log(JSON.stringify(meta.utcOffset));
  `;
  const run = spawnSync(process.execPath, ["--input-type=module", "-e", script], {
    cwd: fileURLToPath(new URL(".", import.meta.url)),
    encoding: "utf8",
  });
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout.trim(), "null");
  assert.match(run.stderr, /no local time/);
});
