# dronerefly-player-js

The player in JavaScript (`@dronerefly/player`): each view of a flight drawn in a canvas of the host's page, laid out by its CSS. One engine for the page draws every view of every player, on WebGPU.

```js
import { createPlayer } from "@dronerefly/player";

const player = await createPlayer({ theme: "system", shortcuts: true });
const flight = await player.open(await (await fetch("flight.refly")).arrayBuffer());
const map = player.mount(document.querySelector("#map"), "map", { threeD: true, hud: { legend: false } });
player.mount(document.querySelector("#battery"), "chart", { preset: "battery" });
player.mount(document.querySelector("#timeline"), "timeline");
player.on("time", (t) => (clock.textContent = t.toFixed(1)));
map.on("change", (options) => save(options));
```

The API is that of `js/index.d.ts`: a player has the flight, the clock and the settings; a view its canvas and its options, plain JSON to mount it again as it was; a flight is data, for a host that shows it in its own HTML. The player reads only flight files (`.refly`): `@dronerefly/convert` makes them from logs. `PLAYER_API.d.ts`, at the root, is the whole API to come.

Build: `node build.mjs` writes the package in `pkg/`, and `node build.mjs --example` the flight of `examples/index.html` too. Serve the crate's folder and open `examples/index.html` in a browser with WebGPU.
