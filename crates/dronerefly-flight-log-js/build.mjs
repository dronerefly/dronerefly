// Builds the npm package in pkg/: the wasm, the files of js/ and the map of the time zones.

import { execFileSync } from "node:child_process";
import { cpSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const run = (command, args) => execFileSync(command, args, { cwd: here, stdio: "inherit" });

rmSync(`${here}pkg`, { recursive: true, force: true });
run("wasm-pack", ["build", "--target", "web", "--no-pack", "--no-typescript", "--out-dir", "pkg/wasm", "--profile", "web-release"]);
rmSync(`${here}pkg/wasm/.gitignore`, { force: true });
cpSync(`${here}js`, `${here}pkg`, { recursive: true });
cpSync(`${here}../../LICENSE`, `${here}pkg/LICENSE`);
cpSync(`${here}CHANGELOG.md`, `${here}pkg/CHANGELOG.md`);
run("cargo", ["xtask", "time-zones", `${here}pkg/timezones.tzb`]);

const [, version] = readFileSync(`${here}Cargo.toml`, "utf8").match(/^version = "(.+)"$/m);
const manifest = {
  name: "@dronerefly/flight-log",
  version,
  description: "Drone flight logs (DJI, ArduPilot, PX4, Betaflight, Litchi, Airdata, Parrot, Autel…) read at any rate, and written as .refly, GPX, KML, GeoJSON and CSV",
  type: "module",
  exports: {
    ".": { types: "./index.d.ts", node: "./node.js", default: "./index.js" },
  },
  types: "./index.d.ts",
  sideEffects: false,
  license: "MIT AND ODbL-1.0",
  homepage: "https://dronerefly.com/docs/flight-log/",
  bugs: "https://github.com/dronerefly/dronerefly/issues",
  repository: { type: "git", url: "git+https://github.com/dronerefly/dronerefly.git", directory: "crates/dronerefly-flight-log-js" },
  keywords: ["dji", "ardupilot", "px4", "betaflight", "inav", "litchi", "airdata", "drone", "uav", "telemetry", "flight-log", "gpx"],
  engines: { node: ">=20" },
};
writeFileSync(`${here}pkg/package.json`, `${JSON.stringify(manifest, null, 2)}\n`);
