// Copies into public/ what the site takes from the crates, so that it shows the viewer and the fonts
// of the same commit: the app's fonts, and the packages of the viewer and of the conversions.

import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const crates = `${site}../crates`;

mkdirSync(`${site}public/fonts`, { recursive: true });
for (const file of ["Inter-Variable.ttf", "GeistMono-Variable.ttf", "Inter-OFL.txt", "GeistMono-OFL.txt"]) {
  cpSync(`${crates}/dronerefly-viewer/assets/fonts/${file}`, `${site}public/fonts/${file}`);
}

// The packages of the crates, when they were built (`node build.mjs` in each): the tour and the docs'
// examples import them as published, `@dronerefly/viewer` from /viewer, `@dronerefly/convert` from /convert
for (const [folder, crate] of [["viewer", "dronerefly-viewer-js"], ["convert", "dronerefly-convert-js"]]) {
  const pkg = `${crates}/${crate}/pkg`;
  rmSync(`${site}public/${folder}`, { recursive: true, force: true });
  if (existsSync(`${pkg}/index.js`)) {
    cpSync(pkg, `${site}public/${folder}`, { recursive: true });
    console.log(`${folder}: copied from crates/${crate}/pkg`);
  } else {
    console.warn(`${folder}: not built, its views and examples show their fallbacks (node build.mjs in crates/${crate})`);
  }
}
