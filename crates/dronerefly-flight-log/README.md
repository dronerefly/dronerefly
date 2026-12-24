# dronerefly-flight-log

Read the flight log of any drone in Rust: its values at the rate you choose, its events, its totals, and a GPX, KML, GeoJSON, CSV or `.refly` file of the flight.

- **One model for every drone.** DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more give the same channels, in the same units.
- **One small file for every flight.** Any log becomes a [`.refly`](#refly-one-format-for-every-drone), an open format in Parquet, often a quarter of the log's size or less.
- **Local.** Nothing is sent anywhere. Only the keys of encrypted DJI logs are asked to DJI, if you turn it on.
- **Also in JavaScript**, with the same API: [`@dronerefly/flight-log`](https://dronerefly.com/docs/flight-log/).

```sh
cargo add dronerefly-flight-log --features time-zones-bundled
```

## Quick start

```rust,no_run
use dronerefly_flight_log::{open, Channel, ExportFlight, Format, FramesOptions, OpenOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let flight = open(std::fs::read("flight.txt")?, OpenOptions::default())?;
    println!("{:?}", flight.meta.aircraft.model); // Some("Mini 4 Pro")
    println!("{:?} m", flight.summary.max_height); // Some(118.6) m

    // A row a second
    let frames = flight.frames(&FramesOptions {
        rate: Some(1.0),
        channels: Some(vec![Channel::HeightAboveTakeoff, Channel::FlightMode]),
        ..FramesOptions::default()
    })?;
    for frame in frames.iter() {
        let height = frame.number(Channel::HeightAboveTakeoff);
        let mode = frame.state(Channel::FlightMode);
        println!("{} s: {height:?} m, {mode:?}", frame.t());
    }

    std::fs::write("flight.gpx", flight.export(Format::Gpx)?)?;
    Ok(())
}
```

## `.refly`, one format for every drone

Every log becomes the same file: a [`.refly`](https://dronerefly.com/docs/format/), where each channel has one name, one unit and one sign, whatever the drone or the app. Write your code once, for this format, and it works with all of them.

- **Small.** A flight is stored by column and compressed: a fraction of the log, and far less than a CSV.
- **Smaller still.** `compact: true` rounds the values to the precision of the sensors. Without it, they are the log's to the last digit.
- **Open.** It is a plain Parquet file: DuckDB, pandas and Polars read it without this library. The [specification](https://dronerefly.com/docs/format/) is public.
- **Traceable.** It keeps the SHA-256 of the log it was made from.

| Log | Original | `.refly` | `compact: true` |
|---|---|---|---|
| PX4, 14 min | 38.8 MB | 5.6 MB (14 %) | 3.4 MB (9 %) |
| ArduPilot, 6 min 30 s | 6.6 MB | 605 KB (9 %) | 397 KB (6 %) |
| DJI, 3 min 24 s | 348 KB | 91 KB (26 %) | 78 KB (22 %) |
| Betaflight Blackbox, 3 min 30 s | 659 KB | 420 KB (64 %) | 360 KB (55 %) |

Real flights, the percents being of the original log: [how they were measured](https://dronerefly.com/docs/format/file/#size). A `.refly` holds the channels of the format, not all that an autopilot writes for its developers: keep the logs you may need whole.

## Supported logs

| From | What | Files | `LogFormat` |
|---|---|---|---|
| DJI | Flight records of DJI Fly, DJI GO, DJI Pilot and the apps built on DJI's SDK, as Dronelink: [their keys](#encrypted-dji-logs) are needed since version 13 | `.txt` | `Dji` |
| ArduPilot | DataFlash logs of Copter, Plane, Rover and Sub | `.bin`, `.log` | `ArduPilot` |
| PX4 | ULog files of multicopters, planes, VTOLs and rovers | `.ulg` | `Px4` |
| Betaflight, INAV | Blackbox logs, with or without a GPS | `.bbl`, `.bfl`, `.txt` | `Blackbox` |
| Parrot | Flights of Parrot's apps | `.pud`, `.json` | `Parrot` |
| Autel | Flight logs of Autel's apps | `autel_*`, with or without `.bin` | `Autel` |
| Litchi | Flight logs of the app | `.csv` | `Litchi` |
| Airdata | Flights exported in CSV | `.csv` | `Airdata` |
| DroneDeploy | Flight logs of the app | `.log` | `DroneDeploy` |
| GUTMA | The open exchange format, as Parrot and senseFly write it | `.gutma`, `.json` | `Gutma` |
| Refly | The flight file of DroneRefly | `.refly` | `Refly` |

The format is found from the file. When you know it, `format: Some(LogFormat::Px4)` in `OpenOptions` guesses nothing.

## The flight

| | |
|---|---|
| `meta` | The aircraft, its batteries, cameras and gimbals, the app, the place, the time zone |
| `summary` | The start and end, duration, distance, heights, speeds, photos and warnings |
| `analysis()` | The highest altitude, the time in each flight mode, what each battery went through, how far a full charge goes |
| `channels()` | What the log has: `info()` gives the kind and the unit of each channel |
| `events()` | The takeoffs, landings, warnings, photos and changes of mode, in order |
| `frames(&options)` | Rows of values, at a rate or as recorded |
| `series(channel, &options)` | The times and the values of a channel |
| `series_of(&channels, &options)` | Several channels at the same times |
| `export(format)` | A `.refly`, GPX, KML, GeoJSON or CSV file, with the trait `ExportFlight` |

`meta.source.format` is the id of the log's format, `dji` or `px4`, and `meta.id()` the SHA-256 of the log. To show the flight, give it to [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views): `viewer.open(flight)`.

A row has the values at its time: a lower rate takes fewer rows, it doesn't average them. A channel is a `Channel`, or found by its id, `flight.channel("height_above_takeoff")`: they are [those of the Refly format](https://dronerefly.com/docs/format/channels/).

### Curves for a chart

```rust,no_run
use dronerefly_flight_log::{Channel, Error, Flight, SeriesOptions};

fn curves(flight: &Flight) -> Result<(), Error> {
    let channels = [Channel::HeightAboveTakeoff, Channel::WindSpeed];
    let set = flight.series_of(&channels, &SeriesOptions { points: Some(1000), ..Default::default() })?;
    for (channel, values) in &set.values {
        println!("{}: {} values", channel.id(), values.len()); // as many as set.t
    }
    Ok(())
}
```

`points` thins a long flight and keeps the lowest and the highest value of each curve.

### Files

```rust,no_run
use dronerefly_flight_log::{log_id, read_header, Error, Export, ExportFlight, Flight, Format};

fn files(flight: &Flight, log: &[u8]) -> Result<(), Error> {
    // The whole flight, smaller, without the serial numbers
    let refly = flight.export(Export { compact: true, serials: false, ..Export::new(Format::Refly) })?;

    // For a list of flights, without reading the rest of the file
    let header = read_header(&refly)?;
    println!("{:?} s", header.summary.duration);

    // Whether this file was made from this log
    assert_eq!(header.meta.id(), Some(log_id(log).as_str()));
    Ok(())
}
```

## Encrypted DJI logs

DJI encrypts its logs since version 13. With the feature `dji-api`, their keys are fetched with your key of the [DJI developer program](https://developer.dji.com/):

```rust,no_run
use dronerefly_flight_log::{open_with, DjiApi, Error, Flight, OpenOptions};

async fn read(log: Vec<u8>, api_key: &str) -> Result<Flight, Error> {
    open_with(log, OpenOptions::default(), &DjiApi::new(api_key)).await
}
```

To keep the keys or fetch them yourself, implement `KeychainProvider`, or give them in `OpenOptions::keychains`.

## Features

None is on by default.

| Feature | What it adds |
|---|---|
| `time-zones-bundled` | The map of the time zones in your program, 3.5 MB, for the local time of a flight, which few logs tell. Without it, give one in `OpenOptions::time_zones`, or that time stays unknown |
| `dji-api` | `DjiApi`, which fetches the keys of encrypted DJI logs |

It builds for `wasm32-unknown-unknown` too.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [Documentation](https://dronerefly.com/docs/flight-log/rust/)
- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT. The map of the time zones is © OpenStreetMap contributors, under the [ODbL](https://opendatacommons.org/licenses/odbl/). Not affiliated with or endorsed by the makers of the drones it reads.
