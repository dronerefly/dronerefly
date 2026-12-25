# dronerefly-export

The files a flight is written to: [`.refly`](https://dronerefly.com/docs/format/), to keep it whole, and GPX, KML, GeoJSON and CSV for other tools.

- **One input for every drone.** The exports read the model of the Refly format, whatever the log.
- **To share.** The serial numbers and the images can be left out.

[`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) has these exports: use this crate alone for flights you build with [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model).

```sh
cargo add dronerefly-export dronerefly-model
```

## Quick start

```rust,no_run
use dronerefly_export::{Export, Format};
use dronerefly_model::Flight;

fn save(flight: &Flight) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write("flight.gpx", Export::new(Format::Gpx).content(flight)?)?;

    // The whole flight, smaller, without the serial numbers
    let small = Export { compact: true, serials: false, ..Export::new(Format::Refly) };
    std::fs::write("flight.refly", small.content(flight)?)?;
    Ok(())
}
```

## Formats

| `Format` | What it holds |
|---|---|
| `Refly` | The flight whole, to open again |
| `Gpx` | The track in GPX 1.1, with its times and its speeds |
| `Kml` | The track in KML 2.2, at its altitudes above sea level |
| `GeoJson` | The track as a GeoJSON feature, with the flight's details |
| `Csv` | Every channel, or those you choose, at a rate or as recorded |

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-export is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
