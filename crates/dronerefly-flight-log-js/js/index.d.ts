import type { NumberChannelId, StateChannelId } from "./channels.js";

export type { NumberChannelId, StateChannelId };

/**
 * Reads the flight of a log of any format we know, a .refly among them. A `File` brings its name;
 * bytes are recognized without, or give it in `name`.
 */
export function open(log: Blob | Uint8Array | ArrayBuffer, options?: OpenOptions): Promise<Flight>;

/** What a list of flights shows, read from a .refly without the rest of the file */
export function readHeader(
  refly: Uint8Array | ArrayBuffer,
): Promise<{ meta: FlightMeta; summary: FlightSummary }>;

/**
 * The id of a log without reading its flight, nor needing its keys: the SHA-256 of its file, or for a
 * .refly that of the log it was made from. It is the `meta.id` of the flight.
 */
export function logId(log: Blob | Uint8Array | ArrayBuffer): Promise<string>;

export interface OpenOptions {
  /** The format of the log, when you know it: found from the file without */
  format?: LogFormat;
  /** The file's name, for bytes: it helps to find the format, and is in the messages of errors */
  name?: string;
  /**
   * The keys of an encrypted log, from a server that holds the DJI key. Called again with the next
   * request when it fails or gives nothing: DJI refuses those made for another of its apps.
   */
  keychains?: (request: KeychainsRequest) => Promise<Keychains | null | undefined>;
  /**
   * Where the map of the time zones is, a URL, or a path in Node: without, that of the package,
   * loaded for the first flight that needs it. False leaves the local time unknown.
   */
  timeZones?: string | URL | false;
}

export type ExportFormat = "refly" | "gpx" | "kml" | "geojson" | "csv";

/** A flight, read once: its methods answer at once */
export interface Flight {
  readonly meta: FlightMeta;
  readonly summary: FlightSummary;
  readonly analysis: FlightAnalysis;
  /** Those it has, recorded or worked out from the others */
  readonly channels: readonly Channel[];
  /** The takeoffs, the warnings, the photos, the changes of mode…, in order */
  readonly events: readonly FlightEvent[];
  /** A row per step of time, with the value of each channel then */
  frames<C extends ChannelId>(options: FramesOptions & { channels: readonly C[] }): Frame<C>[];
  frames(options?: FramesOptions): AnyFrame[];
  /** A channel of numbers alone, in typed arrays, for a chart */
  series(channel: NumberChannelId | (string & {}), options?: SeriesOptions): Series;
  /** Several of them at the same times, for the curves of one chart */
  series<C extends NumberChannelId | (string & {})>(channels: readonly C[], options?: SeriesOptions): SeriesSet<C>;
  /** The bytes of a file of the flight */
  export(format: "csv", options?: ExportOptions & FramesOptions): Uint8Array;
  export(format: ExportFormat, options?: ExportOptions): Uint8Array;
  /** Frees its memory now, rather than once nothing holds it any more */
  free(): void;
}

export interface FramesOptions {
  /**
   * Rows a second, 10 by default: 1 for a row a second, 0.1 for one every ten seconds. Never more
   * than the fastest stream of the log records.
   */
  rate?: number;
  /** The records of this stream as they are, in place of rows at a rate: each channel tells its own */
  stream?: string;
  /** Only these channels: without, all those with values */
  channels?: readonly ChannelId[];
  /** Seconds of the flight, included */
  from?: number;
  /** Seconds of the flight, included */
  to?: number;
}

export interface SeriesOptions {
  /**
   * Values a second. Without, those of the log as they are; for several channels it didn't record
   * together, 10.
   */
  rate?: number;
  /** Seconds of the flight, included */
  from?: number;
  /** Seconds of the flight, included */
  to?: number;
  /** At most this many values, the lowest and the highest of each channel kept: for a chart */
  points?: number;
}

export interface ExportOptions {
  /** Name of the track, in GPX and KML: the aircraft's by default */
  name?: string;
  /** Whether the serial numbers are in the file, in GeoJSON and .refly: true by default */
  serials?: boolean;
  /** Whether the images the log holds are in the file, in .refly: true by default */
  images?: boolean;
  /** Rounds the values to the precision of the sensors, for a smaller .refly: false by default */
  compact?: boolean;
}

/** As in a .refly: "height_above_takeoff", "battery_charge_level". A log can have some of its own */
export type ChannelId = NumberChannelId | StateChannelId | (string & {});

/** The value of a channel in a row: null when the log has none then */
export type ChannelValue<C extends ChannelId> = C extends NumberChannelId
  ? number | null
  : C extends StateChannelId
    ? string | null
    : number | string | null;

/** A row, with the channels asked for */
export type Frame<C extends ChannelId> = {
  /** Seconds since the start of the flight, `summary.start` */
  t: number;
} & { [K in C]: ChannelValue<K> };

/** A row, with the channels the flight has */
export type AnyFrame = { t: number } & { [K in NumberChannelId]?: number | null } & {
  [K in StateChannelId]?: string | null;
};

export interface Series {
  /** Seconds since the start of the flight */
  readonly t: Float64Array;
  /** NaN when missing */
  readonly values: Float64Array;
}

export interface SeriesSet<C extends ChannelId = ChannelId> {
  /** Seconds since the start of the flight, for all the channels */
  readonly t: Float64Array;
  /** By channel, NaN when missing */
  readonly values: { readonly [K in C]: Float64Array };
}

