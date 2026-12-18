/**
 * @dronerefly/player: each view of a flight in a canvas of the page, on WebGPU.
 *
 * Rules:
 * - keys and the values of options are in camelCase
 * - ids that come from the flight file (channels, kinds of events, states) are as in the file
 * - times are seconds since the flight's first frame; measures are in SI units, angles in degrees
 * - what is missing is null, never NaN nor undefined, but in the typed arrays, where it is NaN
 * - options are merged: over the defaults at `mount`, over the current ones at `set`. So are the objects
 *   within them, `hud: { legend: false }` leaving the rest; a list is replaced whole. One that is wrong
 *   throws with the code "options", and nothing changes
 * - setting an option never raises "change": only the user does
 */
/** Loads the wasm the first time, then starts a player. Rejects with "no_gpu" where it can't draw. */
export function createPlayer(options?: PlayerOptions): Promise<Player>;

// ───────────────────────────── Player ─────────────────────────────

export interface PlayerOptions extends Partial<Settings> {
  /** The folder the wasm is served from: the script's by default */
  assets?: string;
}

/** What every view follows. Changed at any time with `player.set`. */
export interface Settings {
  /** "system" by default */
  theme: "dark" | "light" | "system";
  /** Over the player's own */
  colors: { dark?: Colors; light?: Colors };
  /** "metric" by default: meters and m/s; "kmh": meters and km/h; "imperial": feet, mph, °F */
  units: "metric" | "kmh" | "imperial";
  /** Where the map's tiles come from. One set to null makes no request, one left out is ours. The
   * elevation is given to createPlayer only. */
  tiles: { imagery?: TileServer | null; elevation?: TileServer | null; vector?: TileServer | null };
  /** Serial numbers shown only by their ends. False by default. */
  hideSerials: boolean;
  /** Space and the arrows, while a view has the focus. False by default. */
  shortcuts: boolean;
}

export interface Player {
  // The flight
  /** Replaces the flight */
  open(refly: Uint8Array | ArrayBuffer, options?: OpenOptions): Promise<Flight>;
  close(): void;
  readonly flight: Flight | null;

  // The clock, shared by every view
  play(): void;
  pause(): void;
  /** Kept within the flight */
  seek(t: number): void;
  /** To the next or previous event, or change of flight mode */
  step(direction: "next" | "previous", to?: "event" | "flightMode"): void;
  readonly time: number;
  readonly playing: boolean;
  /** 1 by default, from 0.1 to 10 */
  speed: number;
  /** Between two times */
  selection: TimeRange | null;

  // The views
  /** Draws a view in a canvas, which keeps the size the page gives it. With or without a flight. */
  mount<K extends ViewKind>(canvas: HTMLCanvasElement, kind: K, options?: ViewOptions[K]): Views[K];
  readonly views: readonly AnyView[];

  /** Changes those given, for every view */
  set(settings: Partial<Settings>): void;
  readonly settings: Readonly<Settings>;

  /** Gives the function that stops it */
  on<E extends keyof PlayerEvents>(event: E, listener: (value: PlayerEvents[E]) => void): () => void;

  /** Leaves every canvas, and frees the flight */
  destroy(): void;
}

export interface OpenOptions {
  /** Seconds the local time is ahead of UTC, for a file that doesn't tell */
  utcOffset?: number;
}

export type TimeRange = readonly [from: number, to: number];

export interface PlayerEvents {
  opened: Flight;
  closed: null;
  /** Once per frame drawn at most */
  time: number;
  playing: boolean;
  speed: number;
  selection: TimeRange | null;
  /** The ground under the flight came: its channels are there from now on */
  channels: readonly Channel[];
  /** What fails with no call to answer: the tiles, the GPU lost */
  error: PlayerError;
}

export interface PlayerError extends Error {
  code: "no_gpu" | "gpu_lost" | "not_refly" | "unsupported_version" | "damaged" | "options" | "command" | "closed" | "destroyed";
}

// ───────────────────────────── Views ─────────────────────────────

