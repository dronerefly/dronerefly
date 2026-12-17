// In Node: the files of the package are read from the disk.

import { readFile } from "node:fs/promises";

import { converter } from "./convert.js";

export const { convert, exportFlight, readHeader } = converter({
  wasm: () => readFile(new URL("./wasm/dronerefly_convert_js_bg.wasm", import.meta.url)),
  timeZones: (from) => readFile(from ?? new URL("./timezones.tzb", import.meta.url)),
});
