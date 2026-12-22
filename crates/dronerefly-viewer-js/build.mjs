// Builds the package in pkg/, and with --example the flight of the example page
// (examples/flight.refly), from a log of the tests.

import { execFileSync } from "node:child_process";
import { cpSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const run = (command, args) => execFileSync(command, args, { cwd: here, stdio: "inherit" });

rmSync(`${here}pkg`, { recursive: true, force: true });
run("wasm-pack", ["build", "--target", "web", "--no-pack", "--no-typescript", "--out-dir", "pkg/wasm", "--profile", "web-release"]);
rmSync(`${here}pkg/wasm/.gitignore`, { force: true });
cpSync(`${here}js`, `${here}pkg`, { recursive: true });
cpSync(`${here}../../LICENSE`, `${here}pkg/LICENSE`);
// The fonts in the wasm come with their licence
for (const font of ["Inter", "GeistMono"]) {
  cpSync(`${here}../dronerefly-viewer/assets/fonts/${font}-OFL.txt`, `${here}pkg/${font}-OFL.txt`);
}

if (process.argv.includes("--example")) {
  const log = `${here}../../tests/fixtures/v11_mavic2enterprise.txt`;
  run("cargo", ["run", "--quiet", "-p", "dronerefly-cli", "--", "convert", log, "-o", `${here}examples/flight.refly`]);
}
