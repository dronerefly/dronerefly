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
run("cargo", ["xtask", "time-zones", `${here}pkg/timezones.tzb`]);

const [, version] = readFileSync(`${here}Cargo.toml`, "utf8").match(/^version = "(.+)"$/m);
const manifest = {
  name: "@dronerefly/convert",
  version,
  description: "Flight logs (DJI, Litchi, Airdata, DroneDeploy, Parrot, Autel, GUTMA) turned into .refly, GPX, KML, GeoJSON and CSV",
  type: "module",
  exports: {
    ".": { types: "./index.d.ts", node: "./node.js", default: "./index.js" },
  },
  types: "./index.d.ts",
  sideEffects: false,
  license: "MIT AND ODbL-1.0",
  repository: { type: "git", url: "git+https://github.com/dronerefly/dronerefly.git", directory: "crates/dronerefly-convert-js" },
  keywords: ["dji", "drones", "uav", "flight-log", "gpx"],
  engines: { node: ">=20" },
};
writeFileSync(`${here}pkg/package.json`, `${JSON.stringify(manifest, null, 2)}\n`);
