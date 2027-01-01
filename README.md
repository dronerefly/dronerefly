<div align="center">
  <a href="https://dronerefly.com">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
      <img alt="DroneRefly logo" src=".github/logo-light.svg" height="128">
    </picture>
  </a>
  <h1>DroneRefly</h1>

<a href="https://app.dronerefly.com"><img alt="Open the app" src="https://img.shields.io/badge/Open%20the%20app-000000.svg?style=for-the-badge&labelColor=000000"></a>
<a href="https://dronerefly.com"><img alt="Website" src="https://img.shields.io/badge/Website-000000.svg?style=for-the-badge&labelColor=000000"></a>
<a href="https://dronerefly.com/docs/"><img alt="Docs" src="https://img.shields.io/badge/Docs-000000.svg?style=for-the-badge&labelColor=000000"></a>
<a href="https://dronerefly.com/guides/"><img alt="Guides" src="https://img.shields.io/badge/Guides-000000.svg?style=for-the-badge&labelColor=000000"></a>
<a href="https://discord.gg/hE9GjqdDSb"><img alt="Join the community on Discord" src="https://img.shields.io/badge/Join%20the%20community-000000.svg?style=for-the-badge&labelColor=000000&logo=discord&logoColor=white"></a>
<a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/License-MIT-000000.svg?style=for-the-badge&labelColor=000000"></a>

</div>

Open source tools for the flight logs of every drone, around one open format, [`.refly`](https://dronerefly.com/docs/format/).

![DroneRefly, the app: the flight on the satellite map in 3D, its states, its events and its details](website/public/guides/flight.webp)

- **[DroneRefly](https://app.dronerefly.com)**, the app: on the desktop and in the browser.
- **[`flight-log`](https://dronerefly.com/docs/flight-log/)** reads the logs, in Rust and in JavaScript: values at any rate, and files.
- **[`flight-views`](https://dronerefly.com/docs/flight-views/)** shows them, in Rust (egui) and in JavaScript: the map in 3D, the charts, the instruments.
- **[`dronerefly`](https://dronerefly.com/docs/cli/)**, the command line: a folder of logs converted at once.

A log of any kind becomes a `.refly`, and all the rest reads only that. The logs are read on your machine.

## `.refly`, one format for every drone

Every log becomes the same file: a [`.refly`](https://dronerefly.com/docs/format/), where each channel has one name, one unit and one sign, whatever the drone or the app. Write your code once, for this format, and it works with all of them.

- **Small.** A flight is stored by column and compressed: a fraction of the log, and far less than a CSV.
- **Smaller still.** Compact, by `dronerefly convert --compact`, it rounds the values to the precision of the sensors. Without it, they are the log's to the last digit.
- **Open.** It is a plain Parquet file: DuckDB, pandas and Polars read it without our code. The [specification](https://dronerefly.com/docs/format/) is public.
- **Traceable.** It keeps the SHA-256 of the log it was made from.

| Log | Original | `.refly` | Compact `.refly` |
|---|---|---|---|
| PX4, 14 min | 38.8 MB | 5.6 MB (14 %) | 3.4 MB (9 %) |
| ArduPilot, 6 min 30 s | 6.6 MB | 605 KB (9 %) | 397 KB (6 %) |
| DJI, 3 min 24 s | 348 KB | 91 KB (26 %) | 78 KB (22 %) |
| Betaflight Blackbox, 3 min 30 s | 659 KB | 420 KB (64 %) | 360 KB (55 %) |

Real flights, the percents being of the original log: [how they were measured](https://dronerefly.com/docs/format/file/#size). A `.refly` holds the channels of the format, not all that an autopilot writes for its developers: keep the logs you may need whole.

## Supported logs

| From | What | Files |
|---|---|---|
| DJI | Flight records of DJI Fly, DJI GO, DJI Pilot and the apps built on DJI's SDK, as Dronelink | `.txt` |
| ArduPilot | DataFlash logs of Copter, Plane, Rover and Sub | `.bin`, `.log` |
| PX4 | ULog files of multicopters, planes, VTOLs and rovers | `.ulg` |
| Betaflight, INAV | Blackbox logs, with or without a GPS | `.bbl`, `.bfl`, `.txt` |
| Parrot | Flights of Parrot's apps | `.pud`, `.json` |
| Autel | Flight logs of Autel's apps | `autel_*`, with or without `.bin` |
| Litchi | Flight logs of the app | `.csv` |
| Airdata | Flights exported in CSV | `.csv` |
| DroneDeploy | Flight logs of the app | `.log` |
| GUTMA | The open exchange format, as Parrot and senseFly write it | `.gutma`, `.json` |
| Refly | The flight file of DroneRefly | `.refly` |

DJI's are read by [dji-log-parser](https://github.com/dronerefly/dji-log-parser).

## Packages

| Path                           | Package                 | What it is                                                     |
|--------------------------------|-------------------------|----------------------------------------------------------------|
| `apps/app`                     | `dronerefly-app`        | DroneRefly, the app: desktop and web                           |
| `apps/nsh`                     | `dronerefly-nsh`        | The next app, on NSH, in the making                            |
| `apps/cli`                     | `dronerefly`            | The `dronerefly` command: logs to `.refly`, GPX, KML, GeoJSON and CSV |
| `apps/server`                  | `dronerefly-server`     | The server that shares libraries of flights, in the making |
| `crates/dronerefly-flight-views` | `dronerefly-flight-views` | The views of a flight on egui, on one clock, as widgets an app embeds |
| `crates/dronerefly-flight-log-js` | `@dronerefly/flight-log` | The same as `dronerefly-flight-log`, in JavaScript           |
| `crates/dronerefly-flight-views-js` | `@dronerefly/flight-views` | The same views in JavaScript: each in a canvas of the page, on WebGPU or WebGL 2 |
| `crates/dronerefly-session`    | `dronerefly-session`    | The session of one flight and its commands                     |
| `crates/dronerefly-import`     | `dronerefly-import`     | Importers of flight logs into the model                        |
| `crates/dronerefly-format`     | `dronerefly-format`     | The flight file, `.refly`: a flight of the model in Parquet    |
| `crates/dronerefly-export`     | `dronerefly-export`     | Flight file, GPX, KML, GeoJSON and CSV exports of the model    |
| `crates/dronerefly-flight-log` | `dronerefly-flight-log` | The logs of every drone read: their values at any rate, and files of other formats |
| `crates/dronerefly-map`        | `dronerefly-map`        | The map in 3D, lines and models over it, as a renderer draws   |
| `crates/dronerefly-map-wgpu`   | `dronerefly-map-wgpu`   | The map drawn with wgpu                                        |
| `crates/dronerefly-map-text`   | `dronerefly-map-text`   | The names of the map, in the fonts of the app                  |
| `crates/dronerefly-flight-map` | `dronerefly-flight-map` | A flight on the map: its track, its models and the ground      |
| `crates/dronerefly-flight-display` | `dronerefly-flight-display` | How a flight is shown, whatever draws it: units, values as text, charts |
| `crates/dronerefly-flight-drawing` | `dronerefly-flight-drawing` | The views of a flight as drawing orders, and what the pointer does in them, for any canvas |
| `crates/dronerefly-model`      | `dronerefly-model`      | The flight model, implementing the [format](https://dronerefly.com/docs/format/) of a flight and its file for any drone and language |

```sh
cargo run -p dronerefly-app --release   # the app
cargo run -p dronerefly -- --help   # the CLI
cargo xtask layers                      # each crate depends only on lower layers
```

## License

DroneRefly is available under the MIT license. See the [LICENSE](LICENSE) file for more info.