export interface View<K extends ViewKind> {
  readonly kind: K;
  readonly canvas: HTMLCanvasElement;
  /** Every option, with its default if not given: plain JSON, to mount the view again as it is */
  readonly options: Resolved<ViewOptions[K]>;
  /** Merged over the current ones */
  set(options: ViewOptions[K]): void;
  /** The user changed an option with the view's own controls */
  on(event: "change", listener: (options: Resolved<ViewOptions[K]>) => void): () => void;
  /** Leaves the canvas to the page */
  unmount(): void;
}

/** Options with every value: an object that could be given as true or false is written in full */
export type Resolved<T> = {
  readonly [K in keyof T]-?: Exclude<T[K], undefined> extends boolean | infer O
    ? [O] extends [Flags] ? Readonly<Required<O>> : Exclude<T[K], undefined>
    : Exclude<T[K], undefined>;
};
type Flags = { [name: string]: boolean | undefined };

export interface MapView extends View<"map"> {
  /** Goes to the whole flight */
  fit(): void;
  /** 2 for twice as near */
  zoomBy(factor: number): void;
}

export interface Views {
  map: MapView;
  chart: View<"chart">;
  states: View<"states">;
  attitude: View<"attitude">;
  sticks: View<"sticks">;
  proximity: View<"proximity">;
}
export type ViewKind = keyof Views;
export type AnyView = Views[ViewKind];

export interface ViewOptions {
  map: MapOptions;
  chart: ChartOptions;
  states: {};
  attitude: {};
  sticks: {};
  proximity: {};
}

export interface MapOptions {
  /** False by default */
  threeD?: boolean;
  /** "free" by default. "follow" stays on the aircraft, "fpv" sees from it, "pilot" from the takeoff. */
  camera?: "free" | "follow" | "fpv" | "pilot";
  /** "satellite" by default */
  style?: "satellite" | "map";
  /** "globe" by default */
  projection?: "globe" | "flat";
  /** What colors the track. One the flight lacks falls back, and the option stays. */
  colors?: "speed" | "height" | "agl" | "distance" | "battery" | "signal" | "satellites" | "time";
  /** What stands on the map: all by default. True or false for all at once. */
  scene?: boolean | MapScene;
  /** What is written over the map: all by default */
  hud?: boolean | MapHud;
  /** The values of the telemetry, in their order */
  telemetry?: readonly TelemetryValue[];
}

export type MapScene = {
  buildings?: boolean;
  /** The camera at the playhead, and whether it records */
  camera?: boolean;
  photos?: boolean;
  obstacles?: boolean;
  traffic?: boolean;
};

export type MapHud = {
  status?: boolean;
  battery?: boolean;
  telemetry?: boolean;
  attitude?: boolean;
  gimbal?: boolean;
  sticks?: boolean;
  /** Of the track's colors */
  legend?: boolean;
};

export type TelemetryValue =
  | "height" | "distance" | "verticalSpeed" | "horizontalSpeed" | "vps" | "agl"
  | "altitude" | "flown" | "speed" | "heading" | "wind" | "voltage";

/** A chart of the player. The lines of the host's own, their scale and zones come later. */
export interface ChartOptions {
  /** "height" by default */
  preset?: ChartPreset;
  /** The lines the user hid, by channel */
  hidden?: readonly ChannelId[];
}

export type ChartPreset =
  | "height" | "speed" | "distance" | "battery" | "flightTime" | "voltage" | "current" | "temperature"
  | "cells" | "cellImbalance" | "attitude" | "gimbal" | "sticks" | "yawResponse" | "signal" | "gps" | "rtk"
  | "obstacles";


// ───────────────────────────── The flight, for a host that shows it itself ─────────────────────────────
// The text of a flight (its details, its events, its frames) and its timeline are the host's to lay out:
// no view draws them. A timeline is `time`, `duration`, `seek`, `play`, `speed` and the event "time".

