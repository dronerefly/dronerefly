# dronerefly-session

A flight being replayed, without its display: the open flight, its clock, and the commands that act on them, as [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) uses it.

- **Commands by name.** `playback_seek`, `flight_open` and the others take their parameters as JSON: the same for a button, a shortcut or a script.
- **Told, not guessed.** Each command says what it needs and what it changes.
- **No display, no files.** The host reads the files and gives their bytes. `flight_open` takes a [`.refly`](https://dronerefly.com/docs/format/).

```sh
cargo add dronerefly-session dronerefly-model serde_json
```

## Quick start

```rust,no_run
use std::sync::Arc;

use dronerefly_model::Flight;
use dronerefly_session::{commands, Call, Dispatched, Session};
use serde_json::json;

fn replay(flight: Arc<Flight>) {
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

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-session is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
