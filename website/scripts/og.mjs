// The picture of the links to the site (public/og.jpg), as social networks and chats show it: the headline over
// the app, from the guides' picture public/guides/flight.webp. `npm run og`, after `npm run guides`.
//
// BROWSER names the browser's binary, any one made on Chromium.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import sharp from "sharp";

const WIDTH = 1200;
const HEIGHT = 630;

const site = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
const url = (path) => pathToFileURL(site(path)).href;
const logo = readFileSync(site("../.github/logo-dark.svg"), "utf8");

const page = `<!doctype html>
<meta charset="utf-8">
<style>
  @font-face { font-family: "Inter"; src: url("${url("public/fonts/Inter-Variable.ttf")}"); font-weight: 100 900; }
  * { margin: 0; box-sizing: border-box; }
  body { position: relative; width: ${WIDTH}px; height: ${HEIGHT}px; overflow: hidden; background: #161a20; color: #e9ecf2; font-family: "Inter"; }
  header { position: absolute; left: 60px; right: 60px; top: 34px; display: flex; align-items: center; gap: 12px; font-size: 28px; font-weight: 600; }
  header svg { width: 46px; height: 46px; }
  header span { margin-left: auto; font-size: 22px; font-weight: 500; color: #e9ecf2fffa6; }
  h1 { position: absolute; left: 60px; top: 100px; font-size: 61px; line-height: 1; font-weight: 650; letter-spacing: -0.035em; white-space: nowrap; }
  img { position: absolute; left: 60px; top: 194px; width: 1080px; border-radius: 12px; box-shadow: 0 0 0 1px #96b4eb52, 0 0 90px #4a8cf033; }
</style>
<header>${logo}DroneRefly<span>Free and open source</span></header>
<h1>Refly every flight. On your machine.</h1>
<img src="${url("public/guides/flight.webp")}">`;

const browser = [
  process.env.BROWSER,
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
].find((path) => path && existsSync(path));
if (!browser) throw new Error("No browser found: set BROWSER to the binary of one made on Chromium");

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const folder = mkdtempSync(join(tmpdir(), "refly-og-"));
const html = join(folder, "og.html");
writeFileSync(html, page);
const child = spawn(
  browser,
  ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${folder}`, "--no-first-run", "--hide-scrollbars", "about:blank"],
  { stdio: "ignore" },
);
const gone = new Promise((done) => child.once("exit", done));
try {
  const active = join(folder, "DevToolsActivePort");
  for (let i = 0; i < 100 && !existsSync(active); i++) await sleep(100);
  await sleep(200);
  const port = readFileSync(active, "utf8").split("\n")[0];
  const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: "PUT" })).json();
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done) => (socket.onopen = done));
  let last = 0;
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      const id = ++last;
      const answer = ({ data }) => {
        const message = JSON.parse(data);
        if (message.id !== id) return;
        socket.removeEventListener("message", answer);
        if (message.error) fail(new Error(message.error.message));
        else done(message.result);
      };
      socket.addEventListener("message", answer);
      socket.send(JSON.stringify({ id, method, params }));
    });

  // Drawn at twice its size then reduced, for finer text
  await send("Emulation.setDeviceMetricsOverride", { width: WIDTH, height: HEIGHT, deviceScaleFactor: 2, mobile: false });
  await send("Page.navigate", { url: pathToFileURL(html).href });
  await sleep(500);
  const { result } = await send("Runtime.evaluate", {
    expression: `Promise.all([document.fonts.load("16px Inter"), document.querySelector("img").decode()]).then(([fonts]) => fonts.length)`,
    awaitPromise: true,
  });
  if (result.value !== 1) throw new Error("The font or the guides' picture didn't load");
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  await sharp(Buffer.from(data, "base64")).resize(WIDTH, HEIGHT).jpeg({ quality: 88, mozjpeg: true, chromaSubsampling: "4:4:4" }).toFile(site("public/og.jpg"));
} finally {
  child.kill();
  await gone;
  rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
}
