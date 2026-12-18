# dronerefly-viewer-js

The viewer in JavaScript (`@dronerefly/viewer`): each view of a flight drawn in a canvas of the host's page, laid out by its CSS. One engine for the page draws every view of every viewer, on WebGPU, else on WebGL 2: there, in one canvas off the page, each view's image then going into its own canvas. `backend: "webgl"` asks for WebGL where a browser draws badly with WebGPU.

```js
import { createViewer } from "@dronerefly/viewer";

const viewer = await createViewer({ theme: "system", shortcuts: true });
const flight = await viewer.open(await (await fetch("flight.refly")).arrayBuffer());
const map = viewer.createView("map", document.querySelector("#map"), { threeD: true, colorBy: "battery" });
viewer.createView("chart", document.querySelector("#battery"), { preset: "battery" });
viewer.on("time", (t) => (scrubber.value = t));
scrubber.oninput = () => viewer.seek(scrubber.valueAsNumber);
map.on("change", (options) => save(options));
```

The API is that of `js/index.d.ts`: a viewer has the flight, the clock and the settings; a view its canvas and its options, plain JSON to create it again as it was; a flight is data, for a host that writes its details, its events and its timeline in its own HTML. The viewer reads only flight files (`.refly`): `@dronerefly/convert` makes them from logs. `VIEWER_API.d.ts`, at the root, is the whole API to come.

A chart draws one of the presets, retouched or not, or the host's own lines, never both: `{ lines: ["height_above_takeoff", { channel: "battery_charge_level", style: "area" }] }` draws the height on the left scale and the charge on the right one.

The images of the map's tiles are decoded in a few workers of the page (`worker.js`, beside `index.js`), each with the wasm: the frames of a turning map no longer wait for them. Where workers don't start, a strict Content Security Policy for one, they are decoded on the page's thread as before.

Build: `node build.mjs` writes the package in `pkg/`, with the licences of the fonts it draws with, and `node build.mjs --example` the flight of `examples/index.html` too. Serve the crate's folder and open `examples/index.html`: its menu `webgpu`/`webgl` reloads it drawn with the other (`?backend=webgl`).
