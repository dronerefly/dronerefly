# dronerefly-format

Read and write `.refly`, the open file format for the flights of every drone.

A [`.refly`](https://dronerefly.com/docs/format/) is one flight in a plain Parquet file. Each channel has one name, one unit and one sign, whether the flight was recorded by DJI, ArduPilot, PX4, Betaflight or any other. It stands between all the logs and all the tools: read one format, and you read every drone.

- **Small.** Stored by column and compressed, often a quarter of the log's size or less.
- **Exact, or smaller still.** The values are the log's to the last digit. Rounded to the precision of the sensors, they compress further.
- **Open.** DuckDB, pandas, Polars and any Parquet reader open it without this crate.
- **At its own rate.** Each stream of the log keeps its times: nothing is resampled.
- **Traceable.** It keeps the SHA-256 of the log it was made from.

To make a `.refly` from a log, or to read values at a rate, use [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/), which is built on this crate.

```sh
cargo add dronerefly-format dronerefly-model
```

## Quick start

```rust,no_run
use dronerefly_format::{read, read_header, write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read("flight.refly")?;

    // For a list of flights, without reading the values
    let header = read_header(&bytes)?;
    println!("{:?}, {} s", header.meta.aircraft.model, header.summary.duration);

    // The whole flight, and the same one smaller
    let flight = read(&bytes)?;
    std::fs::write("small.refly", write(&flight.rounded())?)?;
    Ok(())
}
```

## Without this crate

In DuckDB:

```sql
SELECT t / 1e6 AS seconds, height_above_takeoff, battery_charge_level
FROM read_parquet('flight.refly')
WHERE height_above_takeoff IS NOT NULL;
```

## Sizes

| Log | Original | `.refly` | `rounded()` |
|---|---|---|---|
| PX4, 14 min | 38.8 MB | 5.6 MB (14 %) | 3.4 MB (9 %) |
| ArduPilot, 6 min 30 s | 6.6 MB | 605 KB (9 %) | 397 KB (6 %) |
| DJI, 3 min 24 s | 348 KB | 91 KB (26 %) | 78 KB (22 %) |
| Betaflight Blackbox, 3 min 30 s | 659 KB | 420 KB (64 %) | 360 KB (55 %) |

Real flights, the percents being of the original log: [how they were measured](https://dronerefly.com/docs/format/file/#size). A `.refly` holds the channels of the format, not all that an autopilot writes for its developers: keep the logs you may need whole.

## Features

`read` and `write`, both on by default: turn one off for a smaller program.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [The Refly format](https://dronerefly.com/docs/format/): [the file](https://dronerefly.com/docs/format/file/), [the channels](https://dronerefly.com/docs/format/channels/) and [the rules to write one](https://dronerefly.com/docs/format/writing/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT
