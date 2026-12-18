# DroneRefly open flight format

A common format for the flights of drones: what a flight log holds, under one set of names, units and meanings, whatever the
aircraft, its maker, the app that recorded it or the service it was exported from.

Each maker and each app writes its logs its own way: feet or meters, a vertical speed positive up or down, a current in amperes or
milliamperes, a missing position at 0° or left out. A program that reads several of them has to learn each one. This document gives
them one target, a **pivot**: a log converted to it reads the same for every tool, and a tool that reads it reads them all.

| | |
|---|---|
| Version | 1.0, draft: the [identifiers](#identifiers) are frozen, the rest can still change before the release |
| Covers | One recorded flight: telemetry, states, events, aircraft around, metadata |
| Doesn't cover | Live telemetry, mission plans, photos and videos, lists of flights |
| Reference implementation | This crate, in Rust: [see below](#the-rust-crate) |

**MUST**, **SHOULD** and **MAY** have the meaning of [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119). Sections 1 to 12 are
the specification, for any language. The annex is a suggestion, and the last section is about the Rust crate.

1. [Structure](#1-structure)
2. [Conventions](#2-conventions)
3. [Timeline](#3-timeline)
4. [Channels](#4-channels)
5. [Catalog of channels](#5-catalog-of-channels)
6. [States](#6-states)
7. [Records](#7-records)
8. [Events](#8-events)
9. [Metadata](#9-metadata)
10. [Analysis](#10-analysis)
11. [JSON](#11-json)
12. [Conformance and evolution](#12-conformance-and-evolution)

[Annex: more events](#annex-more-events) · [The Rust crate](#the-rust-crate)

## 1. Structure

A **flight** is the content of one log. It may have no takeoff, or several.

```mermaid
flowchart TB
    F["Flight"] --> M["Metadata<br/>said once"]
    F --> T["Timeline<br/>the time of each frame"]
    F --> C["Channels"]
    F --> E["Events<br/>instants"]
    F -.-> A["Analysis<br/>in the air, phases, summary"]
    C --> S["Sampled<br/>a value per frame"]
    C --> V["States<br/>a value until the next change"]
    C --> R["Records<br/>several at a time: traffic"]
```

The document has two parts:

| Part | Sections | Holds |
|---|---|---|
| **Data** | 2 to 9 | What a flight is made of: the timeline, the channels, the events of the log and the metadata |
| **Analysis** | 10 | What every reader finds the same way in the data: what is in the air, the phases, a few events and the summary |

| Term | Meaning |
|---|---|
| **Frame** | A row of the log: the values of all the channels at one time |
| **Channel** | One thing measured or reported over the flight |
| **Recorded** | Taken from the log |
| **Computed** | Worked out from what is recorded, by a rule of this document |
| **Producer** | A program that makes a flight from a log |
| **Reader** | A program that uses a flight |

Only recorded data is the truth. Computed data can always be made again from it: a file MAY carry it for tools that don't compute,
marked as computed, and a reader that computes sets it aside.

Whether a channel is recorded or computed depends on the flight, not on the channel: one log has its distance to home, another only
has both positions. The first one keeps the value of its log, and the second gets it by [the formula](#when-the-log-doesnt-have-a-channel).

## 2. Conventions

### Units

| Quantity | Unit |
|---|---|
| Length, height, distance | meter, m |
| Speed | meter per second, m/s |
| Angle, latitude, longitude | degree, ° |
| Angular speed | degree per second, °/s |
| Time, duration | second, s |
| Voltage, current | volt, V; ampere, A |
| Charge, power, energy | milliampere-hour, mAh; watt, W; watt-hour, Wh |
| Temperature | degree Celsius, °C |
| Proportion | percent, %, from 0 to 100 |
| Command of a stick | none, from -1 to 1 |

A producer MUST convert to these units. Showing others, such as feet, is for the reader.

### Positions and directions

- **Positions** are in WGS 84. A position has a latitude and a longitude: where one is missing, both are.
- **Heights** name their reference, and are never mixed:

| Reference | Channel |
|---|---|
| The takeoff point | `height_above_takeoff` |
| Mean sea level | `altitude_msl` |
| The ground under the aircraft, measured | `height_above_ground_measured` |
| The ground under the aircraft, from an elevation model | `height_above_ground` |

- **Directions** are clockwise from the true north, from 0 included to 360 excluded. The direction of the wind is where it comes
  from.
- **Up is positive**: heights, vertical speed, pitch of the nose and of the camera.
- **Right is positive**: roll, turns, sticks.
- **Front, back, left and right** are those of the aircraft, seen from above with its nose forward.

### Distance between two positions

With R = 6,371,000 m and angles in radians, for positions close to each other:

```text
x = (lon2 - lon1) × cos((lat1 + lat2) / 2)
y = lat2 - lat1
distance = R × √(x² + y²)
```

### Missing values

- A value the log doesn't have MUST be missing. It MUST NOT be 0, -1 or any other stand-in.
- In memory, a missing number is NaN. In text and JSON, it is empty or `null`.
- A channel with no value in the whole flight SHOULD be absent.
- A producer MUST recognize the stand-ins of its format. The most common are a position at 0°, 0° before the first fix, and a
  serial number made of zeros.

### Precision

Latitudes and longitudes MUST be kept in 64-bit floats: 32 bits are off by up to a meter. 32 bits are enough for the other
channels.

## 3. Timeline

All the channels share one time axis.

| Field | Type | Definition |
|---|---|---|
| `start` | date and time in UTC, or missing | Date of the first frame. The local time is told by [`utc_offset`](#9-metadata) |
| `t` | list of 64-bit floats | Time of each frame, in seconds since the first |

- `t` MUST be finite, and MUST NOT go back. Two frames MAY have the same time.
- `t` SHOULD start at 0.
- Frames needn't be evenly spaced.
- When the clock of the log jumps or restarts, the producer MUST mend it, so that `t` follows the time that passed.

A log where each sensor writes at its own rate MUST be brought to this one axis:

- the frames are the times of one of its messages, the position's by preference;
- at each frame, a channel has the last value it received;
- that value MUST become missing once its sensor has been silent for more than three times its usual interval.

A **gap** is an interval between two frames longer than three times the median interval: frames are missing there. A reader
SHOULD NOT interpolate across a gap, and SHOULD show it.

## 4. Channels

### Kinds

| Kind | Holds | Between two frames |
|---|---|---|
| `sampled` | A number per frame | Interpolated linearly; for a direction, the short way round |
| `state` | A [value](#6-states) and when it changes | The last value holds |
| `records` | Any number of [records](#7-records) at a time | Each channel tells how long they hold |

A sampled channel MUST have exactly one value per frame, missing or not.

### Identifiers

Each channel has an identifier, used in files, columns and commands.

- It has lower case letters `a` to `z`, digits and `_`, 64 characters at most: `^[a-z0-9_]{1,64}$`.
- It is **permanent**: it never changes, and is never given to something else. A channel found wrong is abandoned for a new one.
- The unit and the meaning of an identifier are permanent too.
- Numbers are written without leading zeros: `battery_1_voltage`, not `battery_01_voltage`.
- A second device of the same sort takes its number after the name of the device: `gimbal_2_pitch`, `camera_2_recording`. The
  first has none. Batteries have [their own rule](#batteries), as the whole of them has channels too.

The name shown to people is free: it can be translated or reworded.

### Channels of your own

What this document doesn't have MAY be added under an identifier that starts with `x_` and the name of who defines it:
`x_acme_radar_height`. This specification will never use that prefix. Such a channel MUST come with:

| Field | Definition |
|---|---|
| `id` | Its identifier |
| `label` | Its name for people |
| `unit` | The unit of its values, empty without one |
| `kind` | `sampled` or `state`: the fields of records can't be described yet |

A reader that doesn't know a channel SHOULD show it with its label and unit, and MUST NOT refuse the flight for it. A program that
writes a flight again SHOULD keep it.

## 5. Catalog of channels

All are optional. A producer fills those its log has, and MUST NOT make up the others. Those that can be worked out have
[a formula](#when-the-log-doesnt-have-a-channel), the same for everyone.

### Position

| Id | Unit | Range | Definition |
|---|---|---|---|
| `latitude` | ° | -90 to 90 | Latitude of the aircraft. |
| `longitude` | ° | -180 to 180 | Longitude of the aircraft. |
| `height_above_takeoff` | m | — | Height above the takeoff point. |
| `altitude_msl` | m | — | Altitude above mean sea level, as the aircraft gives it, from its barometer or its GNSS. |
| `height_above_ground_measured` | m | — | Height above the ground measured by the downward sensors. Missing out of their range. |
| `height_above_ground` | m | — | Height above the ground under the aircraft, from an elevation model. |
| `ground_height_above_takeoff` | m | — | Height of the ground under the aircraft above the ground at the takeoff, from an elevation model. |

### Motion

| Id | Unit | Range | Definition |
|---|---|---|---|
| `velocity_north` | m/s | — | Speed toward the north, negative toward the south. |
| `velocity_east` | m/s | — | Speed toward the east, negative toward the west. |
| `horizontal_speed` | m/s | ≥ 0 | Speed over the ground. |
| `vertical_speed` | m/s | — | Vertical speed, **positive up**. |
| `speed_3d` | m/s | ≥ 0 | Speed along the path, horizontal and vertical together. |
| `direction_of_travel` | ° | 0 to 360, excluded | Direction the aircraft moves over the ground. Missing when it doesn't move. |
| `yaw_rate` | °/s | — | How fast the nose turns, positive clockwise. |

### Attitude and camera

| Id | Unit | Range | Definition |
|---|---|---|---|
| `attitude_pitch` | ° | -180 to 180 | Pitch of the aircraft, positive nose up. |
| `attitude_roll` | ° | -180 to 180 | Roll of the aircraft, positive leaning right. |
| `attitude_yaw` | ° | 0 to 360, excluded | Heading: where the nose points. |
| `gimbal_pitch` | ° | -180 to 180 | Pitch of the camera from the horizon, positive up: -90 looks straight down. |
| `gimbal_roll` | ° | -180 to 180 | Roll of the camera, positive leaning right. |
| `gimbal_yaw` | ° | 0 to 360, excluded | Where the camera points, from the north and not from the nose. |

A log that gives the camera's yaw from the nose MUST be converted: add `attitude_yaw`, and bring it back into 0 to 360.

### Home and pilot

| Id | Unit | Range | Definition |
|---|---|---|---|
| `home_latitude` | ° | -90 to 90 | Latitude of the home point. It can move during a flight. Missing until it is recorded. |
| `home_longitude` | ° | -180 to 180 | Longitude of the home point, likewise. |
| `distance_to_home` | m | ≥ 0 | Horizontal distance to the home point. |
| `distance_traveled` | m | ≥ 0 | Horizontal distance flown since the start of the log. |
| `return_home_height` | m | — | Height above the home point the aircraft climbs to before it returns, as set. |
| `height_limit` | m | — | Height above the takeoff point the aircraft may not pass, as set. |
| `pilot_latitude` | ° | -90 to 90 | Latitude of the pilot's remote or device. |
| `pilot_longitude` | ° | -180 to 180 | Longitude of the pilot's remote or device. |
| `distance_to_takeoff` | m | ≥ 0 | Horizontal distance to the takeoff point, in a flight without `distance_to_home`. |
| `distance_to_pilot` | m | ≥ 0 | Horizontal distance to the pilot. |

### Remote

| Id | Unit | Range | Definition |
|---|---|---|---|
| `stick_roll` | — | -1 to 1 | Command to move or lean right, negative left. |
| `stick_pitch` | — | -1 to 1 | Command to move or lean forward, negative back. |
| `stick_throttle` | — | -1 to 1 | Command to climb, negative to descend. |
| `stick_yaw` | — | -1 to 1 | Command to turn right, negative left. |
| `signal_uplink` | % | 0 to 100 | Strength of the link from the remote to the aircraft. |
| `signal_downlink` | % | 0 to 100 | Strength of the link from the aircraft to the remote. |
| `signal_strength` | % | 0 to 100 | Strength of the link between both, for a log that gives a single one. |

The sticks are named after their command, not their place, which depends on the mode of the remote. 0 is the center, and 1 the end of
the travel.

### Navigation

| Id | Unit | Range | Definition |
|---|---|---|---|
| `satellites` | — | ≥ 0 | Satellites used by the GNSS. |
| `gnss_signal_level` | — | 0 to 5 | Quality of the GNSS position, from 0, none, to 5. |
| `rtk_latitude_deviation` | m | ≥ 0 | Standard deviation of the RTK position, north-south. |
| `rtk_longitude_deviation` | m | ≥ 0 | Standard deviation of the RTK position, east-west. |
| `rtk_altitude_deviation` | m | ≥ 0 | Standard deviation of the RTK altitude. |
| `rtk_satellites` | — | ≥ 0 | Satellites used by the RTK receiver. |

A log with its own scale of quality MUST be brought to 0 to 5: 0 without a position, 5 for the best the receiver gives.

### Surroundings

| Id | Unit | Range | Definition |
|---|---|---|---|
| `wind_speed` | m/s | ≥ 0 | Speed of the wind, as the aircraft estimates it. |
| `wind_direction` | ° | 0 to 360, excluded | Direction the wind comes from, as the aircraft estimates it. |
| `obstacle_front` | m | ≥ 0 | Distance to the nearest obstacle in front of the aircraft. Missing out of range. |
| `obstacle_back` | m | ≥ 0 | Distance to the nearest obstacle behind the aircraft. Missing out of range. |
| `obstacle_left` | m | ≥ 0 | Distance to the nearest obstacle on the left of the aircraft. Missing out of range. |
| `obstacle_right` | m | ≥ 0 | Distance to the nearest obstacle on the right of the aircraft. Missing out of range. |
| `obstacle_up` | m | ≥ 0 | Distance to the nearest obstacle above the aircraft. Missing out of range. |
| `obstacle_down` | m | ≥ 0 | Distance to the nearest obstacle under the aircraft. Missing out of range. |
| `traffic` | — | — | The aircraft the drone receives around it, each with its position: [records](#traffic). |
| `traffic_count` | — | ≥ 0 | How many of them. Always computed from `traffic`. |

A log that gives the wind as a sector, such as north-east, gives the middle of the sector: 45.

### Batteries

The identifier is `battery_`, then the number of the pack and `_` when there are several, then the name below:

- `battery_voltage`: the battery, or the whole of the packs;
- `battery_1_voltage`: the first pack, `battery_2_cell_3_voltage`: the third cell of the second.

| Id | Unit | Range | Definition |
|---|---|---|---|
| `charge_level` | % | 0 to 100 | Charge left. |
| `voltage` | V | — | Voltage of the battery. |
| `current` | A | — | Current, **positive when discharging**. |
| `temperature` | °C | — | Temperature of the battery. |
| `remaining_capacity` | mAh | — | Charge left. |
| `cell_imbalance` | V | ≥ 0 | Voltage between the highest and the lowest cell. |
| `remaining_flight_time` | s | — | Flight time left, as the aircraft estimates it. |
| `time_to_return_home` | s | — | Time needed to return home. |
| `charge_to_return_home` | % | 0 to 100 | Charge needed to return home. |
| `charge_to_land` | % | 0 to 100 | Charge needed to land on the spot. |
| `time_to_land` | s | — | Time needed to land on the spot. |
| `low_threshold` | % | 0 to 100 | Charge under which the low battery warning rises, as set. |
| `critical_threshold` | % | 0 to 100 | Charge under which the critical battery warning rises, as set. |
| `cell_<n>_voltage` | V | — | Voltage of a cell, counted from 1. |

A cell voltage MUST be measured. The voltage of the pack divided by the number of cells isn't one.

Two more, for the whole battery only:

| Id | Unit | Range | Definition |
|---|---|---|---|
| `battery_power` | W | — | Power drawn from the battery. |
| `energy_used` | Wh | ≥ 0 | Energy drawn since the start of the log. |

### States

| Id | Definition |
|---|---|
| `flight_mode` | How the aircraft flies: with GNSS, sport, attitude, returning home… |
| `return_home_status` | The step of the return home: climbing, cruising, braking… |
| `motors_on` | Whether the motors turn. |
| `on_ground` | Whether the aircraft stands on the ground. |
| `gimbal_mode` | How the camera follows the aircraft. |
| `camera_recording` | Whether the camera records a video. |
| `camera_storage_state` | What is wrong with the camera's storage: full, slow, missing… |
| `remote_mode_switch` | The position of the flight mode switch on the remote. |
| `position_source` | Where the position comes from: GNSS, RTK, vision… |
| `rtk_solution` | How the RTK position was solved: fixed, float, single… |
| `gnss_unused` | Why the aircraft doesn't use its GNSS position: too few satellites, compass error… |
| `motor_start_failure` | Why the motors refused to start. |
| `motor_failure` | Why the motors failed. |
| `signal_lost_action` | What the aircraft does when it loses the remote: return home, land or hover, as set. |

The channels that tell a failure (`gnss_unused`, `motor_start_failure`, `motor_failure`, `camera_storage_state`) are in the
category `off` while there is none.

### Flags

States with two values, in the categories `on` and `off`. A flag that is never on MAY be left out.

| Id | Definition |
|---|---|
| `flag_compass_error` | The compass is disturbed or fails. |
| `flag_vibrating` | The aircraft vibrates too much. |
| `flag_out_of_limit` | The aircraft is past a limit set for it. |
| `flag_motor_blocked` | A motor is blocked. |
| `flag_insufficient_thrust` | The motors can't give the thrust asked for. |
| `flag_low_battery` | The charge is under the low threshold. |
| `flag_critical_battery` | The charge is under the critical threshold. |
| `flag_avoiding_obstacle` | The aircraft is going around an obstacle. |
| `flag_obstacle_braking` | The aircraft brakes before an obstacle. |
| `flag_near_distance_limit` | The aircraft is near its distance limit. |
| `flag_near_height_limit` | The aircraft is near its height limit. |
| `flag_at_distance_limit` | The aircraft is at its distance limit. |
| `flag_ascent_limited` | An obstacle above keeps the aircraft from climbing. |
| `flag_landing_confirmation` | The aircraft waits for the pilot to confirm the landing. |
| `flag_accelerometer_over_range` | The accelerometer measures past its range: a shock or strong vibrations. |
| `flag_barometer_failure` | The barometer failed in the air. |
| `flag_propeller_fell_off` | A propeller came off. |
| `flag_gimbal_stuck` | The gimbal is stuck. |

### When the log doesn't have a channel

A reader works out these channels where the flight doesn't have them, and only there: a recorded one is never replaced. Unless its
row says otherwise, a value is missing where one of those it comes from is.

| Id | Formula |
|---|---|
| `velocity_north`, `velocity_east` | [Change](#speeds-from-the-positions-and-the-height) of `latitude` and `longitude`, in meters. Where the flight has neither |
| `vertical_speed` | [Change](#speeds-from-the-positions-and-the-height) of `height_above_takeoff` |
| `horizontal_speed` | `hypot(velocity_north, velocity_east)` |
| `direction_of_travel` | `atan2(velocity_east, velocity_north)`, brought into 0 to 360. Missing under 0.1 m/s |
| `speed_3d` | `hypot(horizontal_speed, vertical_speed)` |
| `distance_traveled` | Sum of `horizontal_speed` over time, by trapezoids since the first frame. Nothing is added across a gap, nor next to a missing value. Then [mended from the positions](#distance-when-the-speed-is-wrong) |
| `distance_to_home` | [Distance](#distance-between-two-positions) from the aircraft to the home point |
| `distance_to_takeoff` | [Distance](#distance-between-two-positions) from the aircraft to the [`takeoff_position`](#summary). Where the flight has no `distance_to_home`, even computed |
| `distance_to_pilot` | [Distance](#distance-between-two-positions) from the aircraft to the pilot |
| `yaw_rate` | Change of `attitude_yaw` between the frames before and after, the short way round, divided by the time between them. Missing next to a gap |
| `cell_imbalance` | The highest less the lowest of the cells measured, of the same battery. Missing with fewer than two |
| `battery_power` | `battery_voltage × battery_current` |
| `energy_used` | Sum of `battery_power` over time, by trapezoids like `distance_traveled`, divided by 3,600 |
| `traffic_count` | The records of the last report of `traffic`, 0 once it no longer holds |
| `altitude_msl` | The elevation of the takeoff point, from an elevation model, plus `height_above_takeoff` |
| `height_above_ground` | `height_above_takeoff` less `ground_height_above_takeoff` |
| `ground_height_above_takeoff` | The elevation under the aircraft less the elevation under the takeoff point, from an elevation model |

They are applied in this order, as some build on others.

### Speeds from the positions and the height

The change per second between the first and the last frame within 1 s of the frame, before and after, that have a value: at least
the frames next to it, and never across a gap. Missing when they are less than 0.5 s apart.

Against the recorded speeds of 133 real flights, the highest horizontal speed found this way is between 6% under and 1% over for
eight flights in ten, the distance flown between 2% under and 5% over, and the highest climb between 20% under and 9% over.

### Distance when the speed is wrong

An aircraft carried by the wind can record speeds near 0 while its positions move. Those then count for `distance_traveled`:

1. The frames are cut into windows of 5 s or a little more, across the gaps too. A missing position ends a window, and the next one
   starts from there.
2. A window is wrong when the [distance](#distance-between-two-positions) between its ends is over what the speed adds in it, plus
   1 m for each second.
3. Where 3 windows or more are wrong in a row, each adds the distance between its ends, evenly over its time, in place of what the
   speed adds. Fewer don't count: a position corrected at once isn't a flight.

Against the distance recorded by 154 real flights, the rule changes 11 of them, and brings each of these closer.

## 6. States

A value of a state channel:

| Field | Type | Definition |
|---|---|---|
| `label` | text | The value for people, under the name the pilot knows: "P-GPS" |
| `category` | one of the list | What it means on any drone |
| `code` | integer, or missing | The number the log has for it |

The category makes flights of different makers comparable. A reader MUST rely on it, not on the label.

| Category | Meaning |
|---|---|
| `on`, `off` | Yes, no. For a failure: there is one, there is none |
| `manual` | The pilot controls the angles or the motors, with no leveling |
| `attitude` | Level by itself, but drifts with the wind |
| `positioning` | Holds its position |
| `sport` | Faster than positioning, with less protection |
| `automatic` | Flies by itself: waypoints, tracking, orbit |
| `takeoff`, `landing` | Taking off, landing by itself |
| `return_home` | Returning home |
| `other` | Anything else. A reader uses it for a category it doesn't know |

A log that names its flight modes in plain text keeps that text as the label, and its producer finds the category of each.

Only the changes are kept: the frame where each value starts, in order. Before the first one, the value is unknown.

## 7. Records

Some channels have **several records at a time**: none, one or ten, each with several fields. One such channel is defined today,
`traffic`; what has the same shape, such as objects followed by the camera, would be another.

What tells them from numbered channels is whether the set changes during the flight:

| The set | Example | Written as |
|---|---|---|
| Fixed for the whole flight, with a value at each frame | Two batteries, the cells of each, a second gimbal | Numbered channels: `battery_2_voltage`. They are charted, interpolated and exported like any other |
| Changing: things come and go, at their own times | The aircraft around | A channel of records |

- The data is a list of **reports**, in order of time. A report has its own time `t`, in seconds since the first frame, which needn't
  fall on a frame, and the list `records` of all those received then.
- The fields of the records are those of the channel, defined below.
- Records MUST be kept as received, not interpolated.
- A reader that shows one value at a time, such as a chart or a table, leaves these channels out. The number of records MAY be a sampled
  channel of its own: `traffic_count` for `traffic`.

### Traffic

The other aircraft around, as the drone received them: airplanes, helicopters, gliders, other drones. Each record is one aircraft:

| Field | Type | Definition |
|---|---|---|
| `id` | text | What tells the aircraft from the others |
| `id_type` | one of the list | What `id` is |
| `source` | one of the list, or missing | How it was received |
| `latitude`, `longitude` | ° | Its position |
| `height_above_drone` | m, or missing | Its height above the drone, negative under it |
| `altitude_msl` | m, or missing | Its altitude above mean sea level |
| `heading` | °, or missing | Its direction, clockwise from the true north |
| `horizontal_speed` | m/s, or missing | Its speed over the ground |
| `distance` | m, or missing | From the drone, horizontally |
| `severity` | a [severity](#8-events), or missing | The risk of a collision, as the drone judges it |

| `id_type` | `id` |
|---|---|
| `icao` | The ICAO address, 6 hexadecimal digits in lower case |
| `flarm` | The address of the FLARM device, 6 hexadecimal digits in lower case |
| `serial` | The serial number, as drones broadcast it by Remote ID |
| `other` | Anything else, good within this flight only. A reader uses it for a type it doesn't know |

The sources are `adsb`, `flarm`, `remote_id` and `other`.

- The same aircraft MUST have the same `id` and `id_type` in all the reports of a flight.
- An aircraft without a position is left out.
- A log with its own scale of risk is brought to the severities: `info` without any particular risk, `warning` when the pilot is told to
  act, `critical` when the aircraft is about to pass very close.
- An altitude above another reference than the sea, such as the ellipsoid, MUST be converted or left out.
- A report holds until the next one, 5 seconds at most.
- Where `height_above_drone` is missing, a reader MAY take `altitude_msl` less the drone's own; where `distance` is, the
  [distance](#distance-between-two-positions) between both positions.

## 8. Events

An event is something that happened at an instant.

| Field | Type | Definition |
|---|---|---|
| `t` | number | Seconds since the first frame. It MAY fall between two frames |
| `kind` | one of the list | What happened |
| `severity` | one of the list | How much it matters |
| `message` | text, or missing | Text for people. `{}` in it stands for the value |
| `value` | number, or missing | A measure the message tells, for the reader to show in the units of its user |
| `unit` | text, or missing | The unit of `value`, one of [section 2](#units). Empty for a count |
| `count` | integer from 1, 1 by default | How many it stands for: the photos of a burst |
| `origin` | `recorded`, the default, or `derived` | From the log, or found in the data by a reader |

| Severity | Meaning |
|---|---|
| `info` | Normal course of the flight |
| `caution` | Worth watching |
| `warning` | Needed the pilot's attention |
| `critical` | The aircraft or people were at risk |

| Kind | Comes from | What happened |
|---|---|---|
| `message` | The log | The app told the pilot something: a tip, a warning. The severity tells which |
| `photo` | The log | Photos were taken |
| `automatic_action` | The log | The aircraft acted by itself: it returned home or landed. The message tells why |
| `takeoff`, `landing` | [Section 10](#events-found-in-the-data) | It left the ground, came back to it |
| `video_start`, `video_stop` | [Section 10](#events-found-in-the-data) | A video started, stopped |
| `low_battery`, `critical_battery` | [Section 10](#events-found-in-the-data) | The aircraft raised its battery warning |
| `flight_mode`, `return_home`, `home_point`, `setting`, `battery_level`, `farthest`, `gnss_unused`, `signal_lost` | [The annex](#annex-more-events) | What a reader MAY add |
| `unknown` | — | What a reader uses for a kind it doesn't know. Never written |

- The events of the log have the origin `recorded`. A message without a severity in the log is `info`.
- What a state tells is given as the state, not as events: a producer gives `camera_recording`, and the reader finds where the
  videos start. A log that only tells when a video starts and stops gives the state from it; one that only tells when it starts
  gives `video_start` events, without the state.
- A reader MUST set aside the derived events it is given when it finds its own.

## 9. Metadata

What the log says once. Every field MAY be missing.

| Field | Type | Definition |
|---|---|---|
| `source.format` | text | The format of the log |
| `source.format_version` | text | Its version |
| `source.importer` | text | The producer and its version |
| `source.sha256` | text | SHA-256 of the file of the log, in lower case hexadecimal: it tells the flight from any other |
| `aircraft.name` | text | The name its owner gave it |
| `aircraft.manufacturer` | text | Its maker: "DJI" |
| `aircraft.model` | text | Its commercial name, without the maker: "Mini 4 Pro" |
| `aircraft.serial` | text | Its serial number |
| `aircraft.firmware` | text | Its firmware version |
| `remote` | device | The remote controller |
| `cameras`, `gimbals` | lists of devices | In the order of their numbers: the first is the one of `gimbal_pitch`, the second of `gimbal_2_pitch` |
| `batteries` | list | See below |
| `app.name` | text | The app that recorded the flight: "DJI Fly". "Third-party app" when the log only tells that it isn't its maker's |
| `app.platform` | text | The system it ran on: "iOS", "Android" |
| `app.version` | text | Its version |
| `address` | text | The address of the flight, as the app wrote it |
| `utc_offset` | integer, in seconds | The local time of the flight less UTC: 7,200 for UTC+2 |
| `reported` | object | Totals computed by the app: see below |

A device has `model`, `serial` and `firmware`, all texts. Each battery:

| Field | Type | Definition |
|---|---|---|
| `pack` | integer from 1, or missing | Which of several packs. Missing for the only battery, as in the identifiers |
| `serial`, `firmware` | text | |
| `cell_count` | integer | Cells in series |
| `cycle_count` | integer | Charge cycles |
| `full_capacity` | mAh | What it holds now, fully charged |
| `health` | % | What it holds now, against when new |

`reported` has `duration` (s), `distance` (m), `max_height` (m), `max_horizontal_speed` (m/s), `max_vertical_speed` (m/s),
`photos` and `video_time` (s). They are there to be compared with the computed ones, not to replace them.

- **Aircraft and batteries are told apart by their serial number**: a producer MUST leave out a placeholder, or several aircraft would
  pass for one.
- **A model MUST always have the same name**, as flights are grouped by it.
- **Serial numbers, positions, names and addresses are personal data.** A program that shares a flight SHOULD offer to leave them out.

## 10. Analysis

These rules make two programs find the same results in the same flight. They need nothing but the data of sections 2 to 9.

### In the air

A frame is in the air when `on_ground` is not `on`, and `motors_on` is `on` or absent.

Without `on_ground`, the height and the speeds stand for it. A frame is then on the ground when it is in one of these cases, and
in the air otherwise:

- `height_above_takeoff` is within 0.15 m of 0, and `horizontal_speed` and `vertical_speed` are within 0.05 m/s of 0. A missing
  value counts as 0.
- The aircraft stands still up to the last frame, or from the first one, for 5 s or more: both speeds within 0.05 m/s of 0, and the
  height within 0.15 m of that of the last or the first frame. The landing can be higher or lower than the takeoff. Standing still
  in the middle of the flight is not the ground: recent aircraft hover without moving at all.

Against the `on_ground` of 196 real flights, the air time found this way is within 5 s for 187 of them, and within 0.3 s for half.
Speeds computed from the positions or the height count as missing here: they tremble on the ground too. Without
`height_above_takeoff` either, the log can't tell: the air time, the takeoffs and the landings are missing.

The segments in the air are then cleaned, in this order:

1. Merge two segments less than 1 s apart.
2. Drop those shorter than 5 s.
3. Merge two segments less than 10 s apart.

### Phases

They cover the whole flight, one after the other:

| Phase | When |
|---|---|
| `ground` | Not in the air, or not known |
| `return_home` | In the air, with a flight mode in the category `return_home` |
| `flight` | In the air otherwise |

### Events found in the data

A reader MUST find these events, with the origin `derived` and no message:

| Kind | Rule | Severity |
|---|---|---|
| `takeoff` | The start of each segment in the air | `info` |
| `landing` | The end of each, unless the log ends in the air | `info` |
| `video_start` | Each time `camera_recording` becomes `on`, the first frame included | `info` |
| `video_stop` | Each time it becomes `off` after another value | `info` |
| `low_battery` | Each time `flag_low_battery` becomes `on` | `caution` |
| `critical_battery` | Each time `flag_critical_battery` becomes `on` | `critical` |

### Summary

One line for a flight in a list. What can't be computed is missing, not 0.

| Field | Unit | Definition |
|---|---|---|
| `start`, `end` | date | Of the first and the last frame |
| `duration` | s | From the first to the last frame |
| `air_time` | s | The time in the phases `flight` and `return_home`: the flight time |
| `takeoffs` | | Segments in the air |
| `takeoff_position` | [°, °] | The first position from the first takeoff on, else the first of the log |
| `home_position` | [°, °] | The first home point |
| `last_home_position` | [°, °] | The last one, if more than 10 m from the first |
| `area` | ° | `south`, `west`, `north`, `east` of all the positions |
| `distance_traveled` | m | The last value of the channel |
| `max_distance_to_home`, `max_distance_to_takeoff`, `max_distance_to_pilot` | m | Highest values |
| `max_height` | m | Highest `height_above_takeoff` |
| `max_horizontal_speed`, `max_ascent_speed`, `max_descent_speed` | m/s | Highest values, all positive |
| `charge_used` | points of % | First charge minus the last |
| `lowest_cell_voltage` | V | Of all the cells |
| `return_home_height`, `height_limit` | [m, m] | The lowest and the highest set |
| `satellites` | [n, n] | The fewest and the most, leaving out 0 |
| `photos` | | Sum of `count` of the photos, or `reported.photos` when higher |
| `videos` | | Number of `video_start` |
| `warnings` | | Events of severity `warning` or `critical`, those a reader added from [the annex](#annex-more-events) included |

## 11. JSON

The names of the fields, and the values of the lists, are those of this document: all in lower case, with `_` between words. A
field that is missing MAY be `null` or left out.

An event:

```json
{
  "t": 412.3,
  "kind": "farthest",
  "severity": "info",
  "message": "Farthest from home: {}, battery at 54%",
  "value": 1830.5,
  "unit": "m",
  "count": 1,
  "origin": "derived"
}
```

A value of a state:

```json
{ "label": "Sport", "category": "sport", "code": 31 }
```

A traffic report:

```json
{
  "t": 95.0,
  "records": [
    {
      "id": "3944ef",
      "id_type": "icao",
      "source": "adsb",
      "latitude": 48.8566,
      "longitude": 2.3522,
      "height_above_drone": 420.0,
      "altitude_msl": 610.0,
      "heading": 274.0,
      "horizontal_speed": 71.5,
      "distance": 5200.0,
      "severity": "info"
    }
  ]
}
```

The metadata:

```json
{
  "source": { "format": "ACME flight log", "format_version": "3", "importer": "acme-import 1.2.0" },
  "aircraft": { "name": "Blue one", "manufacturer": "ACME", "model": "Falcon 2", "serial": "AC20419", "firmware": "1.0.4" },
  "remote": { "model": "RC 2", "serial": "R7731", "firmware": "1.1" },
  "cameras": [{ "model": "Wide", "firmware": "2.1" }],
  "gimbals": [{ "firmware": "2.1" }],
  "batteries": [
    { "pack": 1, "serial": "B0417", "cell_count": 6, "cycle_count": 38, "full_capacity": 5870, "health": 97 }
  ],
  "app": { "name": "ACME Pilot", "platform": "Android", "version": "5.2" },
  "address": "Annecy, France",
  "utc_offset": 7200,
  "reported": { "duration": 1260.0, "photos": 12 }
}
```

How a whole flight is written to a file isn't specified yet: a columnar format is planned, with a column per channel named by its
identifier.

## 12. Conformance and evolution

### A producer

- MUST use the identifiers, units, signs and references of this document.
- MUST leave missing what the log doesn't have, and recognize the stand-ins of its format.
- MUST give times that never go back, and one value per frame.
- MUST NOT give another meaning to an identifier of this document: what is different takes one of [its own](#channels-of-your-own).
- MUST NOT pass computed channels for recorded ones, nor derived events for those of the log.
- SHOULD name states as the pilot knows them, and give each its category.

What logs often write another way:

| The log has | The flight has |
|---|---|
| Feet, miles per hour, kilometers per hour | Meters, meters per second |
| A current in milliamperes, or negative when discharging | Amperes, positive when discharging |
| Sticks as raw numbers, such as 364 to 1,684, or as percents | -1 to 1, with 0 at the center |
| One column named "altitude" | The channel of its real reference: most often `height_above_takeoff` |
| A heading from -180 to 180 | 0 to 360 |
| One column named "speed", above 0 in a climb on the spot | Nothing from it: it is the speed in three dimensions. `velocity_north` and `velocity_east` give `horizontal_speed` |
| A vertical speed positive down | Positive up |
| A flight mode in plain text | The text as the label, and its category |
| A column that says a photo is being taken | A `photo` event each time it turns on |
| A column that says a video is being recorded | The state `camera_recording` |
| A column that marks only the start of a video | A `video_start` event, recorded: the log can't tell when it stops |
| A 0 where the sensor has no value: a voltage, a distance measured | A missing value |
| A channel at 0 all along, for a sensor the aircraft doesn't have | No channel |
| Times that start late or go back | Times from 0, in order |
| A last row cut short | No such frame: its last number may be cut too |
| Messages without a severity | `message` events of severity `info` |
| A local time | `start` in UTC, and `utc_offset` |
| A position at 0°, 0° | A missing position |

To check a new one, compare a few flights with what the maker's app shows: the highest height, the sign of the vertical speed in a
climb, the heading along a straight line, the charge at the end, and the totals with `reported`.

### A reader

- MUST accept a flight where any channel or metadata is missing.
- MUST ignore the fields it doesn't know, and MUST NOT refuse a flight for a channel, a kind or a category it doesn't know.
- MUST NOT take a missing value for 0.
- MUST NOT replace a recorded channel by a computed one.
- SHOULD refuse data that doesn't hold together (a channel of the wrong length, a time that goes back) with an error that says what.

### Versions

The version is `major.minor`.

- **Minor**: something is added, a channel, a kind, a field. What was written before stays valid, and older readers set aside what
  they don't know.
- **Major**: something changed in a way older readers would get wrong. We plan never to need one.

Nothing is removed: what is abandoned stays here, marked so, with what replaces it.

To propose a channel, give its identifier, unit, range, sign and reference, and the formats that have it. One that a single maker has is
better as a channel of [its own](#channels-of-your-own) first.

## Annex: more events

This annex is a suggestion, not a rule. It lists events the reference implementation adds, as an app would announce them. A reader
MAY add them, others, or none; all have the origin `derived`.

| Kind | Rule | Severity |
|---|---|---|
| `flight_mode` | A mode that holds 2 s, other than the last one. Not for those of the categories `takeoff` and `landing` | `caution` to `attitude` or `manual`, else `info` |
| `return_home` | Each value of `return_home_status` in the category `on` | `caution` for braking or avoiding an obstacle, else `info` |
| `home_point` | The first home point, then each move of more than 10 m. Not within 5 s of a message that says it | `info` |
| `setting` | A change of `return_home_height` or `height_limit` of 0.5 m or more, that holds 2 s | `info` |
| `battery_level` | `battery_charge_level` reaches a multiple of ten or goes under it; the lowest, when it passes several at once | `info` |
| `farthest` | The highest `distance_to_home`, or else `distance_to_takeoff` | `info` |
| `gnss_unused` | `gnss_unused` is `on` for 2 s, from a frame in the air | `warning` |
| `signal_lost` | A gap of 2 s or more, in the air | `warning` from 5 s, else `caution` |

Where the log can't tell what is in the air, all of it counts for the last two.

## The Rust crate

`dronerefly-model` implements this model: the formulas of section 5, all of section 10 and the annex. The importers of
`dronerefly-import` are producers; the viewer, the exports and the commands are readers.

```toml
[dependencies]
dronerefly-model = { git = "https://github.com/dronerefly/dronerefly" }
```

### Building a flight

```rust
use std::collections::BTreeMap;
use dronerefly_model::{Channel, FlightData, FlightLog, Series, StateValue, States, Timeline};

// Three frames: on the ground, then in the air
let mut series = BTreeMap::new();
series.insert(Channel::HeightAboveTakeoff, Series::F32(vec![0.0, 2.0, 6.0]));
let mut states = BTreeMap::new();
states.insert(
    Channel::OnGround,
    States::from_frames([true, false, false].map(StateValue::bool)),
);

let flight = FlightLog::try_new(FlightData {
    timeline: Timeline::new(None, vec![0.0, 1.0, 2.0]),
    series,
    states,
    ..FlightData::default()
})?;

assert_eq!(flight.summary.max_height, Some(6.0));
// Between two frames, interpolated
assert_eq!(flight.value_at(Channel::HeightAboveTakeoff, 1.5), Some(4.0));
// A channel the log doesn't have
assert!(!flight.has(Channel::WindSpeed));
# Ok::<(), dronerefly_model::FlightError>(())
```

`try_new` checks the data and returns a `FlightError` when it doesn't hold together; `new` panics instead, for data made by the
program. Both add the channels the data doesn't have and find the derived events again. `is_computed(channel)` tells whether a
channel was added, and `data()` gives back what was recorded, to write it or to build the flight again.

### Channels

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

### Reading a flight

| To get | Call |
|---|---|
| A channel | `series(channel)`, `states(channel)` |
| A value at a time | `value_at(channel, t)`, `state_at(channel, t)` |
| The same, guessed across a gap | `value_guessed_at(channel, t)` |
| The positions | `track()` |
| The next or previous event | `next_event_after(t, filter)`, `previous_event_before(t, filter)` |
| The videos | `recordings()`, `recording_at(t)` |
| The phase, the aircraft around | `phase_at(t)`, `traffic_at(t)` |

Three modules go further than this document: `alerts` (values that call for attention), `cells` (cells wearing out) and `performance` (answer
to the yaw stick, range of a full charge).

### Where it differs from this document

- Two rules read texts in English: the severity of the steps of a return home (the labels "Braking" and "Bypassing"), and the
  home point a message says already.
- `area` is wrong for a flight across the 180° meridian.
- `height_above_ground`, `ground_height_above_takeoff` and the computed `altitude_msl` are only named here: the elevation isn't in
  the log, and whoever has it computes them.
- The channels of a second gimbal or camera, such as `gimbal_2_pitch`, aren't there yet.

### Changing it

This file and the code go together. Tests check that every channel is here, that no identifier changed, and that the examples
work. To add a channel: the `Channel` enum, then what the compiler asks for, its identifier in the list of the test, and its line here.
