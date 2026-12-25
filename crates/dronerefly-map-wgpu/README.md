# dronerefly-map-wgpu

The map of [`dronerefly-map`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map) drawn with [wgpu](https://wgpu.rs), into an image its host shows.

- **For any wgpu app.** It needs no UI framework.
- **Several maps at once.** One `Renderer` a device, and an image a view.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for a map of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-map-wgpu
```

## How it works

`Renderer::prepare` draws the `Frame` of a view into its own image. `Renderer::paint` then copies that image into the host's frame, in the viewport the host set.

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-map-wgpu is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
