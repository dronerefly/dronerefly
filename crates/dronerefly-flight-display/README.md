# dronerefly-flight-display

How a flight is shown, without drawing it: the units, the values as text, and the charts with their lines, their scales and their zones.

- **No UI framework.** It says what to draw, in which hue and at which scale: the host draws it.
- **Fast on long flights.** The lines are thinned to the points a width can show, their peaks kept.
- **Every drone.** It reads the model of the [Refly format](https://dronerefly.com/docs/format/), whatever the log.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for views of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-flight-display
```

## What is in it

| | |
|---|---|
| `Units` | Metric or imperial: values converted from SI, and the names of the units |
| `Chart`, `ChartOptions` | Every chart: its title, its lines, its scale, its zones and its limits |
| `Curves` | The points of a flight's lines, ready to draw at any zoom |
| `details` | What the log tells about the flight, in sections of names and values |
| `events` | What each event says |
| `map_value` | The values that may be written over a map |
| `track` | The track without the noise of the position, and its colors |
| `states` | The states of a flight as lanes, and its flight modes |
| `analysis` | The spectra, the heat maps and the errors of the analyzer |
| `step` | How the gyro answers the sticks, on each axis |
| `table` | The columns of the frames, their names and their values |
| `sticks` | Where the sticks are, in the four modes of the remote controllers |
| `window` | The time a chart shows, around the playhead and within the flight |
| `format` | Times and numbers as text |

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-flight-display is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
