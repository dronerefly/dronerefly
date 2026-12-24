# @dronerefly/viewer

Show a drone flight in your page: the map in 2D and 3D, the charts and the instruments, each in a canvas you place, all on one clock.

- **Your layout.** Each view draws in a canvas of your page, sized by your CSS. No menus, nothing saved.
- **One clock.** Play or seek once: every view follows.
- **Fast.** Drawn with WebGPU, else with WebGL 2.

```sh
npm install @dronerefly/viewer
```

## Quick start

```js
import { createViewer } from "@dronerefly/viewer";

const viewer = await createViewer({ theme: "system" });
await viewer.open(await (await fetch("flight.refly")).arrayBuffer());

viewer.createView("map", document.querySelector("#map"), { threeD: true, colorBy: "battery" });
viewer.createView("chart", document.querySelector("#battery"), { preset: "battery" });

viewer.on("time", (t) => (scrubber.value = t));
scrubber.oninput = () => viewer.seek(scrubber.valueAsNumber);
```

## From a log

The viewer reads [`.refly`](https://dronerefly.com/docs/format/) files. [`@dronerefly/flight-log`](https://dronerefly.com/docs/flight-log/) makes them, in the page, from the logs of DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more:

```js
import { open } from "@dronerefly/flight-log";

const flight = await open(file);
await viewer.open(flight.export("refly"));
```

## The views

| View | What it shows |
|---|---|
| [`map`](https://dronerefly.com/docs/viewer/map/) | The track over the map or the satellite images, in 2D or over the relief in 3D |
| [`chart`](https://dronerefly.com/docs/viewer/chart/) | A preset (`height`, `battery`, `speed`, `signal`…), or the channels you choose |
| [`states`](https://dronerefly.com/docs/viewer/states/) | The flight modes and other states along the flight |
| [`attitude`](https://dronerefly.com/docs/viewer/attitude/) | The aircraft in 3D, as it leans |
| [`sticks`](https://dronerefly.com/docs/viewer/sticks/) | What the pilot does |
| [`proximity`](https://dronerefly.com/docs/viewer/proximity/) | The obstacles around the aircraft |

The options of a view are plain JSON, to save and to create it again as it was. The details, the events and the channels of the flight are data, for your own HTML: see [a flight player](https://dronerefly.com/docs/viewer/player/).

## Good to know

- **Map tiles.** They come from our servers unless you give yours in `tiles`; `null` makes no request. The flight itself is sent nowhere.
- **Backend.** `backend: "webgl"` asks for WebGL where a browser draws badly with WebGPU.
- **Content Security Policy.** A page that has one needs `'wasm-unsafe-eval'` in its `script-src`.

## Links

- [Documentation](https://dronerefly.com/docs/viewer/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT. The fonts it draws with, Inter and Geist Mono, are under the SIL Open Font License, in the package.
