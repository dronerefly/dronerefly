# DroneRefly

Flight log analysis for drones: an app on the desktop and in the browser, a viewer that other apps
embed, and a CLI. DJI logs are read by [dji-log-parser](https://github.com/dronerefly/dji-log-parser), also those
of the apps built on DJI's SDK, such as Dronelink. The flights of Litchi and those exported from Airdata, both in CSV,
the logs of DroneDeploy, the flights of Parrot's and Autel's apps, the logs in GUTMA's open format, those of ArduPilot's
and PX4's autopilots and the Blackbox logs of Betaflight and INAV, for aircraft with a GPS, open too, as do our own flight files
(`.refly`).

| Path                           | Package                 | What it is                                                     |
|--------------------------------|-------------------------|----------------------------------------------------------------|
| `apps/app`                     | `dronerefly-app`        | DroneRefly, the app (shown as Refly): desktop and web          |
| `apps/cli`                     | `dronerefly-cli`        | The `dronerefly` command: logs to `.refly`, GPX, KML, GeoJSON and CSV |
| `crates/dronerefly-viewer`     | `dronerefly-viewer`     | The viewer of a flight on egui, its views on one clock, as widgets an app embeds |
| `crates/dronerefly-convert-js` | `@dronerefly/convert`   | Logs to `.refly`, GPX, KML, GeoJSON and CSV, in JavaScript     |
| `crates/dronerefly-viewer-js`  | `@dronerefly/viewer`    | The viewer in JavaScript: each view of a flight in a canvas of the page, on WebGPU or WebGL 2 |
| `crates/dronerefly-session`    | `dronerefly-session`    | The session of one flight and its commands                     |
| `crates/dronerefly-import`     | `dronerefly-import`     | Importers of flight logs into the model                        |
| `crates/dronerefly-parquet`    | `dronerefly-parquet`    | The flight file, `.refly`: a flight of the model in Parquet    |
| `crates/dronerefly-export`     | `dronerefly-export`     | Flight file, GPX, KML, GeoJSON and CSV exports of the model    |
| `crates/dronerefly-convert`    | `dronerefly-convert`    | A log to a flight with its local time, a flight to a file: for every host |
| `crates/dronerefly-map`        | `dronerefly-map`        | The map in 3D, lines and models over it, as a renderer draws   |
| `crates/dronerefly-map-wgpu`   | `dronerefly-map-wgpu`   | The map drawn with wgpu                                        |
| `crates/dronerefly-map-text`   | `dronerefly-map-text`   | The names of the map, written with epaint                      |
| `crates/dronerefly-flight-map` | `dronerefly-flight-map` | A flight on the map: its track, its models and the ground      |
| `crates/dronerefly-model`      | `dronerefly-model`      | The flight model, implementing the [format](https://dronerefly.com/docs/format/) of a flight and its file for any drone and language |

```sh
cargo run -p dronerefly-app --release   # the app
cargo run -p dronerefly-cli -- --help   # the CLI
cargo xtask layers                      # each crate depends only on lower layers
```

## License

MIT, see [LICENSE](LICENSE). Not affiliated with or endorsed by DJI.
