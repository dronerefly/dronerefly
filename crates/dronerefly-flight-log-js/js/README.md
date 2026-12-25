# @dronerefly/flight-log

Read the flight log of any drone in JavaScript: its values at the rate you choose, its events, its totals, and a GPX, KML, GeoJSON, CSV or `.refly` file of the flight.

- **One API for every drone.** DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more give the same channels, in the same units.
- **One small file for every flight.** Any log becomes a [`.refly`](#refly-one-format-for-every-drone), an open format in Parquet, often a quarter of the log's size or less.
- **Runs where the log is.** In a page, a worker or Node, as WebAssembly. The log is never uploaded.
- **Typed.** The channels you ask for are the fields you get.

```sh
npm install @dronerefly/flight-log
```

## Quick start

```js
import { open } from "@dronerefly/flight-log";

const flight = await open(file); // a File, or the bytes of one

flight.meta.aircraft.model; // "Mini 4 Pro"
flight.summary.maxHeight; // 118.6, in meters

// A row a second
const frames = flight.frames({
  rate: 1,
  channels: ["latitude", "longitude", "height_above_takeoff", "flight_mode"],
});
// [{ t: 0, latitude: 45.8992, longitude: 6.1294, height_above_takeoff: 0, flight_mode: "P-GPS" }, …]

const gpx = flight.export("gpx"); // a Uint8Array
```

In Node, give the bytes: `await open(await readFile("flight.txt"))`.

## `.refly`, one format for every drone

Every log becomes the same file: a [`.refly`](https://dronerefly.com/docs/format/), where each channel has one name, one unit and one sign, whatever the drone or the app. Write your code once, for this format, and it works with all of them.

- **Small.** A flight is stored by column and compressed: a fraction of the log, and far less than a CSV.
- **Smaller still.** `compact: true` rounds the values to the precision of the sensors. Without it, they are the log's to the last digit.
- **Open.** It is a plain Parquet file: DuckDB, pandas and Polars read it without this library. The [specification](https://dronerefly.com/docs/format/) is public.
- **Traceable.** It keeps the SHA-256 of the log it was made from.

| Log | Original | `.refly` | `compact: true` |
|---|---|---|---|
| PX4, 14 min | 38.8 MB | 5.6 MB (14 %) | 3.4 MB (9 %) |
| ArduPilot, 6 min 30 s | 6.6 MB | 605 KB (9 %) | 397 KB (6 %) |
| DJI, 3 min 24 s | 348 KB | 91 KB (26 %) | 78 KB (22 %) |
| Betaflight Blackbox, 3 min 30 s | 659 KB | 420 KB (64 %) | 360 KB (55 %) |

Real flights, the percents being of the original log: [how they were measured](https://dronerefly.com/docs/format/file/#size). A `.refly` holds the channels of the format, not all that an autopilot writes for its developers: keep the logs you may need whole.

[`@dronerefly/flight-views`](https://dronerefly.com/docs/flight-views/) draws it: the map in 3D, the charts and the instruments.

## Supported logs

| From | What | Files | `format` |
|---|---|---|---|
| DJI | Flight records of DJI Fly, DJI GO, DJI Pilot and the apps built on DJI's SDK, as Dronelink: [their keys](#encrypted-dji-logs) are needed since version 13 | `.txt` | `dji` |
| ArduPilot | DataFlash logs of Copter, Plane, Rover and Sub | `.bin`, `.log` | `ardupilot` |
| PX4 | ULog files of multicopters, planes, VTOLs and rovers | `.ulg` | `px4` |
| Betaflight, INAV | Blackbox logs, with or without a GPS | `.bbl`, `.bfl`, `.txt` | `blackbox` |
| Parrot | Flights of Parrot's apps | `.pud`, `.json` | `parrot` |
| Autel | Flight logs of Autel's apps | `autel_*`, with or without `.bin` | `autel` |
| Litchi | Flight logs of the app | `.csv` | `litchi` |
| Airdata | Flights exported in CSV | `.csv` | `airdata` |
| DroneDeploy | Flight logs of the app | `.log` | `dronedeploy` |
| GUTMA | The open exchange format, as Parrot and senseFly write it | `.gutma`, `.json` | `gutma` |
| Refly | The flight file of DroneRefly | `.refly` | `refly` |

The format is found from the file. When you know it, `open(log, { format: "px4" })` guesses nothing.

## The flight

| | |
|---|---|
| `meta` | The aircraft, its batteries, cameras and gimbals, the app, the place, the time zone |
| `summary` | The start and end, duration, distance, heights, speeds, photos and warnings |
| `analysis` | The highest altitude, the time in each flight mode, what each battery went through, how far a full charge goes |
| `channels` | What the log has: the id, the unit and the description of each channel |
| `events` | The takeoffs, landings, warnings, photos and changes of mode, in order |
| `frames(options?)` | Rows of values, at a rate or as recorded |
| `series(channels, options?)` | One channel or several, as typed arrays |
| `export(format, options?)` | A `refly`, `gpx`, `kml`, `geojson` or `csv` file |

### Rows at any rate

`rate` is in rows a second: `10` by default, `1`, or `0.1` for one every ten seconds. A row has the values at its time: a lower rate takes fewer rows, it doesn't average them. `from` and `to` keep a part of the flight, in seconds.

The channels are [those of the Refly format](https://dronerefly.com/docs/format/channels/). One the log doesn't have is `null`.

### Curves for a chart

```js
const { t, values } = flight.series(["height_above_takeoff", "battery_voltage"], { points: 1000 });
values.battery_voltage; // a Float64Array, as long as t
```

`points` thins a long flight and keeps the lowest and the highest value of each curve.

### Files

```js
flight.export("csv", { rate: 1, channels: ["latitude", "longitude"] });
flight.export("refly", { compact: true }); // the whole flight, smaller
flight.export("refly", { serials: false, images: false }); // to share it
```

## Lists of flights

```js
import { logId, readHeader } from "@dronerefly/flight-log";

const { meta, summary } = await readHeader(refly); // without reading the rest of the file
const made = meta.id === (await logId(file)); // whether this .refly was made from this log
```

`logId` is the SHA-256 of a log, which its `.refly` files keep: it tells a log you already have.

## Encrypted DJI logs

DJI encrypts its logs since version 13. Their keys come from DJI's API, with an API key that must stay on your server:

```js
const flight = await open(file, {
  keychains: async (request) => {
    const response = await fetch("/keychains", { method: "POST", body: JSON.stringify(request) });
    if (!response.ok) throw new Error(`keychains: ${response.status}`);
    return response.json(); // the `data` of DJI's answer
  },
});
```

Only this request leaves the page, not the log. [The guide](https://dronerefly.com/docs/flight-log/dji/) has the server's side.

## Good to know

- **Local time.** Few logs tell it: it is found from the takeoff, with a map of the time zones in the package (3.5 MB), loaded for the first flight that needs it. `timeZones: false` does without.
- **Workers.** A long log takes a moment to read: [do it in a worker](https://dronerefly.com/docs/flight-log/environments/) to keep the page responsive.
- **Memory.** A flight is freed once nothing holds it. `flight.free()` frees it now, for a page that reads many.
- **Content Security Policy.** A page that has one needs `'wasm-unsafe-eval'` in its `script-src`.
- **Vite 7 and before.** Its development server doesn't find the WebAssembly of a package: [one setting](https://dronerefly.com/docs/flight-log/environments/#vite) solves it. Vite 8 needs nothing.
- **Errors.** They have a `code`: `unknown_format`, `damaged`, `unsupported_version`, `keychains_needed`, `keychains_failed`, `export_failed` or `freed`.

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [the documentation](https://dronerefly.com/docs/flight-log/), [the reference](https://dronerefly.com/docs/flight-log/reference/), [the same in Rust](https://dronerefly.com/docs/flight-log/rust/), [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

@dronerefly/flight-log is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.

Time zones © [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors, [ODbL](https://opendatacommons.org/licenses/odbl/).
