# dronerefly-player-js

The player in JavaScript (`@dronerefly/player`): each view of a flight drawn in a canvas of the host's page, laid out by its CSS. One engine for the page draws every view of every player, on WebGPU.

```js
import { createPlayer } from "@dronerefly/player";

const player = await createPlayer({ theme: "system" });
player.open(new Uint8Array(await (await fetch("flight.refly")).arrayBuffer()));
player.mount(document.querySelector("#map"), "map");
player.mount(document.querySelector("#height"), "chart_height");
player.mount(document.querySelector("#timeline"), "timeline");
```

The player reads only flight files (`.refly`): `@dronerefly/convert` makes them from logs. The typed API of `PLAYER_API.d.ts` is the next step; these classes are those the engine needs.

Build: `node build.mjs` writes the package in `pkg/`, and `node build.mjs --example` the flight of `examples/index.html` too. Serve the crate's folder and open `examples/index.html` in a browser with WebGPU.
