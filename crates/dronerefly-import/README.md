# dronerefly-import

The importers of flight logs behind [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/): one per format, all giving the model of the [Refly format](https://dronerefly.com/docs/format/).

- **One model for every drone.** DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more give the same channels, in the same units.
- **No network, no secret.** An importer reads bytes. The keys an encrypted DJI log needs are asked, and given back by you.
- **Only the formats you need.** Each is behind a feature.

Start from [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/): it finds the format, the keys and the local time for you. Use this crate to choose the importers of a smaller program.

```sh
cargo add dronerefly-import
```

## Quick start

```rust,no_run
use dronerefly_import::{importer_for, ImportContext};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read("flight.ulg")?;
    let head = &bytes[..bytes.len().min(4096)];
    let importer = importer_for("flight.ulg", head).ok_or("not a log we know")?;
    println!("{}", importer.format());

    let flight = importer.import(&bytes, &ImportContext::default())?;
    println!("{:?} m", flight.summary.max_height);
    Ok(())
}
```

An encrypted DJI log gives `ImportError::NeedsKeychains`: `Importer::needs` tells what to ask, and `ImportContext::keychains` takes the answer.

## Features

All the formats are on by default.

| Feature | What it reads |
|---|---|
| `dji` | DJI flight records, `.txt` |
| `ardupilot` | ArduPilot's DataFlash logs, `.bin` and `.log` |
| `px4` | PX4's ULog files, `.ulg` |
| `blackbox` | Blackbox logs of Betaflight and INAV, `.bbl`, `.bfl` and `.txt` |
| `parrot`, `autel`, `litchi`, `airdata`, `dronedeploy`, `gutma` | The files of these apps and formats |
| `flight-file` | `.refly` files |

| Feature, off by default | What it adds |
|---|---|
| `dji-api` | `DjiApi`, which fetches the keys of encrypted DJI logs |
| `time-zones` | The local time of a flight, from a map of the time zones you give |
| `time-zones-bundled` | The same, with the map in your program, 3.5 MB |

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-import is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
