// The guides' pictures (public/guides): the web app of apps/app/dist, driven in a browser without a window.
// `npm run guides` takes them all, `npm run guides -- play battery` those named.
//
// BROWSER names the browser's binary, any one made on Chromium; GUIDES_OUT another folder for the pictures.

import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const dist = fileURLToPath(new URL("../../apps/app/dist", import.meta.url));
const out = process.env.GUIDES_OUT ?? fileURLToPath(new URL("../public/guides", import.meta.url));
const MARKS = JSON.parse(readFileSync(new URL("../src/components/guides/marks.json", import.meta.url), "utf8"));
const WIDTH = 1280;
const HEIGHT = 720;

const FLIGHT = "?url=examples/rockies.refly";
/** A moment of that flight, on its time bar */
const MIDDLE = [640, 697];

/** The one of the guide "Crash analysis", as its sticks go to the corners */
const TIP_OVER = "?url=examples/tip-over.refly";
const TIPPING = [1195.8, 697];

/** The one of the guide "Find a lost drone", whose log stops on the way home, and its last moment */
const CUT_SHORT = "?url=examples/cut-short.refly";
const END = [1208, 697];

/** The other battery of the guide "Is my battery still good?", in the same drone as the first flight's */
const GOOD_BATTERY = "?url=examples/good-battery.refly";

/** The one of the guide "Why did it come home on its own?", as it turns back */
const CAME_HOME = "?url=examples/came-home.refly";
const TURNING_BACK = [972, 697];

/** The one of the guide "Why didn't it stop?", its sticks let go and still at speed */
const NO_BRAKES = "?url=examples/no-brakes.refly";
const STILL_FAST = [336.1, 697];

/** Each picture: the page it starts from, and the points clicked there one after the other, in points of the
 * window; or dragged, from the first two numbers to the last two;
 * or `{ zoom: [x, y], by }`, turned there with Ctrl held as a pinch does, `by` over 0 to come closer. What it frames is in marks.json, as [left, top, width, height] and a label over it if any: the page
 * draws them again over the picture, to make them glow. */
const SHOTS = {
  open: {},
  examples: {},
  flight: { page: FLIGHT, clicks: [MIDDLE] },
  play: { page: FLIGHT, clicks: [MIDDLE] },
  camera: { page: FLIGHT, clicks: [MIDDLE, [932, 238]] },
  events: { page: FLIGHT, clicks: [[780, 607]] },
  battery: { page: FLIGHT, clicks: [MIDDLE, [290, 60]] },
  menu: { page: FLIGHT, clicks: [MIDDLE, [53, 20]] },
  "tip-end": { page: TIP_OVER, clicks: [END] },
  "tip-sticks": { page: TIP_OVER, clicks: [TIPPING, [518, 60]] },
  // The Flight states' time line, finer than the time bar: the sticks in the corners, not yet on the ground
  "tip-found": { page: TIP_OVER, clicks: [TIPPING, [526, 603]] },
  "tip-battery": { page: TIP_OVER, clicks: [TIPPING, [290, 60]] },
  "lost-end": { page: CUT_SHORT, clicks: [END] },
  "lost-map": { page: CUT_SHORT, clicks: [END, [170, 60]] },
  "lost-position": { page: CUT_SHORT, clicks: [END] },
  "home-when": { page: CAME_HOME, clicks: [TURNING_BACK] },
  // The Data tab, its events alone over it
  "home-why": { page: CAME_HOME, clicks: [TURNING_BACK, [622, 60], [1254, 97]] },
  // The charge alone, its scale stretched where the lines cross
  "home-charge": { page: CAME_HOME, clicks: [TURNING_BACK, [290, 60], [642, 97], [38, 400, 38, 440], [900, 640, 900, 265], [38, 400, 38, 465]] },
  "stop-when": { page: NO_BRAKES, clicks: [STILL_FAST] },
  "stop-why": { page: NO_BRAKES, clicks: [STILL_FAST, [622, 60], [1254, 97]] },
  // The speed alone, closer in time
  "stop-speed": { page: NO_BRAKES, clicks: [STILL_FAST, [170, 60], [1254, 295], { zoom: [656, 400], by: 160 }] },
  "bat-details": { page: FLIGHT, clicks: [[890, 697], [290, 60]] },
  "bat-cells": { page: FLIGHT, clicks: [[890, 697], [290, 60]] },
  "bat-good": { page: GOOD_BATTERY, clicks: [[890, 697], [290, 60]] },
};

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

