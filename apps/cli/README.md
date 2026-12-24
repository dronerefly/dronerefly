# dronerefly

The command line of DroneRefly: flight logs of DJI, ArduPilot, Betaflight, Parrot and more to a flight file (`.refly`),
GPX, KML, GeoJSON or CSV, and what a flight holds. It reads logs as the app and `@dronerefly/flight-log` do,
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

## Supported logs

| From | What | Files |
|---|---|---|
| DJI | Flight records of DJI Fly, DJI GO, DJI Pilot and the apps built on DJI's SDK, as Dronelink. Encrypted since version 13 | `.txt` |
| ArduPilot | DataFlash logs of Copter, Plane, Rover and Sub | `.bin`, `.log` |
| PX4 | ULog files of multicopters, planes, VTOLs and rovers | `.ulg` |
| Betaflight, INAV | Blackbox logs, with or without a GPS | `.bbl`, `.bfl`, `.txt` |
| Parrot | Flights of Parrot's apps | `.pud`, `.json` |
| Autel | Flight logs of Autel's apps | `autel_*`, with or without `.bin` |
| Litchi | Flight logs of the app | `.csv` |
| Airdata | Flights exported in CSV | `.csv` |
| DroneDeploy | Flight logs of the app | `.log` |
| GUTMA | The open exchange format, as Parrot and senseFly write it | `.gutma`, `.json` |
| Refly | The flight file of DroneRefly | `.refly` |

## `.refly`, one format for every drone

Every log becomes the same file: a [`.refly`](https://dronerefly.com/docs/format/), where each channel has one name, one unit and one sign, whatever the drone or the app. It is what `dronerefly convert` writes by default.

- **Small.** A flight is stored by column and compressed: a fraction of the log, and far less than a CSV.
- **Smaller still.** `dronerefly convert --compact` rounds the values to the precision of the sensors. Without it, they are the log's to the last digit.
- **Open.** It is a plain Parquet file: DuckDB, pandas and Polars read it without our code. The [specification](https://dronerefly.com/docs/format/) is public.
- **Traceable.** It keeps the SHA-256 of the log it was made from.

| Log | Original | `.refly` | `--compact` |
|---|---|---|---|
| PX4, 14 min | 38.8 MB | 5.6 MB (14 %) | 3.4 MB (9 %) |
| ArduPilot, 6 min 30 s | 6.6 MB | 605 KB (9 %) | 397 KB (6 %) |
| DJI, 3 min 24 s | 348 KB | 91 KB (26 %) | 78 KB (22 %) |
| Betaflight Blackbox, 3 min 30 s | 659 KB | 420 KB (64 %) | 360 KB (55 %) |

Real flights, the percents being of the original log: [how they were measured](https://dronerefly.com/docs/format/file/#size). A `.refly` holds the channels of the format, not all that an autopilot writes for its developers: keep the logs you may need whole.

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
