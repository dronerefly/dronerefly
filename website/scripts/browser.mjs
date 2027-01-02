// A browser without a window, driven by its debugging protocol, for the pictures of the app.
// BROWSER names its binary, any one made on Chromium.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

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

/** A tab, by the browser's debugging protocol */
export async function tab(port) {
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

/** Calls `use` with the port of a browser of this size, in points at two pixels each, then closes it */
export async function withBrowser([width, height], use) {
  const profile = mkdtempSync(join(tmpdir(), "refly-pictures-"));
  const child = spawn(
    browser(),
    ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--force-device-scale-factor=2", `--window-size=${width},${height}`, "--hide-scrollbars", "--no-first-run", "about:blank"],
    { stdio: "ignore" },
  );
  const gone = new Promise((done) => child.once("exit", done));
  try {
    const active = join(profile, "DevToolsActivePort");
    for (let i = 0; i < 100 && !existsSync(active); i++) await sleep(100);
    await sleep(200);
    await use(readFileSync(active, "utf8").split("\n")[0]);
  } finally {
    child.kill();
    await gone;
    rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  }
}
