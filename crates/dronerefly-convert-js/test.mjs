// The built package, as a host uses it in Node: `node build.mjs` first.

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { convert, exportFlight, readHeader } from "./pkg/node.js";

const fixture = (name) => readFile(new URL(`../../tests/fixtures/${name}`, import.meta.url));
const text = (bytes) => new TextDecoder().decode(bytes);
const code = (expected) => (error) => error instanceof Error && error.code === expected;

test("the local time is left out when asked, and the package's map gives it", async () => {
  const log = await fixture("v11_mavic2enterprise.txt");
  const without = await convert("log.txt", log, { timeZones: false });
  assert.equal(without.meta.utcOffset, null);
  const { meta } = await convert("log.txt", log);
  assert.equal(meta.utcOffset, -7 * 3600);
});

test("a log becomes a flight file, with what it tells", async () => {
  const { refly, meta, summary } = await convert("spark.txt", await fixture("v11_spark.txt"));
  assert.equal(text(refly.subarray(0, 4)), "PAR1");
  assert.equal(meta.aircraft.model, "Spark");
  assert.match(meta.id, /^[0-9a-f]{64}$/);
  assert.equal(summary.takeoffs, 1);
  assert.ok(summary.start instanceof Date && summary.end > summary.start);
  assert.deepEqual(await readHeader(refly), { meta, summary });
  // A flight file converts too, whatever its name, and an ArrayBuffer does as well
  const buffer = refly.buffer.slice(refly.byteOffset, refly.byteOffset + refly.byteLength);
  assert.deepEqual((await convert("flight", buffer)).meta, meta);
});

test("a flight file becomes a file of each format", async () => {
  const { refly, meta } = await convert("spark.txt", await fixture("v11_spark.txt"));
  assert.match(text(await exportFlight(refly, "gpx", { name: "Alps" })), /<name>Alps<\/name>/);
  assert.match(text(await exportFlight(refly, "kml")), /<LineString>/);
  assert.match(text(await exportFlight(refly, "csv")), /^time_s,date_time,/);
  const { serial } = meta.aircraft;
  assert.ok(serial);
  assert.ok(text(await exportFlight(refly, "geojson")).includes(serial));
  assert.ok(!text(await exportFlight(refly, "geojson", { serials: false })).includes(serial));
  await assert.rejects(exportFlight(refly, "pdf"), code("unknown_format"));
});

test("an encrypted log is read with the keys the host fetches", async () => {
  const log = await fixture("v14_mini4pro.txt");
  const keys = JSON.parse(await fixture("v14_mini4pro.keychains.json"));
  await assert.rejects(convert("mini.txt", log), code("keychains_needed"));

  const asked = [];
  const keychains = async (request) => {
    asked.push(request);
    // The first refused, as by DJI for another app's department
    if (asked.length === 1) throw new Error("department refused");
    return keys;
  };
  const { meta } = await convert("mini.txt", log, { keychains });
  assert.equal(meta.aircraft.model, "Mini 4 Pro");
  assert.equal(asked.length, 2);
  assert.ok(asked[0].department !== asked[1].department && Array.isArray(asked[0].keychainsArray));

  const offline = async () => {
    throw new Error("offline");
  };
  await assert.rejects(convert("mini.txt", log, { keychains: offline }), (error) => {
    return error.code === "keychains_failed" && error.message.includes("offline");
  });
  await assert.rejects(convert("mini.txt", log, { keychains: async () => "no" }), code("keychains_failed"));
});

test("a wrong file is an error with its code, and the next file is read", async () => {
  await assert.rejects(convert("notes.md", new TextEncoder().encode("# Notes")), code("unknown_format"));
  await assert.rejects(readHeader(new Uint8Array(8)), code("unknown_format"));
  await assert.rejects(convert("log.txt", "text"), TypeError);

  // Damaged in the middle: an error, never a promise left pending
  const { refly } = await convert("spark.txt", await fixture("v11_spark.txt"));
  for (let at = 100; at < refly.length; at += Math.ceil(refly.length / 40)) {
    const damaged = refly.slice();
    damaged.fill(0xff, at, at + 64);
    await convert("flight.refly", damaged).catch((error) => assert.ok(error.code, `${error}`));
  }
  const again = await convert("spark.txt", await fixture("v11_spark.txt"));
  assert.equal(again.meta.aircraft.model, "Spark");
});

test("the dates stay in UTC when the map is missing", () => {
  // In a process of its own, whose package has no map yet
  const script = `
    import { readFile } from "node:fs/promises";
    import { convert } from "./pkg/node.js";
    const log = await readFile("../../tests/fixtures/v11_mavic2enterprise.txt");
    const { meta } = await convert("log.txt", log, { timeZones: "/no/such/file" });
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
