// The guides' pictures (public/guides): the web app of apps/app/dist, driven in a browser without a window.
// `npm run guides` takes them all, `npm run guides -- play battery` those named.
//
// TUNING_LOG is the Blackbox log of the guide "Tune your quad", whose pictures are skipped without it.
// BROWSER names the browser's binary, any one made on Chromium; GUIDES_OUT another folder for the pictures.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { basename, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { sleep, tab, withBrowser } from "./browser.mjs";

const dist = fileURLToPath(new URL("../../apps/app/dist", import.meta.url));
const out = process.env.GUIDES_OUT ?? fileURLToPath(new URL("../public/guides", import.meta.url));
const MARKS = JSON.parse(readFileSync(new URL("../src/components/guides/marks.json", import.meta.url), "utf8"));
const WIDTH = 1280;
const HEIGHT = 720;

/** The list of flights closed, for the panels to have all the room */
const HIDE_LIST = [267, 60];
/** The tabs, once it is closed */
const PATH = [126, 101];
const BATTERY = [209, 101];
const PILOTING = [398, 101];
const DATA = [482, 101];
/** The far right of the time bar: the last moment */
const END = [1268, 675];

/** A flight of the app's examples, without the list */
const example = (name, ...clicks) => ({ page: `?url=examples/${name}.refly`, clicks: [HIDE_LIST, ...clicks] });

/** The one of the first page, opened from there as the guide "Replay your first flight" does */
const ROCKIES = [640, 450];
const MIDDLE = [700, 675];

/** The moments of the guides, on the time bar: "Crash analysis", as the sticks go to the corners and just before */
const TIPPING = [1257, 675];
const STILL_IN_AIR = [1254.1, 675];
/** "Why did it come home on its own?", as it turns back */
const TURNING_BACK = [1028.5, 675];
/** "Why didn't it stop?", as it leaves P-GPS, then with the sticks let go and still at speed */
const NO_COMPASS = [345, 675];
const STILL_FAST = [378, 675];

/** A Blackbox log of a Betaflight quad, for the guide "Tune your quad": not in the repository */
const TUNING_LOG = process.env.TUNING_LOG;
const tuning = (...clicks) => ({ page: `?url=log/${basename(TUNING_LOG ?? "")}`, clicks: [HIDE_LIST, ...clicks], needs: TUNING_LOG });

/** Each picture: the page it starts from, and the points clicked there one after the other, in points of the window;
 * or `{ scroll: [x, y], by }`, scrolled there; or `{ zoom: [x, y], by }`, turned there with Ctrl held as a pinch does,
 * `by` over 0 to come closer. `blinks` when something never stops moving, as a cursor. What it frames is in
 * marks.json, as [left, top, width, height] and a label over it if any: the page draws them again over the picture,
 * to make them glow. */
const SHOTS = {
  open: {},
  examples: {},
  flight: { clicks: [ROCKIES, [760, 675]] },
  play: { clicks: [ROCKIES, HIDE_LIST, MIDDLE] },
  camera: { clicks: [ROCKIES, HIDE_LIST, MIDDLE, [807, 141]] },
  events: { clicks: [ROCKIES, HIDE_LIST, [700, 585]] },
  battery: { clicks: [ROCKIES, HIDE_LIST, MIDDLE, BATTERY] },
  add: { clicks: [ROCKIES, [760, 675]] },
  "tip-end": example("tip-over", END),
  "tip-sticks": example("tip-over", TIPPING, PILOTING),
  "tip-found": example("tip-over", STILL_IN_AIR),
  "tip-battery": example("tip-over", TIPPING, BATTERY),
  "lost-end": example("cut-short", END),
  "lost-map": example("cut-short", END, PATH),
  "lost-position": example("cut-short", END, { scroll: [1090, 500], by: 420 }),
  "home-when": example("came-home", TURNING_BACK),
  "home-why": example("came-home", TURNING_BACK, DATA),
  // The charge alone, closer in time
  "home-charge": example("came-home", TURNING_BACK, BATTERY, [608, 141], { zoom: [985, 500], by: 300 }),
  "stop-when": example("no-brakes", STILL_FAST),
  "stop-why": example("no-brakes", NO_COMPASS, DATA),
  // The speed alone, closer in time
  "stop-speed": example("no-brakes", STILL_FAST, PATH, [1267, 310], { zoom: [200, 400], by: 700 }),
  "bat-details": example("rockies", [1000, 675], BATTERY),
  "bat-cells": example("rockies", [1000, 675], BATTERY),
  "bat-good": example("good-battery", [1000, 675], BATTERY),
  "server-connect": { clicks: [ROCKIES, [75, 60], [98, 139]], blinks: true },
  "tune-filters": tuning(MIDDLE, [209, 101]),
  "tune-pids": tuning(MIDDLE, [303, 101]),
  "tune-motors": tuning(MIDDLE, [385, 101]),
};

