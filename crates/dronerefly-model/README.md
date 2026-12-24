# dronerefly-model

One model for the flights of every drone: the [Refly format](https://dronerefly.com/docs/format/) in Rust, with its [computed values](https://dronerefly.com/docs/format/computed/).

A flight is a set of channels, each with one name, one unit and one sign, whatever recorded it. Importers make this model from the logs, and the views, the exports and your code read it, without knowing which drone it was. Its file is the [`.refly`](https://dronerefly.com/docs/format/file/), a small Parquet file that [`dronerefly-parquet`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-parquet) reads and writes.

To read logs, start from [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/). This crate is for building flights of your own, from a log we don't read or a simulator.

```sh
cargo add dronerefly-model
```

## Building a flight

```rust
use std::collections::BTreeMap;
use dronerefly_model::{Channel, FlightData, FlightLog, Series, StateValue, States, Stream};

// The height three times a second, and whether the aircraft stands on the ground
let t = vec![0.0, 1.0, 2.0];
let height = Series::F32(vec![0.0, 2.0, 6.0]);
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

let flight = FlightLog::try_new(data)?;

assert_eq!(flight.summary.max_height, Some(6.0));
// Between two records, interpolated
assert_eq!(flight.value_at(Channel::HeightAboveTakeoff, 1.5), Some(4.0));
// A channel the log doesn't have
assert!(!flight.has(Channel::WindSpeed));
# Ok::<(), dronerefly_model::FlightError>(())
```

`try_new` checks the data and returns a `FlightError` when it doesn't hold together; `new` panics instead, for data made by the
program. Both add the channels the data doesn't have and find the derived events again. `is_computed(channel)` tells whether a
channel was added, and `data()` gives back what was recorded, to write it or to build the flight again.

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

Three modules go further than the format: `alerts` (values that call for attention), `cells` (cells wearing out) and `performance` (answer
to the yaw stick, range of a full charge).

## Where it differs from the format

- Two rules read texts in English: the severity of the steps of a return home (the labels "Braking" and "Bypassing"), and the
  home point a message says already.
- `area` is wrong for a flight across the 180° meridian.
- `height_above_ground`, `ground_height_above_takeoff` and the computed `altitude_msl` are only named here: the elevation isn't in
  the log, and whoever has it computes them.
- The channels of a second gimbal or camera, such as `gimbal_2_pitch`, aren't there yet.

## Changing it

The format's reference and the code go together. Tests check that every channel is in the site's, that no identifier changed, and that
the examples work. To add a channel: the `Channel` enum, then what the compiler asks for, its identifier in the list of the test, its
group in `website/src/docs/catalog.rs`, then `npm run catalog` in `website/`.
