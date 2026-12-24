/** Reads a log of any format we know, and gives its flight as a .refly */
export function convert(
  name: string,
  log: Uint8Array | ArrayBuffer,
  options?: ConvertOptions,
): Promise<Converted>;

/** A .refly in another format */
export function exportFlight(
  refly: Uint8Array | ArrayBuffer,
  format: "gpx" | "kml" | "geojson" | "csv" | "refly",
  options?: ExportOptions,
): Promise<Uint8Array>;

/** What a list of flights shows, read without the rest of the file */
export function readHeader(
  refly: Uint8Array | ArrayBuffer,
): Promise<{ meta: FlightMeta; summary: FlightSummary }>;

export interface ConvertOptions {
  /**
   * The keys of an encrypted log, from a server that holds the DJI key. Called again with the next
   * request when it fails or gives nothing: DJI refuses those made for another of its apps.
   */
  keychains?: (request: KeychainsRequest) => Promise<Keychains | null | undefined>;
  /**
   * Where the map of the time zones is, a URL, or a path in Node: the package's own by default,
   * loaded for the first flight that needs it. `false` to leave the local time unknown.
   */
  timeZones?: string | URL | false;
}

export interface ExportOptions {
  /** Name of the track, in GPX and KML: the aircraft's by default */
  name?: string;
  /** Whether the serial numbers are in the file, in GeoJSON and .refly: true by default */
  serials?: boolean;
  /** Whether the images the log holds are in the file, in .refly: true by default */
  images?: boolean;
}

export interface Converted {
  refly: Uint8Array;
  meta: FlightMeta;
  summary: FlightSummary;
}

/** What the promises are rejected with */
export interface ConvertError extends Error {
  code:
    | "unknown_format"
    | "damaged"
    /** A .refly newer than this package */
    | "unsupported_version"
    /** Encrypted, and no `keychains` was given */
    | "keychains_needed"
    | "keychains_failed"
    | "export_failed";
}

/** What the DJI API is asked, to send as it is */
export interface KeychainsRequest {
  version: number;
  department: number;
  keychainsArray: object[][];
}

/** What the DJI API answers, in `data` */
export type Keychains = { featurePoint: string; aesKey: string; aesIv: string }[][];

export interface Device {
  readonly model: string | null;
  readonly serial: string | null;
  readonly firmware: string | null;
}

export interface FlightMeta {
  /** SHA-256 of the log it comes from: the same flight has the same everywhere */
  readonly id: string | null;
  /** "DJI flight record", "Litchi CSV"… */
  readonly format: string;
  /** What read the log, with its version: convert the log again when it changes */
  readonly importer: string;
  /** Present when its values were rounded to the precision of the sensors, for a smaller file */
  readonly rounded?: true;
  readonly aircraft: Device & { readonly name: string | null; readonly manufacturer: string | null };
  readonly remote: Device | null;
  readonly cameras: readonly Device[];
  readonly gimbals: readonly Device[];
  readonly batteries: readonly {
    /** From 1, null for the only one */
    readonly pack: number | null;
    readonly serial: string | null;
    readonly cellCount: number | null;
    readonly cycleCount: number | null;
    /** Milliampere-hours */
    readonly fullCapacity: number | null;
    /** Percent of its capacity when new */
    readonly health: number | null;
    readonly firmware: string | null;
  }[];
  readonly app: {
    readonly name: string | null;
    readonly platform: string | null;
    readonly version: string | null;
  } | null;
  readonly address: string | null;
  /** Seconds the local time of the flight is ahead of UTC, null when unknown */
  readonly utcOffset: number | null;
}

export type Position = readonly [latitude: number, longitude: number];
type Range = readonly [lowest: number, highest: number];

/** Meters, seconds, meters per second, volts and percent */
export interface FlightSummary {
  readonly start: Date | null;
  readonly end: Date | null;
  readonly duration: number;
  readonly airTime: number | null;
  readonly takeoffs: number | null;
  readonly takeoffPosition: Position | null;
  readonly homePosition: Position | null;
  /** When it moved during the flight */
  readonly lastHomePosition: Position | null;
  readonly returnHomeHeight: Range | null;
  readonly heightLimit: Range | null;
  readonly satellites: Range | null;
  readonly area: {
    readonly south: number;
    readonly west: number;
    readonly north: number;
    readonly east: number;
  } | null;
  readonly distanceTraveled: number | null;
  readonly maxDistanceToHome: number | null;
  /** In the logs that don't tell the home point */
  readonly maxDistanceToTakeoff: number | null;
  readonly maxDistanceToPilot: number | null;
  /** Above the takeoff */
  readonly maxHeight: number | null;
  readonly maxHorizontalSpeed: number | null;
  readonly maxAscentSpeed: number | null;
  readonly maxDescentSpeed: number | null;
  readonly chargeUsed: number | null;
  readonly lowestCellVoltage: number | null;
  readonly photos: number;
  readonly videos: number;
  /** Events of warning severity or higher */
  readonly warnings: number;
}