export interface Channel {
  readonly id: ChannelId;
  readonly label: string;
  readonly description: string;
  /** Those of "records", as the aircraft around, have several at a time: they aren't in the rows */
  readonly kind: "number" | "state" | "records";
  /** "m", "m/s", "°"…, null for a state */
  readonly unit: string | null;
  /** Decimals to show */
  readonly precision: number;
  /** Worked out from others, as the log doesn't have it */
  readonly computed: boolean;
  /** What recorded it with others, at the same times */
  readonly stream: string | null;
}

/** What `open` and `readHeader` are rejected with, and what `export` throws */
export interface FlightError extends Error {
  code:
    | "unknown_format"
    | "damaged"
    /** A .refly newer than this package */
    | "unsupported_version"
    /** Encrypted, and no `keychains` was given */
    | "keychains_needed"
    | "keychains_failed"
    | "export_failed"
    /** Read after `free` */
    | "freed";
}

/** What the DJI API is asked, to send as it is */
export interface KeychainsRequest {
  version: number;
  department: number;
  keychainsArray: object[][];
}

/** What the DJI API answers, in `data` */
export type Keychains = { featurePoint: string; aesKey: string; aesIv: string }[][];

// The same in @dronerefly/flight-log and @dronerefly/flight-views: a test of flight-log compares them

export type LogFormat =
  | "dji"
  | "ardupilot"
  | "px4"
  | "blackbox"
  | "litchi"
  | "airdata"
  | "dronedeploy"
  | "parrot"
  | "autel"
  | "gutma"
  | "refly";

export interface FlightEvent {
  /** Seconds since the start of the flight */
  readonly t: number;
  /** "takeoff", "low_battery", "flight_mode"…: more may come */
  readonly kind: string;
  readonly severity: "info" | "caution" | "warning" | "critical";
  readonly message: string | null;
  /** The photos of a series, 1 for the others */
  readonly count: number;
}

export interface Device {
  readonly model: string | null;
  readonly serial: string | null;
  readonly firmware: string | null;
}

export interface FlightMeta {
  /** SHA-256 of the log it comes from: the same flight has the same everywhere */
  readonly id: string | null;
  /** The id of the log's format: "dji", "litchi"… Any other in a `.refly` made by another program */
  readonly format: LogFormat | (string & {});
  /** Its name, for people: "DJI flight record" */
  readonly formatName: string | null;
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

/** The totals of the flight, as its `.refly` keeps them: meters, seconds, meters per second, volts and percent */
export interface FlightSummary {
  readonly start: Date | null;
  readonly end: Date | null;
  /** From the first to the last record */
  readonly duration: number;
  readonly airTime: number | null;
  readonly takeoffs: number | null;
  readonly takeoffPosition: Position | null;
  readonly homePosition: Position | null;
  /** When the home point moved during the flight */
  readonly lastHomePosition: Position | null;
  /** The lowest and highest set during the flight */
  readonly returnHomeHeight: Range | null;
  readonly heightLimit: Range | null;
  /** The fewest and most seen, once some were */
  readonly satellites: Range | null;
  readonly area: {
    readonly south: number;
    readonly west: number;
    readonly north: number;
    readonly east: number;
  } | null;
  readonly distanceTraveled: number | null;
  readonly maxDistanceToHome: number | null;
  /** In the logs that don't tell the distance to home */
  readonly maxDistanceToTakeoff: number | null;
  readonly maxDistanceToPilot: number | null;
  /** Above the takeoff */
  readonly maxHeight: number | null;
  readonly maxHorizontalSpeed: number | null;
  readonly maxAscentSpeed: number | null;
  /** Positive */
  readonly maxDescentSpeed: number | null;
  /** Percentage points */
  readonly chargeUsed: number | null;
  readonly lowestCellVoltage: number | null;
  readonly photos: number;
  readonly videos: number;
  /** Events of warning severity or higher */
  readonly warnings: number;
}

/** What its channels come to beyond the summary, worked out when read */
export interface FlightAnalysis {
  /** Above the sea */
  readonly maxAltitude: number | null;
  /** The time in each, the longest first */
  readonly flightModes: readonly { readonly mode: string; readonly time: number }[];
  /** The mean delay of the heading after the yaw stick, in seconds */
  readonly yawResponse: { readonly left: number | null; readonly right: number | null } | null;
  /** How long and how far a full charge would carry the aircraft at the flight's pace */
  readonly fullCharge: { readonly time: number; readonly distance: number | null } | null;
  /** What the aircraft does when the link is lost, as set at the end */
  readonly signalLostAction: string | null;
  /** One per battery of `meta.batteries`, in their order, or one for the whole battery */
  readonly batteries: readonly BatteryAnalysis[];
}

/** A battery over the flight */
export interface BatteryAnalysis {
  /** From 1; null for the only battery */
  readonly pack: number | null;
  /** Percent, at the start and at the end */
  readonly charge: readonly [start: number, end: number] | null;
  /** mAh */
  readonly consumed: number | null;
  readonly voltage: Range | null;
  readonly lowestCell: number | null;
  /** The widest gap between its highest and lowest cell, in volts */
  readonly cellImbalance: number | null;
  /** Seconds in the air out of their zones: past caution, then danger */
  readonly cells: {
    readonly time: number;
    readonly unbalanced: readonly [caution: number, danger: number];
    readonly low: readonly [caution: number, danger: number];
    /** The cell that sagged most, from 1, when one stands out */
    readonly weakCell: number | null;
  } | null;
  /** °C */
  readonly temperature: Range | null;
  /** Amperes */
  readonly peakCurrent: number | null;
}

// The end of what is the same
