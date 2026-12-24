# dronerefly-session

A flight being replayed, without its display: the open flight, its clock, and the commands that act on them, as [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) uses it.

- **Commands by name.** `playback_seek`, `flight_open` and the others take their parameters as JSON: the same for a button, a shortcut or a script.
- **Told, not guessed.** Each command says what it needs and what it changes.
- **No display, no files.** The host reads the files and gives their bytes. `flight_open` takes a [`.refly`](https://dronerefly.com/docs/format/).

```sh
cargo add dronerefly-session
```

## Quick start

```rust,no_run
use std::sync::Arc;

use dronerefly_model::FlightLog;
use dronerefly_session::{commands, Call, Dispatched, Session};
use serde_json::json;

fn replay(flight: Arc<FlightLog>) {
    let mut session = Session::new();
    session.set_flight(flight);

    session.seek(60.0);
    session.play();
    session.tick(0.1); // as time passes, while it plays

    // The same by its name, for a script
    if let Dispatched::Done(Err(error)) = session.dispatch(Call::new("playback_pause", json!({}))) {
        eprintln!("{error}");
    }

    for command in commands() {
        println!("{}", command.id);
    }
}
```

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [API](https://docs.rs/dronerefly-session)
- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT
