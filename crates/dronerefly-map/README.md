# dronerefly-map

A map in 3D, without its drawing: which tiles to show, the relief, the buildings, the names, and the lines and models over them.

- **2D and 3D.** From above, or over the relief out to the horizon.
- **No display and no network of its own.** It says what a frame holds, for a renderer to draw, and which tiles it wants, for its host to fetch.
- **Your tiles.** Imagery, elevation and vector tiles come from the servers you choose.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for a map of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-map
```

## What is in it

| | |
|---|---|
| `View` | A map on the screen: its camera, moved by the gestures of the user |
| `Frame` | What a view draws at a time |
| `server` | The servers of tiles, with the credit each asks to show |
| `platform` | What the host gives: the tiles fetched |

[`dronerefly-map-wgpu`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map-wgpu) draws the frames, [`dronerefly-map-text`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map-text) writes the names and [`dronerefly-flight-map`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-map) puts a flight on it.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [API](https://docs.rs/dronerefly-map)
- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT
