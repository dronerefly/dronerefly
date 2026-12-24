# dronerefly-flight-views

The views of a drone flight log viewer as [egui](https://github.com/emilk/egui) widgets, for your own app: the map in 2D and 3D, the charts, the instruments and the lists, all on one clock.

![Refly, the app made of these views: the flight on the satellite map in 3D, its states, its events and its details](https://dronerefly.com/guides/flight.webp)

*[Refly](https://app.dronerefly.com), an app made of these views.*

- **Your layout.** You draw each view where you want it. The crate opens no window and no file, and saves nothing.
- **One clock.** Play or seek once: every view follows.
- **Every drone.** The views read one model, that of the [`.refly`](https://dronerefly.com/docs/format/) files, which the logs of DJI, ArduPilot, PX4, Betaflight, Parrot, Autel and more become.
- **Desktop and web.** The same code builds for `wasm32-unknown-unknown`.
- **Also in JavaScript**: [`@dronerefly/flight-views`](https://dronerefly.com/docs/flight-views/).

```sh
cargo add dronerefly-flight-views dronerefly-session dronerefly-flight-log
```

## Quick start

```rust,no_run
use std::sync::Arc;

use dronerefly_flight_views::panels::charts::Chart;
use dronerefly_flight_views::panels::map::MapOverlays;
use dronerefly_flight_views::panels::{Pane, View};
use dronerefly_flight_views::{install_map_renderer, Viewer, ViewerOptions};
use dronerefly_model::FlightLog;
use dronerefly_session::Session;

struct Player {
    viewer: Viewer,
    views: [View; 2],
}

impl Player {
    /// `render_state` is that of egui's wgpu backend: eframe's `cc.wgpu_render_state`
    fn new(
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        flight: Arc<FlightLog>,
    ) -> Self {
        install_map_renderer(render_state);
        let mut session = Session::new();
        session.set_flight(flight);
        Player {
            viewer: Viewer::new(ctx, session, ViewerOptions::default()),
            views: [View::new(Pane::Map), View::new(Pane::Chart(Chart::Battery))],
        }
    }

    /// Each frame, before drawing
    fn logic(&mut self, ctx: &egui::Context) {
        self.viewer.begin_frame(ctx);
        self.viewer.logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.viewer.set_views(self.views.iter_mut(), MapOverlays::default());
        ui.columns(2, |columns| {
            for (column, view) in columns.iter_mut().zip(&mut self.views) {
                self.viewer.show(column, view);
            }
        });
        self.viewer.end_views(); // the views whose options the user changed, to save
    }
}
```

The flight comes from a log or a `.refly`, by [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/): `open(bytes, OpenOptions::default())?.into_log()`.

## The views

| `Pane` | What it shows |
|---|---|
| `Map` | The track over the map or the satellite images, in 2D or over the relief in 3D |
| `Chart(…)` | The height, the speed, the battery, the signal, the motors and more |
| `Attitude`, `Sticks`, `Proximity` | The aircraft as it leans, what the pilot does, the obstacles around |
| `Events`, `Details`, `Frames` | What happened, what the log says of the flight, its values as a table |
| `Analyser`, `StepResponse` | The frequencies of a channel, and how the gyro answers its setpoint |

`Viewer::timeline` draws the timeline, `Viewer::events` tells what happened and `Viewer::execute` runs a command of the session: play, seek, open.

## `.refly`, one format for every drone

A [`.refly`](https://dronerefly.com/docs/format/) holds a whole flight, with the same names, units and signs whatever the drone, in a fraction of the log's size: 5.6 MB for a PX4 log of 38.8 MB, 3.4 MB once compact. It is plain Parquet, which DuckDB, pandas and Polars read too.

## Good to know

- **Map tiles.** By default they come from Esri (satellite), OpenFreeMap (map, buildings) and Mapterhorn (relief), each under its own terms. `MapSources` takes yours, and `MapSources::none()` makes no request. The flight itself is sent nowhere, but the tiles asked tell where it was.
- **Same egui.** Your app must use the same version of egui as this crate, with wgpu as its renderer: the map draws with it.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT. The fonts it draws with, Inter and Geist Mono, are under the SIL Open Font License.
