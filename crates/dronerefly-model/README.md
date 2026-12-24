# dronerefly-model

One model for the flights of every drone: the [Refly format](https://dronerefly.com/docs/format/) in Rust, with its [computed values](https://dronerefly.com/docs/format/computed/).

- **One name, one unit, one sign** for each channel, whatever recorded it: code written for one drone works for all.
- **What the log doesn't tell, computed.** Distances, speeds, phases, events and totals are added, and told apart from what was recorded.
- **At its own rate.** Each stream keeps its times: nothing is resampled.
- **A file of its own.** A flight is saved as a [`.refly`](https://dronerefly.com/docs/format/file/), a small Parquet file, by [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format).

To read logs, start from [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/), which gives this model. Use this crate alone to build flights, from a log we don't read or a simulator.

```sh
cargo add dronerefly-model
```

## Quick start

```rust
use std::collections::BTreeMap;
use dronerefly_model::{Channel, Flight, FlightData, SeriesOptions, StateValue, States, Stream, Values};

// The height once a second, and whether the aircraft stands on the ground
let t = vec![0.0, 1.0, 2.0];
let height = Values::F32(vec![0.0, 2.0, 6.0]);
let mut data = FlightData::default();
data.streams.push(Stream::sampled(
    "position",
    t.clone(),
    BTreeMap::from([(Channel::HeightAboveTakeoff, height)]),
));
data.push_state(
    Channel::OnGround,
    States::from_frames(&t, [true, false, false].map(StateValue::bool)),
);

let flight = Flight::try_new(data)?;

assert_eq!(flight.summary.max_height, Some(6.0));
// Between two records, interpolated
assert_eq!(flight.value_at(Channel::HeightAboveTakeoff, 1.5), Some(4.0));
// Or a series, for a chart, and rows at any rate with `frames`
let heights = flight.series(Channel::HeightAboveTakeoff, &SeriesOptions::default())?;
assert_eq!((heights.t, heights.values), (vec![0.0, 1.0, 2.0], vec![0.0, 2.0, 6.0]));
// A channel the log doesn't have
assert!(!flight.has(Channel::WindSpeed));
# Ok::<(), Box<dyn std::error::Error>>(())
```

`try_new` checks the data and returns a `FlightError` when it doesn't hold together; `new` panics instead, for data made by the program. Both add the channels the data doesn't have and find the derived events again. `is_computed(channel)` tells whether a channel was added, and `data()` gives back what was recorded, to write it or to build the flight again.

## Channels

```rust
use dronerefly_model::{BatteryChannel, BatteryId, Channel, ChannelKind};

let cell = Channel::Battery(BatteryId::Pack(1), BatteryChannel::CellVoltage(3));
assert_eq!(cell.id(), "battery_1_cell_3_voltage");
assert_eq!(Channel::from_id("battery_1_cell_3_voltage"), Some(cell));
assert_eq!(cell.info().unit, "V");

// One of your own
let radar = Channel::custom("x_acme_radar_height", "Radar height", "m", ChannelKind::Sampled)?;
assert_eq!(radar.info().unit, "m");
# Ok::<(), dronerefly_model::CustomError>(())
```

A program holds 4,096 custom channels at most, as they are never freed, with labels and units of 64 bytes at most.

## Reading a flight

| To get | Call |
|---|---|
| The streams | `streams()`, `stream(channel)`, `timeline(channel)` |
| A channel | `series(channel)`, `states(channel)`, `records(channel)` |
| A value at a time | `value_at(channel, t)`, `state_at(channel, t)` |
| The same, guessed across a gap | `value_guessed_at(channel, t)` |
| The positions | `track()` |
| The next or previous event | `next_event_after(t, filter)`, `previous_event_before(t, filter)` |
| The videos | `recordings()`, `recording_at(t)` |
| The phase, the aircraft around | `phase_at(t)`, `traffic_at(t)` |
| The images the log holds | `media()` |

Three modules go further than the format: `alerts` (values that call for attention), `cells` (cells wearing out) and `performance` (answer to the yaw stick, range of a full charge).

## Where it differs from the format

- Two rules read texts in English: the severity of the steps of a return home (the labels "Braking" and "Bypassing"), and the home point a message says already.
- `area` is wrong for a flight across the 180° meridian.
- `height_above_ground`, `ground_height_above_takeoff` and the computed `altitude_msl` are only named here: the elevation isn't in the log, and whoever has it computes them.
- The channels of a second gimbal or camera, such as `gimbal_2_pitch`, aren't there yet.

## `.refly`, one format for every drone

With `dronerefly-format`, `write(&flight)` gives the bytes of a [`.refly`](https://dronerefly.com/docs/format/), which DuckDB, pandas, Polars, the app and the views open. `write(&flight.rounded())` gives a smaller one, rounded to the precision of the sensors.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [The Refly format](https://dronerefly.com/docs/format/): [the channels](https://dronerefly.com/docs/format/channels/), [the computed values](https://dronerefly.com/docs/format/computed/) and [the rules to write a file](https://dronerefly.com/docs/format/writing/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## Contributing

The format's reference and the code go together. Tests check that every channel is in the site's, that no identifier changed, and that the examples work. To add a channel: the `Channel` enum, then what the compiler asks for, its identifier in the list of the test, its group in `website/src/docs/catalog.rs`, then `npm run catalog` in `website/`.

## License

MIT