export interface Flight {
  readonly meta: FlightMeta;
  readonly summary: FlightSummary;
  readonly events: readonly FlightEvent[];
  /** Those of the ground are added once known: see the event "channels" */
  readonly channels: readonly Channel[];
  /** What each channel reads at a time: a number, or the name of a state */
  at(t: number): Record<ChannelId, number | string | null>;
  /** A channel of numbers over time; with `points`, thinned to that many, its peaks kept: to 20,000
   * without, more than half an hour of a log of ten values a second */
  series(channel: ChannelId, options?: { from?: number; to?: number; points?: number }): Series;
  /** Whether a view would have something to show, to gray it or leave it out */
  has<K extends ViewKind>(kind: K, options?: ViewOptions[K]): boolean;
}

/** As in the flight file: "height_above_takeoff", "battery_charge_level" */
export type ChannelId = string;

export interface Channel {
  readonly id: ChannelId;
  readonly label: string;
  readonly description: string;
  readonly kind: "number" | "state" | "records";
  /** "m", "m/s", "°"…, null for a state */
  readonly unit: string | null;
  readonly precision: number;
  /** Worked out from others, as the log doesn't have it */
  readonly computed: boolean;
}

export interface Series {
  readonly t: Float64Array;
  readonly values: Float64Array;
}

export interface FlightEvent {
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
  readonly format: string | null;
  /** What read the log: "dji", "litchi"… */
  readonly importer: string | null;
  readonly aircraft: Device & { readonly name: string | null; readonly manufacturer: string | null };
  readonly remote: Device | null;
  readonly cameras: readonly Device[];
  readonly gimbals: readonly Device[];
  readonly batteries: readonly {
    readonly pack: number | null;
    readonly serial: string | null;
    readonly cellCount: number | null;
    readonly cycleCount: number | null;
    readonly fullCapacity: number | null;
    readonly health: number | null;
    readonly firmware: string | null;
  }[];
  readonly app: { readonly name: string | null; readonly platform: string | null; readonly version: string | null } | null;
  readonly address: string | null;
  readonly utcOffset: number | null;
}

type Position = readonly [latitude: number, longitude: number];

/** The flight's totals, as its file keeps them, then what its channels come to */
export interface FlightSummary {
  readonly start: Date | null;
  readonly end: Date | null;
  /** From the first to the last frame */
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
  readonly area: { readonly south: number; readonly west: number; readonly north: number; readonly east: number } | null;
  readonly distanceTraveled: number | null;
  readonly maxDistanceToHome: number | null;
  /** In the logs that don't tell the distance to home */
  readonly maxDistanceToTakeoff: number | null;
  readonly maxDistanceToPilot: number | null;
  /** Above the takeoff */
  readonly maxHeight: number | null;
  /** Above the sea */
  readonly maxAltitude: number | null;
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
  /** The time in each, the longest first */
  readonly flightModes: readonly { readonly mode: string; readonly time: number }[];
  /** The mean delay of the heading after the yaw stick, in seconds */
  readonly yawResponse: { readonly left: number | null; readonly right: number | null } | null;
  /** How long and how far a full charge would carry the aircraft at the flight's pace */
  readonly fullCharge: { readonly time: number; readonly distance: number | null } | null;
  /** What the aircraft does when the link is lost, as set at the end */
  readonly signalLostAction: string | null;
  /** One per battery of `meta.batteries`, in their order, or one for the whole battery */
  readonly batteries: readonly BatterySummary[];
}

/** A battery over the flight */
export interface BatterySummary {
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

/** The lowest and the highest */
type Range = readonly [low: number, high: number];

// ───────────────────────────── Tiles and colors ─────────────────────────────

export interface TileServer {
  /** With {z}, {x} and {y} */
  url: string;
  credit: string;
  creditUrl?: string;
  /** 256 by default */
  tileSize?: number;
  /** 19 by default */
  maxZoom?: number;
  /** For vector tiles: "openmaptiles" by default */
  schema?: "openmaptiles" | "mapboxStreets";
}

/** "#rrggbb" or "#rrggbbaa" */
export interface Colors {
  accent?: string;
  background?: string;
  /** Under what floats over a view */
  panel?: string;
  controls?: string;
  sunken?: string;
  /** Of the text, the strongest first */
  ink?: readonly [string, string, string, string];
  line?: string;
  wash?: string;
  warning?: string;
  error?: string;
  success?: string;
}
