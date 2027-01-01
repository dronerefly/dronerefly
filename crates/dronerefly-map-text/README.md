# dronerefly-map-text

The names on the map of [`dronerefly-map`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map), laid out and cut in triangles in the fonts of your app.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for a map of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-map-text
```

## How it works

`Typeface` holds the fonts, shapes the names with [harfrust](https://docs.rs/harfrust) and draws their letters with [skrifa](https://docs.rs/skrifa) and [zeno](https://docs.rs/zeno). Give one to the `Labels` of the views, which place the names on the map.

## Part of DroneRefly

[DroneRefly](https://github.com/dronerefly/dronerefly) is open source tools for the flight logs of every drone. See [all its packages](https://github.com/dronerefly/dronerefly#packages) and [the Refly format](https://dronerefly.com/docs/format/).

## License

dronerefly-map-text is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
