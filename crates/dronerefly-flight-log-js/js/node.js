// In Node: the files of the package are read from the disk.

import { readFile } from "node:fs/promises";

import { reader } from "./flight.js";

export const { open, readHeader, logId } = reader({
  wasm: () => readFile(new URL("./wasm/dronerefly_flight_log_js_bg.wasm", import.meta.url)),
  timeZones: (from) => readFile(from ?? new URL("./timezones.tzb", import.meta.url)),
});
