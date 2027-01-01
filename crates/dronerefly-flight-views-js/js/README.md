# @dronerefly/flight-views

The views of a drone flight log viewer, for your own page: the map in 2D and 3D, the charts and the instruments, each in a canvas you place, all on one clock.

![DroneRefly, the app made of these views: the flight on the satellite map in 3D, its states, its events and its details](https://dronerefly.com/guides/flight.webp)

*[DroneRefly](https://app.dronerefly.com), an app made of these views.*

- **Your layout.** Each view draws in a canvas of your page, sized by your CSS. No menus, nothing saved.
- **One clock.** Play or seek once: every view follows.
- **Every drone.** The views read one format, [`.refly`](https://dronerefly.com/docs/format/), which the logs of DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more become.
- **Fast.** Drawn with WebGPU, else with WebGL 2.

```sh
npm install @dronerefly/flight-views @dronerefly/flight-log
```

## Quick start

From a log the user picks, to a map and a chart:

```js
import { open } from "@dronerefly/flight-log";
import { createViewer } from "@dronerefly/flight-views";

const viewer = await createViewer({ theme: "system" });
viewer.createView("map", document.querySelector("#map"), { threeD: true, colorBy: "battery" });
viewer.createView("chart", document.querySelector("#battery"), { preset: "battery" });

const flight = await open(file); // the log of any drone
await viewer.open(flight);

viewer.play();
```

A viewer holds the flight, the clock and the settings its views share. A timeline of yours drives it:

```js
viewer.on("time", (t) => (scrubber.value = t));
scrubber.oninput = () => viewer.seek(scrubber.valueAsNumber);
```

## The views

| View | What it shows |
|---|---|
| [`map`](https://dronerefly.com/docs/flight-views/map/) | The track over the map or the satellite images, in 2D or over the relief in 3D |
| [`chart`](https://dronerefly.com/docs/flight-views/chart/) | A preset (`height`, `battery`, `speed`, `signal`…), or the channels you choose |
| [`states`](https://dronerefly.com/docs/flight-views/states/) | The flight modes and other states along the flight |
| [`attitude`](https://dronerefly.com/docs/flight-views/attitude/) | The artificial horizon, with the home, the north and the gimbal |
| [`sticks`](https://dronerefly.com/docs/flight-views/sticks/) | What the pilot does |
| [`proximity`](https://dronerefly.com/docs/flight-views/proximity/) | The obstacles around the aircraft |

The options of a view are plain JSON, to save and to create it again as it was. The details, the events and the channels of the flight are data, for your own HTML: see [a flight player](https://dronerefly.com/docs/flight-views/player/).

## `.refly`, one format for every drone

A [`.refly`](https://dronerefly.com/docs/format/) holds a whole flight, with the same names, units and signs whatever the drone. Convert a log once, with [`@dronerefly/flight-log`](https://dronerefly.com/docs/flight-log/) or [the CLI](https://dronerefly.com/docs/cli/), then serve the file as any other:

```js
await viewer.open(await (await fetch("/flights/42.refly")).arrayBuffer());
```

- **Light to load.** Compressed, a 14-minute PX4 log of 38.8 MB is 5.6 MB, or 3.4 MB once `compact`. A DJI log of 348 KB is 91 KB.
- **No server code.** A folder of files is enough: a static host or a bucket.
- **Not only for these views.** It is plain Parquet: DuckDB, pandas and Polars read it too.

## Good to know

- **Map tiles.** By default they come from Esri (satellite), OpenFreeMap (map, buildings) and Mapterhorn (relief), each under its own terms. Give yours in `tiles`; `null` makes no request. The flight itself is sent nowhere, but the tiles asked tell where it was.
- **Backend.** `backend: "webgl"` asks for WebGL where a browser draws badly with WebGPU.
- **Content Security Policy.** A page that has one needs `'wasm-unsafe-eval'` in its `script-src`.
- **Vite 7 and before.** Its development server doesn't find the WebAssembly of a package: [one setting](https://dronerefly.com/docs/flight-log/environments/#vite) solves it. Vite 8 needs nothing.

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [the documentation, with live examples](https://dronerefly.com/docs/flight-views/), [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

@dronerefly/flight-views is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
