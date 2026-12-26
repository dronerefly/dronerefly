# Changelog

Changes of the `dronerefly` CLI, with `dronerefly-v*` tags. The one for DJI logs only, up to 0.8.0, was released with [dji-log-parser](https://github.com/dronerefly/dji-log-parser/releases/tag/v0.8.0): this is another program, with its own commands.

## [0.1.0] - 2026-12-26

First version.

- `dronerefly convert` writes logs as `.refly`, GPX, KML, GeoJSON or CSV, a folder at a time: `--compact` for a smaller `.refly`, `--no-serials` and `--no-images` to share a flight, `--channels`, `--rate`, `--stream`, `--start` and `--end` to choose what a CSV holds
- `dronerefly info` tells the aircraft, the time, the place and the totals of a flight, or a line of JSON a log with `--json`
- `dronerefly images` writes the images a log holds, with their date and place
- The logs of DJI, ArduPilot, PX4, Betaflight, INAV, Parrot, Autel, Litchi, Airdata, DroneDeploy and GUTMA, and `.refly` files
- The keys of the encrypted DJI logs, fetched with your key of the DJI developer program and kept in a folder with `--keychains`
