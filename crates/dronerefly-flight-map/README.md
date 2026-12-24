# dronerefly-flight-map

A flight on the map of [`dronerefly-map`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map): its track over the relief, the aircraft, its home point, the obstacles around it and its photos.

- **Every drone.** It reads the model of the [Refly format](https://dronerefly.com/docs/format/), whatever the log.
- **The ground under the flight.** Its height all along, from the elevation tiles.
- **Your colors.** The host gives them.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for a map of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-flight-map
```

## What is in it

| | |
|---|---|
| `Flown` | The flight as the lines and models the map draws |
| `Pose`, `Obstacle` | The aircraft at a time, and what is around it |
| `Ground` | The height of the ground under the flight |
| `Photos` | The photos, where they were taken |

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [API](https://docs.rs/dronerefly-flight-map)
- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT
