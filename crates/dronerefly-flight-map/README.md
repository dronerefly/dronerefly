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

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-flight-map is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
