// Copies into public/ what the site takes from the crates, so that it shows the viewer and the fonts
// of the same commit: the app's fonts, its example flights, and the packages of the viewer and of the
// conversions.

import { cpSync, existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const crates = `${site}../crates`;

mkdirSync(`${site}public/fonts`, { recursive: true });
for (const file of ["Inter-Variable.ttf", "GeistMono-Variable.ttf", "Inter-OFL.txt", "GeistMono-OFL.txt"]) {
  cpSync(`${crates}/dronerefly-flight-views/assets/fonts/${file}`, `${site}public/fonts/${file}`);
}

// The home's flight is one of the app's examples, and the docs' the first. Those have a picture; the others
// are the guides', which open them in the app.
const examples = `${site}../apps/app/assets/examples`;
mkdirSync(`${site}public/flights`, { recursive: true });
const files = readdirSync(examples);
for (const file of files) {
  const shown = file.endsWith(".refly") && files.includes(file.replace(".refly", ".jpg"));
  if (shown || file.startsWith("LICENSE")) cpSync(`${examples}/${file}`, `${site}public/flights/${file}`);
}

// The packages of the crates, when they were built (`node build.mjs` in each): the tour and the docs'
// examples import them as published, `@dronerefly/flight-views` from /flight-views, `@dronerefly/flight-log` from /flight-log
for (const [folder, crate] of [["flight-views", "dronerefly-flight-views-js"], ["flight-log", "dronerefly-flight-log-js"]]) {
  const pkg = `${crates}/${crate}/pkg`;
  rmSync(`${site}public/${folder}`, { recursive: true, force: true });
  if (existsSync(`${pkg}/index.js`)) {
    cpSync(pkg, `${site}public/${folder}`, { recursive: true });
    console.log(`${folder}: copied from crates/${crate}/pkg`);
  } else {
    console.warn(`${folder}: not built, its views stay empty (node build.mjs in crates/${crate})`);
  }
}
