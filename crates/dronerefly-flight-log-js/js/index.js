// In a page or a worker: the files of the package are fetched beside this one, where bundlers put
// them too.

import { reader } from "./flight.js";

async function fetchBytes(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}

export const { open, readHeader, logId } = reader({
  wasm: async () => new URL("./wasm/dronerefly_flight_log_js_bg.wasm", import.meta.url),
  timeZones: (from) => fetchBytes(from ?? new URL("./timezones.tzb", import.meta.url)),
});
