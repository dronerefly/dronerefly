# @dronerefly/convert

Flight logs turned into `.refly` flight files, in a page, in a worker or in Node. Nothing is sent anywhere: the log stays where it is read.

It reads DJI flight records (`.txt`), the CSV of Litchi and Airdata, the logs of DroneDeploy, the flights of Parrot, the logs of Autel's apps (`autel_*`, with or without `.bin`), those in the GUTMA format, the logs of ArduPilot (`.bin`, `.log`) and PX4 (`.ulg`), and the Blackbox logs of Betaflight and INAV, for aircraft with a GPS (`.bbl`, `.bfl`).

```js
import { convert, exportFlight, readHeader } from "@dronerefly/convert";

const { refly, meta, summary } = await convert(file.name, await file.arrayBuffer());
const gpx = await exportFlight(refly, "gpx");   // or kml, geojson, csv
const listed = await readHeader(refly);         // meta and summary, without reading the rest
```

A rejected promise has an `Error` with a `code`: `unknown_format`, `damaged`, `unsupported_version`, `keychains_needed`, `keychains_failed` or `export_failed`.

## Encrypted DJI logs

Those of version 13 and later need keys that DJI gives for an API key. Keep that key on your server, which passes the request on:

```js
await convert(file.name, bytes, {
  keychains: async (request) => {
    const response = await fetch("/keychains", { method: "POST", body: JSON.stringify(request) });
    if (!response.ok) throw new Error(`keychains: ${response.status}`);
    return response.json();   // the `data` of DJI's answer
  },
});
```

Your server posts the request as it is to `https://dev.dji.com/openapi/v1/flight-records/keychains`, with the headers `Content-Type: application/json` and `Api-Key`.

## Local time

Few logs tell it: it is found from the takeoff, with a map of the time zones of 3.5 MB in the package, loaded for the first flight that needs it. `timeZones` gives another place for this file, or `false` to do without: `meta.utcOffset` is then null for these flights.

## In a worker

A long log takes a moment to read, during which a page would freeze. In a worker:

```js
// convert-worker.js
import { convert } from "@dronerefly/convert";

onmessage = async ({ data: file }) => {
  const { refly } = await convert(file.name, await file.arrayBuffer());
  postMessage(refly, [refly.buffer]);
};
```

The page needs `wasm-unsafe-eval` if it has a Content Security Policy.

## License

MIT. The map of the time zones is © OpenStreetMap contributors, under the [ODbL](https://opendatacommons.org/licenses/odbl/).
