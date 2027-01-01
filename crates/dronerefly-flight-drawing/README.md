# dronerefly-flight-drawing

The views of a flight as drawing orders, and what the pointer does in them. It knows no UI framework and no browser: a host gives it a flight, a time and a size, carries out the orders on its canvas, and passes on its events.

- `chart`: a chart of the flight's channels, with its playhead
- `time`: the time a view shows, and where each moment is across it
- `hands`: what a press, a drag, a wheel or two fingers do to that time
- `states`, `attitude`, `sticks`, `proximity`, `thrust`: the small views
- `over`: what lies over the map, as the battery, the figures or the legend
- `paint`: the orders, and the colors in light and in dark
- `map`: the flight on the map, frame by frame, what the user has it show and what their hands do on it. A host gives it the tiles, and draws its frames with `dronerefly-map-wgpu`

The app of `apps/nsh` draws with it on the canvas of NSH. The example shows the same views and the same map in a page: see `examples/web`.

## License

dronerefly-flight-drawing is available under the MIT license. See the [LICENSE](https://github.com/dronerefly/dronerefly/blob/main/LICENSE) file for more info.
