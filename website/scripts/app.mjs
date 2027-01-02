// The pictures of the whole app on the home and on the page of the server (public/app), in the dark and in the light:
// the web app of apps/app/dist and the pages of the server, served with a library made up for them
// (src/demo/library.rs), driven in a browser without a window.
// `npm run app` takes them all, `npm run app -- flight` those named.
//
// BROWSER names the browser's binary, any one made on Chromium; APP_OUT another folder for the pictures.

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { sleep, tab, withBrowser } from "./browser.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const dist = join(root, "apps/app/dist");
const out = process.env.APP_OUT ?? fileURLToPath(new URL("../public/app", import.meta.url));
const WIDTH = 1440;
const HEIGHT = 900;

/** Each picture: what is clicked one after the other from the app's first page, as points of the window, or a point to
 * scroll at and by how much; in the pages of the server, as selectors */
const SHOTS = {
  // The second flight of the list, a while after its start
  flight: [[130, 264], [800, 872]],
  totals: [],
  map: [[1390, 104]],
};
/** Those of a club's library, for the page of the server. Its own pages are in a smaller window, to be read */
const CLUB_SHOTS = {
  "club-flight": [[130, 264], [800, 872], [264, 99], [430, 600, 3000], [350, 760]],
  "club-members": ["/manage/libraries", "a.row"],
  "club-invite": ["/manage/libraries", "a.row", "[popovertarget=invite]"],
};
const PAGES = [1120, 730];
const THEMES = ["dark", "light"];

/** Starts the demo's server, and gives its address and the cookie of who is signed in */
async function serve(folder, club) {
  const port = await new Promise((done) => {
    const probe = createServer().listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => done(port));
    });
  });
  const command = ["run", "--release", "-q", "-p", "dronerefly-docs", "--bin", "demo-library", "--", folder, `127.0.0.1:${port}`, dist, ...(club ? ["club"] : [])];
  const child = spawn("cargo", command, { cwd: root, stdio: ["ignore", "pipe", "inherit"] });
  const cookie = await new Promise((done, fail) => {
    child.stdout.once("data", (line) => done(String(line).trim().split("=")));
    child.once("exit", () => fail(new Error("The demo's library didn't start")));
  });
  return { child, cookie, address: `http://127.0.0.1:${port}/` };
}

async function take(name, steps, theme, { address, cookie }, port) {
  const inPages = typeof steps[0] === "string";
  const [width, height] = inPages ? PAGES : [WIDTH, HEIGHT];
  const send = await tab(port);
  const picture = async (format, quality) => (await send("Page.captureScreenshot", { format, quality })).data;
  /** Waits until nothing moves: the flight read, the map's tiles there */
  const settled = async () => {
    const end = Date.now() + 30_000;
    let before = "";
    for (let same = 0; same < 4; ) {
      if (Date.now() > end) return console.warn(`${name}, ${theme}: still moving after 30 s`);
      await sleep(400);
      const now = await picture("png");
      same = now === before ? same + 1 : 0;
      before = now;
    }
  };
  const mouse = (type, x, y, buttons) =>
    send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons, clickCount: 1 });

  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
  await send("Storage.clearDataForOrigin", { origin: new URL(address).origin, storageTypes: "all" });
  await send("Network.setCookie", { name: cookie[0], value: cookie[1], url: address });
  await send("Page.navigate", { url: inPages ? new URL(steps.shift(), address).href : address });
  await sleep(inPages ? 500 : 4000);
  await settled();
  for (const step of steps) {
    if (inPages) {
      const clicked = await send("Runtime.evaluate", { expression: `document.querySelector(${JSON.stringify(step)}).click()` });
      if (clicked.exceptionDetails) throw new Error(`${name}: nothing at ${step}`);
      await sleep(500);
      continue;
    }
    const [x, y, down] = step;
    await mouse("mouseMoved", x, y, 0);
    await sleep(100);
    if (down) {
      await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: down });
      await sleep(600);
      continue;
    }
    await mouse("mousePressed", x, y, 1);
    await sleep(60);
    await mouse("mouseReleased", x, y, 0);
    await sleep(name === "map" ? 8000 : 600);
    if (name !== "map") await settled();
  }
  // Away, for no tooltip
  await mouse("mouseMoved", inPages ? 2 : 480, inPages ? height - 2 : 8, 0);
  await sleep(400);
  // The browser hangs on a second capture of the map of all the flights: it is given time instead
  if (name !== "map") await settled();
  writeFileSync(join(out, `${name}-${theme}.webp`), Buffer.from(await picture("webp", 82), "base64"));
  await send("Page.close");
  console.log(`${name}, ${theme}`);
}

const all = [...Object.keys(SHOTS), ...Object.keys(CLUB_SHOTS)];
const asked = process.argv.slice(2);
const unknown = asked.filter((name) => !all.includes(name));
if (unknown.length) throw new Error(`No picture named ${unknown.join(", ")}: ${all.join(", ")}`);
if (!existsSync(join(dist, "index.html"))) throw new Error("The web app isn't built: cargo xtask app");

mkdirSync(out, { recursive: true });
for (const [shots, club] of [[SHOTS, false], [CLUB_SHOTS, true]]) {
  const names = Object.keys(shots).filter((name) => !asked.length || asked.includes(name));
  if (!names.length) continue;
  const folder = mkdtempSync(join(tmpdir(), "refly-demo-"));
  let served;
  try {
    served = await serve(folder, club);
    await withBrowser([WIDTH, HEIGHT], async (port) => {
      // One after the other: a tab behind another isn't drawn
      for (const name of names) {
        for (const theme of THEMES) await take(name, [...shots[name]], theme, served, port);
      }
    });
  } finally {
    served?.child.kill();
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
  }
}
