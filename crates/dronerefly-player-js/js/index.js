// @dronerefly/player: each view of a flight in a canvas of the page. The wasm loads with the first
// player. The typed API of PLAYER_API.d.ts comes over this in the next step.

import init, * as wasm from "./wasm/dronerefly_player_js.js";

let ready;

/** Starts a player. Rejects with the code "no_gpu" where WebGPU isn't there. */
export async function createPlayer(options) {
  ready ??= init({ module_or_path: new URL("./wasm/dronerefly_player_js_bg.wasm", import.meta.url) });
  await ready;
  return wasm.createPlayer(options);
}
