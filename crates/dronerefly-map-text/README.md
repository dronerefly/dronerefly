# dronerefly-map-text

The names on the map of [`dronerefly-map`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-map), laid out and cut in triangles by [epaint](https://docs.rs/epaint) in the fonts of your app.

It is a part of [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views), to take alone for a map of your own. Its API follows the needs of the views, and changes with them.

```sh
cargo add dronerefly-map-text
```

## How it works

`Typeface` holds the fonts. Give one to the `Labels` of the views, which place the names on the map.

## The DroneRefly crates

| Crate | What it is for |
|---|---|
| [`dronerefly-flight-log`](https://dronerefly.com/docs/flight-log/rust/) | Read the logs of every drone, and write `.refly`, GPX, KML, GeoJSON and CSV |
| [`dronerefly-flight-views`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-flight-views) | Show a flight in an egui app: the map in 3D, the charts, the instruments |
| [`dronerefly-format`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-format) | Read and write `.refly` files alone |
| [`dronerefly-model`](https://github.com/dronerefly/dronerefly/tree/main/crates/dronerefly-model) | Build a flight of your own, in the Refly format |
| [`dronerefly`](https://dronerefly.com/docs/cli/) | Convert logs from the command line |

## Links

- [API](https://docs.rs/dronerefly-map-text)
- [The Refly format](https://dronerefly.com/docs/format/)
- [Source and issues](https://github.com/dronerefly/dronerefly)

## License

MIT
