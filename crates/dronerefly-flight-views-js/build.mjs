// Builds the package in pkg/, and with --example the flight of the example page
// (examples/flight.refly), from a log of the tests.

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
// The fonts in the wasm come with their licence
for (const font of ["Inter", "GeistMono"]) {
  cpSync(`${here}../dronerefly-flight-views/assets/fonts/${font}-OFL.txt`, `${here}pkg/${font}-OFL.txt`);
}

const [, version] = readFileSync(`${here}Cargo.toml`, "utf8").match(/^version = "(.+)"$/m);
const manifest = {
  name: "@dronerefly/flight-views",
  version,
  description: "Drone flight log viewer as views for your page: the map in 2D and 3D, charts and instruments, each in a canvas, on one clock",
  type: "module",
  exports: {
    ".": { types: "./index.d.ts", default: "./index.js" },
  },
  types: "./index.d.ts",
  license: "MIT AND OFL-1.1",
  homepage: "https://dronerefly.com/docs/flight-views/",
  bugs: "https://github.com/dronerefly/dronerefly/issues",
  repository: { type: "git", url: "git+https://github.com/dronerefly/dronerefly.git", directory: "crates/dronerefly-flight-views-js" },
  keywords: ["flight-log", "viewer", "drone", "uav", "dji", "map", "3d", "charts", "telemetry", "replay", "webgpu"],
};
writeFileSync(`${here}pkg/package.json`, `${JSON.stringify(manifest, null, 2)}\n`);

if (process.argv.includes("--example")) {
  const log = `${here}../../tests/fixtures/v11_mavic2enterprise.txt`;
  run("cargo", ["run", "--quiet", "-p", "dronerefly", "--", "convert", log, "-o", `${here}examples/flight.refly`]);
}
