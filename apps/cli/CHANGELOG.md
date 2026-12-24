# Changelog

Changes of the `dronerefly` CLI. Up to 0.8.0 it read DJI logs only, with the `dji-log-parser` of the same version: the changes of the records, frames and details it exported are in [its changelog](https://github.com/dronerefly/dji-log-parser/blob/master/dji-log-parser/CHANGELOG.md).

## [Unreleased]

The CLI is rebuilt on `dronerefly-flight-log`, which the app and `@dronerefly/flight-log` read logs with too: it reads every log the app opens, and writes the same files.

### Breaking changes

- Commands: `dronerefly convert <LOG>...` writes a flight file (`.refly`), GPX, KML, GeoJSON or CSV beside each log, `--to` choosing the formats and `-o` a file or a folder; `dronerefly info <LOG>...` tells the aircraft, the time, the place and the totals of each flight.
- The JSON of the frames and of the raw records (`--raw`), the thumbnails of the log as files (`--thumbnails`) and the Rerun recording (`--rrd`, `--rerun`) are gone.
- The CSV has the channels of the model in their units, 10 rows a second, the states as their labels, in place of the columns of the DJI frames; the GeoJSON, KML and GPX are those of the app.
- `--images` is a command, `dronerefly images <LOG>...`, which names the files after the log and the time of each image.
- `--api-key` is `--dji-api-key`, still read from `DJI_API_KEY`. `--keychains <DIR>` is a folder of the keys of the encrypted logs, read when there and written once fetched, in place of `--keychains <FILE>` and `--save-keychains <FILE>`. `--api-custom-department` and `--api-custom-version` are gone: the departments of the DJI apps are tried in turn.

### Added

- The logs of Litchi and Airdata (`.csv`), DroneDeploy (`.log`), Parrot (`.pud`, `.json`), Autel (`autel_*`, with or without `.bin`), GUTMA (`.gutma`, `.json`), ArduPilot (`.bin`, `.log`), PX4 (`.ulg`), the Blackbox logs of Betaflight and INAV (`.bbl`, `.bfl`, `.txt`), and flight files (`.refly`), the format found from the file's name and its first bytes.
- Several logs in one run, their files in a folder with `-o <DIR>`: a log that can't be read is reported, the others are converted, and the exit code tells.
- `-o -` writes the file to the standard output.
- In CSV, `--channels` picks the channels and their order, `--rate` the rows a second (1, 10 or 50), and `--stream` a row per record of one stream.
- `--name` names the track in GPX and KML, and `--no-serials` leaves out the serial numbers, to share a flight.
- The images some DJI logs hold are in the flight files, unless `--no-images` is given.
- `dronerefly images` adds to the EXIF of each image its date, in the local time of the flight, its position and its altitude, when the log tells them, unless `--no-exif` is given; `info` counts the images of a log.
- `info --json`, a line of JSON a log with its `meta` and `summary`, the same as `@dronerefly/flight-log` gives.
- The local time of the flights whose logs don't tell it, found from their takeoff.
- A `.refly` compressed with Snappy opens, as most Parquet tools write it by default; one in another compression is refused with its name.
- `--compact` rounds the values of a `.refly` to the precision of the sensors, for a smaller file; `info` tells the files that are rounded.

## [0.8.0] - 2026-12-03

### Changed

- The KML track leaves out the positions without GNSS fix (0, 0), and the positions before the first Home record take its altitude instead of 0, as the GeoJSON and GPX tracks.
- The GeoJSON track leaves out the positions without GNSS fix (0, 0), and the positions before the first Home record take its altitude instead of 0. Its properties have `coordTimes`, the date and time of each position, `startTime` in ISO 8601 and `productType` without extra quotes, and no longer the internal values of the details (`isFavorite`, `isNew`, `needsUpload`, `recordLineCount`, `detailInfoChecksum` and the sizes and positions of the moment pictures). Without two positions, the feature has no geometry.

### Added

- The Rerun timeline uses the time of the frames, `custom.time`.
- `--gpx <FILE>`, the flight track in GPX 1.1 with the altitude, the date and time and the speed over the ground (in the Garmin `TrackPointExtension`) of each point, for the photo geotagging, mapping and video overlay tools. The points without GNSS position are left out, and those before the first Home record take its altitude.
- Warns about the logs that end before their details, read up to the end of the file.

## [0.7.0] - 2026-11-29

This release adds a [Rerun](https://rerun.io) export to the CLI, to explore a flight in 3D, on a map and in plots: try the [demos](https://github.com/dronerefly/dji-log-parser#try-it-in-your-browser) in your browser. A [step-by-step guide](https://github.com/dronerefly/dji-log-parser/blob/master/docs/getting-started.md) goes from the log on the phone to the flight in the viewer.

### Changed

- Without `--output`, the JSON is written to stdout only when no other export is given (or with `--raw`): `dronerefly --csv frames.csv log.txt` no longer floods the terminal with the JSON.

### Added

- `--rrd` writes a [Rerun](https://rerun.io) recording of the flight, and `--rerun` opens it in a Rerun viewer, with a layout of the views in a tab per topic: the track on a map and in 3D with the attitude of the aircraft, the direction of its camera and the obstacles detected around it, the sticks, the states of the aircraft (flight mode, automatic actions, return to home, video, RTK, wind…), the events of the app, plots of the frames with the height and battery limits, each battery of the drones with two batteries, the RTK precision of enterprise drones, and the photos of the log in the cameras that took them.

## [0.6.0] - 2026-11-28

### Breaking changes

#### CSV export

- The columns of the separate batteries, of the RTK, of the sticks and position of the app, of the serial numbers and of the firmware versions are written only when the log has them.
- `OSD.isGPDUsed` and `OSD.isAcceletorOverRange` are renamed `OSD.isGPSUsed` and `OSD.isAccelerometerOverRange`.

### Added

- `--keychains` reads the keychains from a file, and `--save-keychains` writes the fetched ones, to read a log again offline.
- The Api Key can be given in the `DJI_API_KEY` environment variable.
- When the DJI API rejects the department of the log, the departments of the DJI apps are tried.
- Errors are reported with a message and an exit code instead of a panic.

## [0.5.7] - 2025-04-26

### Added

- `--api-custom-department` and `--api-custom-version` set the department and the version of the keychain request (#24).

## [0.5.6] - 2025-03-20

### Changed

- The KML altitude mode is absolute (#23).

## [0.5.4] - 2024-11-03

### Fixed

- Typo in a column header of the CSV export.
- Invalid date format of `CUSTOM.dateTime`.

## [0.5.3] - 2024-09-10

### Fixed

- Flipped coordinates of the KML export (#13).

## [0.5.0] - 2024-07-15

### Added

- CSV export.

## [0.3.1] - 2024-03-27

### Added

- KML export.
- A fallback GPS position from the flight track for the extracted images.

### Fixed

- Latitude and longitude conversion of the EXIF metadata of the images (#6).
- NaN values serialized as null in the GeoJSON export (#5).

## [0.3.0] - 2024-03-20

### Added

- EXIF data in the extracted images, and separate paths for images and thumbnails.

## [0.2.0] - 2024-03-15

### Added

- GeoJSON export (`--geojson`).

## [0.1.1] - 2024-01-26

### Added

- Release workflow, with the binaries of the CLI.

## [0.1.0] - 2024-01-25

First release: a CLI to parse DJI txt logs of all versions, with the JSON export and the extraction of the images.
