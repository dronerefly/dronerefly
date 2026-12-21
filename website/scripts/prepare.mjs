// Copies into public/ what the site takes from the crates, so that it shows the viewer and the fonts
// of the same commit: the app's fonts, and the viewer's package when it was built
// (`node build.mjs` in crates/dronerefly-viewer-js). Without the package the page shows its fallbacks.

import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const crates = `${site}../crates`;

mkdirSync(`${site}public/fonts`, { recursive: true });
for (const file of ["Inter-Variable.ttf", "GeistMono-Variable.ttf", "Inter-OFL.txt", "GeistMono-OFL.txt"]) {
  cpSync(`${crates}/dronerefly-viewer/assets/fonts/${file}`, `${site}public/fonts/${file}`);
}

const pkg = `${crates}/dronerefly-viewer-js/pkg`;
rmSync(`${site}public/viewer`, { recursive: true, force: true });
if (existsSync(`${pkg}/index.js`)) {
  cpSync(pkg, `${site}public/viewer`, { recursive: true });
  console.log("viewer: copied from crates/dronerefly-viewer-js/pkg");
} else {
  console.warn("viewer: not built, the page shows its fallbacks (node build.mjs in crates/dronerefly-viewer-js)");
}
