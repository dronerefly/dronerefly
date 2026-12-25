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

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-map is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
