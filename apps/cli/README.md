# dronerefly

The command line of DroneRefly: flight logs of DJI, ArduPilot, Betaflight, Parrot and more to a flight file (`.refly`),
GPX, KML, GeoJSON or CSV, and what a flight holds. The conversion is the one of the app and of `@dronerefly/convert`,
on your machine: the logs are read where they are.

The documentation is at [dronerefly.com/docs/cli](https://dronerefly.com/docs/cli/).

## Installation

Download the archive of your system from the [releases of the CLI](https://github.com/dronerefly/dronerefly/releases?q=dronerefly-cli):
`dronerefly-universal-apple-darwin.tar.gz` for macOS, `dronerefly-x86_64-pc-windows-msvc.zip` for Windows,
`dronerefly-x86_64-unknown-linux-musl.tar.gz` or `dronerefly-aarch64-unknown-linux-musl.tar.gz` for Linux. It holds the
`dronerefly` program alone: put it in a folder of your `PATH`. See [the docs](https://dronerefly.com/docs/cli/#install).

Or build it from the sources, with [Rust](https://rustup.rs):

```bash
cargo install --git https://github.com/dronerefly/dronerefly dronerefly-cli
```

## Usage

```bash
dronerefly convert DJIFlightRecord.txt                   # DJIFlightRecord.refly, beside the log
dronerefly convert flight.bin --to gpx,csv               # flight.gpx and flight.csv
dronerefly convert logs/*.txt -o flights/                # a folder of .refly
dronerefly convert flight.refly -t geojson -o -          # to the standard output
dronerefly info DJIFlightRecord.txt                      # the aircraft, the time, the place, the totals
dronerefly info --json logs/*.txt                        # a line of JSON a log
dronerefly images DJIFlightRecord.txt -o images/         # the images the log holds, with their date and place
```

| Format | Files read |
|---|---|
| DJI flight record | `.txt`, encrypted from version 13 |
| Litchi, Airdata | `.csv` |
| DroneDeploy | `.log` |
| Parrot | `.pud`, `.json` |
| Autel | `autel_*`, with or without `.bin` |
| GUTMA | `.gutma`, `.json` |
| ArduPilot | `.bin`, `.log` |
| PX4 | `.ulg` |
| Betaflight and INAV Blackbox, with a GPS | `.bbl`, `.bfl` |
| Refly | `.refly` |

## Encrypted DJI logs

The DJI logs of version 13 and later are encrypted, and their keys come from the DJI API, with a key of the
[DJI developer program](https://developer.dji.com/). Only the keys of the log are sent to DJI, never its telemetry.

```bash
export DJI_API_KEY=…
dronerefly convert --keychains ~/.dronerefly/keychains DJIFlightRecord.txt
```

`--keychains` keeps the keys fetched in a folder, to read the logs again offline.

Run `dronerefly convert --help` for every option.

## License

MIT, see the [LICENSE](../../LICENSE) file. Not affiliated with or endorsed by DJI.

The map of the time zones it holds is © OpenStreetMap contributors, under the [ODbL](https://opendatacommons.org/licenses/odbl/).