/** The web app, on a port of its own */
async function serve() {
  const types = { ".css": "text/css", ".json": "application/json", ".png": "image/png", ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".jpg": "image/jpeg" };
  const server = createServer((request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
    const file = TUNING_LOG && path === `/log/${basename(TUNING_LOG)}` ? TUNING_LOG : join(dist, path === "/" ? "index.html" : path);
    if (!existsSync(file)) return response.writeHead(404).end();
    response.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return server;
}

async function take(name, { page = "", clicks = [], blinks }, address, port) {
  const send = await tab(port);
  const value = async (expression) => (await send("Runtime.evaluate", { expression, awaitPromise: true })).result.value;
  const picture = async (format, quality) => (await send("Page.captureScreenshot", { format, quality })).data;
  /** Waits until nothing moves: the flight read, the map's tiles there. */
  const settled = async (most = blinks ? 6_000 : 30_000) => {
    const end = Date.now() + most;
    let before = "";
    for (let same = 0; same < 4; ) {
      if (Date.now() > end && blinks) return;
      if (Date.now() > end) throw new Error(`${name}: still moving after ${most / 1000} s`);
      await sleep(500);
      const now = await picture("png");
      same = now === before ? same + 1 : 0;
      before = now;
    }
  };
  const mouse = (type, x, y, pressed) =>
    send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons: pressed, clickCount: 1 });

  // The window as tall as its page needs, whatever the browser's own bars take of it
  const { windowId, bounds } = await send("Browser.getWindowForTarget");
  const height = bounds.height + HEIGHT - (await value("innerHeight"));
  await send("Browser.setWindowBounds", { windowId, bounds: { width: WIDTH, height } });

  // As on a first visit: the app keeps the tab left open
  await send("Storage.clearDataForOrigin", { origin: new URL(address).origin, storageTypes: "all" });
  await send("Page.navigate", { url: address + page });
  await sleep(2500);
  await settled();
  for (const step of clicks) {
    if ("scroll" in step) {
      const [x, y] = step.scroll;
      await mouse("mouseMoved", x, y, 0);
      await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: step.by });
      await settled();
      continue;
    }
    if ("zoom" in step) {
      const [x, y] = step.zoom;
      await mouse("mouseMoved", x, y, 0);
      await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -step.by, modifiers: 2 });
      await settled();
      continue;
    }
    const [x, y] = step;
    await mouse("mouseMoved", x, y, 0);
    await sleep(100);
    await mouse("mousePressed", x, y, 1);
    await sleep(60);
    await mouse("mouseReleased", x, y, 0);
    await sleep(300);
    await settled();
  }
  // Away, for no tooltip
  await mouse("mouseMoved", 640, 2, 0);
  await sleep(400);
  await settled();
  const marks = MARKS[name];
  if (marks) {
    const frames = marks.map(([left, top, width, height, label]) => {
      const named = label
        ? `<b style="position:absolute;left:-2.5px;bottom:calc(100% + 6px);padding:5px 12px;border-radius:8px;background:#ffb020;color:#111;font:700 17px/1.2 system-ui,sans-serif;white-space:nowrap;box-shadow:0 0 0 2px #0008">${label}</b>`
        : "";
      return `<div style="position:fixed;left:${left}px;top:${top}px;width:${width}px;height:${height}px;box-sizing:border-box;border:2.5px solid #ffb020;border-radius:8px;box-shadow:0 0 0 2px #0008">${named}</div>`;
    });
    await value(`document.body.insertAdjacentHTML("beforeend", ${JSON.stringify(frames.join(""))}); new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))`);
  }
  writeFileSync(join(out, `${name}.webp`), Buffer.from(await picture("webp", 82), "base64"));
  console.log(name);
}

const asked = process.argv.slice(2);
const unknown = asked.filter((name) => !(name in SHOTS));
if (unknown.length) throw new Error(`No picture named ${unknown.join(", ")}: ${Object.keys(SHOTS).join(", ")}`);
if (!existsSync(join(dist, "index.html"))) throw new Error("The web app isn't built: cargo xtask app");

mkdirSync(out, { recursive: true });
const server = await serve();
try {
  const address = `http://127.0.0.1:${server.address().port}/`;
  // One after the other: a tab behind another isn't drawn
  await withBrowser([WIDTH, HEIGHT + 90], async (port) => {
    const all = Object.keys(SHOTS).filter((name) => !("needs" in SHOTS[name]) || SHOTS[name].needs);
    for (const name of asked.length ? asked : all) await take(name, SHOTS[name], address, port);
  });
} finally {
  server.close();
}