function browser() {
  const known = [
    process.env.BROWSER,
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ];
  const found = known.find((path) => path && existsSync(path));
  if (!found) throw new Error("No browser found: set BROWSER to the binary of one made on Chromium");
  return found;
}

/** The web app, on a port of its own */
async function serve() {
  const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".jpg": "image/jpeg" };
  const server = createServer((request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
    const file = join(dist, path === "/" ? "index.html" : path);
    if (!existsSync(file)) return response.writeHead(404).end();
    response.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return server;
}

/** A tab, by the browser's debugging protocol */
async function tab(port) {
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done) => (socket.onopen = done));
  const waiting = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    if (!id) return;
    const { done, fail } = waiting.get(id);
    waiting.delete(id);
    if (error) fail(new Error(error.message));
    else done(result);
  };
  return (method, params = {}) =>
    new Promise((done, fail) => {
      waiting.set(++last, { done, fail });
      socket.send(JSON.stringify({ id: last, method, params }));
    });
}

async function take(name, { page = "", clicks = [] }, address, port) {
  const send = await tab(port);
  const value = async (expression) => (await send("Runtime.evaluate", { expression, awaitPromise: true })).result.value;
  const picture = async (format, quality) => (await send("Page.captureScreenshot", { format, quality })).data;
  /** Waits until nothing moves: the flight read, the map's tiles there. */
  const settled = async (most = 30_000) => {
    const end = Date.now() + most;
    let before = "";
    for (let same = 0; same < 4; ) {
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
    if ("zoom" in step) {
      const [x, y] = step.zoom;
      await mouse("mouseMoved", x, y, 0);
      await send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: -step.by, modifiers: 2 });
      await settled();
      continue;
    }
    const [x, y, toX = x, toY = y] = step;
    await mouse("mouseMoved", x, y, 0);
    await sleep(100);
    await mouse("mousePressed", x, y, 1);
    await sleep(60);
    if (toX !== x || toY !== y) {
      for (let step = 1; step <= 20; step++) {
        await mouse("mouseMoved", x + ((toX - x) * step) / 20, y + ((toY - y) * step) / 20, 1);
        await sleep(20);
      }
    }
    await mouse("mouseReleased", toX, toY, 0);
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
if (!existsSync(join(dist, "index.html"))) throw new Error("The web app isn't built: trunk build in apps/app");

mkdirSync(out, { recursive: true });
const server = await serve();
const profile = mkdtempSync(join(tmpdir(), "refly-guides-"));
const child = spawn(
  browser(),
  ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--force-device-scale-factor=2", `--window-size=${WIDTH},${HEIGHT + 90}`, "--hide-scrollbars", "--no-first-run", "about:blank"],
  { stdio: "ignore" },
);
const gone = new Promise((done) => child.once("exit", done));
try {
  const active = join(profile, "DevToolsActivePort");
  for (let i = 0; i < 100 && !existsSync(active); i++) await sleep(100);
  await sleep(200);
  const port = readFileSync(active, "utf8").split("\n")[0];
  const address = `http://127.0.0.1:${server.address().port}/`;
  // One after the other: a tab behind another isn't drawn
  for (const name of asked.length ? asked : Object.keys(SHOTS)) await take(name, SHOTS[name], address, port);
} finally {
  child.kill();
  await gone;
  server.close();
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
}
