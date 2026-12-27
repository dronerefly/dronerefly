/**
 * @dronerefly/flight-views: each view of a flight in a canvas of the page, on WebGPU or WebGL 2.
 *
 * Rules:
 * - keys and the values of options are in camelCase
 * - ids that come from the flight file (channels, kinds of events, states) are as in the file
 * - times are seconds since the flight's first frame; measures are in SI units, angles in degrees
 * - what is missing is null, never NaN nor undefined, but in the typed arrays, where it is NaN
 * - options are merged: over the defaults at `createView`, over the current ones at `set`. So are the objects
 *   within them, `hud: { legend: false }` leaving the rest; a list is replaced whole. One that is wrong
 *   throws with the code "options", and nothing changes
 * - setting an option never raises "change": only the user does
 */
/** Loads the wasm the first time, then starts a viewer. Rejects with "no_gpu" where it can't draw. */
export function createViewer(options?: ViewerOptions): Promise<Viewer>;

// ───────────────────────────── Viewer ─────────────────────────────

export interface ViewerOptions extends Partial<Settings> {
  /** The folder the wasm is served from: the script's by default */
  assets?: string;
  /** Where the relief comes from, for every flight this viewer opens: ours when left out, none for null */
  elevation?: TileServer | null;
  /** What the page's views are drawn with: WebGPU, else WebGL 2, by default. One asked that the
   * browser hasn't falls back to the other, with a warning in the console. The page's first viewer
   * chooses: one engine draws every view. */
  backend?: Backend;
}

export type Backend = "webgpu" | "webgl";

/** What every view follows. Changed at any time with `viewer.set`. */
export interface Settings {
  /** "system" by default */
  theme: "dark" | "light" | "system";
  /** Over the viewer's own */
  colors: { dark?: Colors; light?: Colors };
  /** "metric" by default: meters and m/s; "kmh": meters and km/h; "imperial": feet, mph, °F */
  units: "metric" | "kmh" | "imperial";
  /** Where the map's tiles come from. One set to null makes no request, one left out is
   * Esri's for the photo, OpenFreeMap's for the map.
   * `imagery` is the photo of the style "satellite"; `vector` the style "map" and the buildings.
   * `trees` adds trees in 3D, none by default: vector tiles with a layer `tree`, a point for each
   * tree, as Mapbox's tileset `mapbox.mapbox-models-v1`. The woods of `vector` are then filled too.
   * Conifers are those whose `leaf_type` is "needleleaved".
   * Set its `minZoom` and `maxZoom` to the zooms it has: 15 and 16 for that one. */
  tiles: { imagery?: TileServer | null; vector?: TileServer | null; trees?: TileServer | null };
  /** Serial numbers shown only by their ends. False by default. */
  hideSerials: boolean;
  /** Which axes each stick of the remote moves, in the sticks shown. "mode2" by default: yaw and
   * throttle on the left, roll and pitch on the right; "mode1": yaw and pitch on the left, roll
   * and throttle on the right; "mode3": mode 2 with the sticks swapped; "mode4": mode 1 swapped. */
  stickMode: "mode1" | "mode2" | "mode3" | "mode4";
  /** Space and the arrows, while a view has the focus. False by default. */
  shortcuts: boolean;
}

export interface Viewer {
  // The flight
  /** Replaces the flight: one `@dronerefly/flight-log` read from a log, or the bytes of a `.refly` */
  open(flight: ReflySource | Uint8Array | ArrayBuffer, options?: OpenOptions): Promise<Flight>;
  close(): void;
  readonly flight: Flight | null;
  /** What the page's views are drawn with */
  readonly backend: Backend;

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
  createView<K extends ViewKind>(kind: K, canvas: HTMLCanvasElement, options?: ViewOptions[K]): Views[K];
  readonly views: readonly AnyView[];

  /** Changes those given, for every view */
  set(settings: Partial<Settings>): void;
  readonly settings: Readonly<Settings>;

  /** Gives the function that stops it */
  on<E extends keyof ViewerEvents>(event: E, listener: (value: ViewerEvents[E]) => void): () => void;

  /** Leaves every canvas, and frees the flight */
  destroy(): void;
}

/** What gives the bytes of a `.refly`, as a `Flight` of `@dronerefly/flight-log` does */
export interface ReflySource {
  export(format: "refly"): Uint8Array;
}

export interface OpenOptions {
  /** Seconds the local time is ahead of UTC, for a file that doesn't tell */
  utcOffset?: number;
}

export type TimeRange = readonly [from: number, to: number];

export interface ViewerEvents {
  opened: Flight;
  /** The same flight, completed: its ground came. Its `analysis`, `channels` and `available` are read
   * again before. */
  updated: Flight;
  closed: null;
  /** Once per frame drawn at most */
  time: number;
  playing: boolean;
  speed: number;
  selection: TimeRange | null;
  /** What fails with no call to answer: the tiles, the GPU lost */
  error: ViewerError;
}

export interface ViewerError extends Error {
  /** "internal" is a fault of ours */
  code: "no_gpu" | "gpu_lost" | "unknown_format" | "unsupported_version" | "damaged" | "options" | "closed" | "destroyed" | "internal";
}

// ───────────────────────────── Views ─────────────────────────────

export interface View<K extends ViewKind> {
  readonly kind: K;
  readonly canvas: HTMLCanvasElement;
  /** Every option, with its default if not given: plain JSON, to create the view again as it is */
  readonly options: K extends "chart" ? ResolvedChart : Resolved<ViewOptions[K]>;
  /** Merged over the current ones */
  set(options: ViewOptions[K]): void;
  /** The user changed an option with the view's own controls */
  on(event: "change", listener: (options: K extends "chart" ? ResolvedChart : Resolved<ViewOptions[K]>) => void): () => void;
  /** Leaves the canvas to the page */
  destroy(): void;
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
  states: { wheel?: Wheel };
  attitude: AttitudeOptions;
  sticks: {};
  proximity: {};
}

export interface AttitudeOptions {
  /**
   * The shape the aircraft is drawn in, rather than the one its log tells: null for the log's. The
   * log's motors go to the frame's places by their numbers, in its flight controller's numbering
   * (Betaflight's for a quad, else ArduPilot's): those beyond the frame's are left out, a place
   * without its motor shows none.
   */
  airframe?: "quad" | "hexa" | "octo" | "octoQuad" | "wing" | null;
}

export interface MapOptions {
  /** False by default */
  threeD?: boolean;
  /** "free" by default. "follow" stays on the aircraft, "fpv" sees from it, "pilot" from the takeoff. Back
   * to "free" from another, the view of the whole track again. */
  camera?: "free" | "follow" | "fpv" | "pilot";
  /** "satellite" by default */
  style?: "satellite" | "map";
  /** "globe" by default */
  projection?: "globe" | "flat";
  /** The scene's light: "auto" by default, as the sun was where and when the flight was at the playhead,
   * from night through dawn to day and dusk; by day for a flight without its date or place. "theme"
   * is the day in a light theme and the night in a dark one. Or an hour. */
  lighting?: "auto" | "theme" | "dawn" | "day" | "dusk" | "night";
  /** The 3D camera's tilt, in degrees down from the horizon: low to see the horizon, 90 straight down.
   * Null by default, as fitted to the flight; the user still tilts it with a drag. */
  tilt?: number | null;
  /** The follow camera's zoom: how far it stays from the aircraft, in meters, 5 at the nearest. Null by
   * default, 200 or nearer; the user still zooms it. */
  distance?: number | null;
  /** What the page covers of the map, in CSS pixels: one number for every edge or each its own, none by
   * default. The camera's target, the aircraft it follows, shows in the middle of the rest. */
  padding?: number | { top?: number; right?: number; bottom?: number; left?: number };
  /** "full" by default. "flown" up to the playhead, "trail" just behind it. */
  track?: "full" | "flown" | "trail" | "none";
  /** What the track's gradient shows: "speed" by default. One the flight lacks falls back, and the option
   * stays: `flight.available.colorBy` has those it can show. */
  colorBy?: ColorBy;
  /** What stands on the map: all by default. True or false for all at once. */
  scene?: boolean | MapScene;
  /** What is written over the map: all by default */
  hud?: boolean | MapHud;
  /** The values of the telemetry, in their order */
  telemetry?: readonly TelemetryValue[];
  /** The buttons down the right side: all by default. One left out is in the layers' panel neither. */
  controls?: boolean | MapControls;
  /** What the wheel does over the view: it zooms "always", by default, or only with Ctrl or Cmd held or a
   * pinch, for a page that scrolls ("modifier"), or "never". Unless "always", a finger scrolls the page too. */
  wheel?: Wheel;
}

export type ColorBy = "speed" | "height" | "agl" | "distance" | "battery" | "signal" | "satellites" | "time";

export type MapScene = {
  buildings?: boolean;
  /** Drawn on the walls of the buildings in 3D, some lit at night. True by default. */
  windows?: boolean;
  /** Cast by the buildings in 3D, by the light of the scene: to turn off on small devices */
  shadows?: boolean;
  /** In 3D, from `tiles.trees`: to turn off on small devices. True by default. */
  trees?: boolean;
  /** The camera at the playhead, and whether it records */
  camera?: boolean;
  photos?: boolean;
  /** The images the log holds, where they were taken */
  snapshots?: boolean;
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

export type MapControls = {
  zoom?: boolean;
  fit?: boolean;
  camera?: boolean;
  /** The layers' panel */
  layers?: boolean;
  /** 2D or 3D */
  dimension?: boolean;
  /** Back to the north */
  compass?: boolean;
};

export type Wheel = "always" | "modifier" | "never";

export type TelemetryValue =
  | "height" | "distance" | "verticalSpeed" | "horizontalSpeed" | "vps" | "agl"
  | "altitude" | "flown" | "speed" | "heading" | "wind" | "voltage";

/** One component for every chart: it draws a preset, retouched or not, or lines of the host's. Giving one
 * drops the other; giving both is refused. */
export type ChartOptions = ChartLook & (
  | {
      /** "height" by default */
      preset?: ChartPreset;
      lines?: undefined;
    }
  | {
      /** A channel, or a channel and how it is drawn. The lines share a scale by unit, the first on the
       * left, the second on the right: a third unit is only named above the chart. */
      lines: readonly (ChannelId | ChartLine)[];
      preset?: undefined;
    }
);

/** A chart's options as read: its preset or its lines, and the rest in full */
export type ResolvedChart = Resolved<ChartLook> & (
  | { readonly preset: ChartPreset; readonly lines?: undefined }
  | { readonly lines: readonly (ChannelId | ChartLine)[]; readonly preset?: undefined }
);

/** What a chart of a preset or of lines has alike */
export interface ChartLook {
  /** The bounds of the left scale, in SI units whatever the units shown: a missing one follows the values */
  range?: { readonly min?: number | null; readonly max?: number | null } | null;
  /** Bands behind the lines, on the left scale, in place of the preset's. In SI units, as `range`. */
  zones?: readonly ChartZone[] | null;
  /** The lines the user hid, by channel */
  hidden?: readonly ChannelId[];
  /** The names and values above the lines, where a click hides one. True by default. */
  legend?: boolean;
  /** The flight modes behind the lines, when the flight has several: their colors and names. Never in a
   * chart with zones. True by default. */
  modes?: boolean;
  /** What the wheel does over the view: it zooms "always", by default, or only with Ctrl or Cmd held or a
   * pinch, for a page that scrolls ("modifier"), or "never". Unless "always", a finger scrolls the page too. */
  wheel?: Wheel;
}

export interface ChartLine {
  channel: ChannelId;
  /** The channel's by default */
  label?: string;
  /** "#rgb", "#rrggbb" or "#rrggbbaa"; the next of the palette by default, which follows the theme */
  color?: string;
  /** "solid" by default; "area" is filled down to the bottom */
  style?: "solid" | "thin" | "area";
}

export interface ChartZone {
  from: number;
  to: number;
  tone: "caution" | "danger";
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
  /** Its altitude may come with the ground: see the event "updated" */
  readonly analysis: FlightAnalysis;
  readonly events: readonly FlightEvent[];
  /** Those of the ground are added once known: see the event "updated" */
  readonly channels: readonly Channel[];
  /** What it can show, for the host's menus: the others would be empty, or fall back */
  readonly available: {
    readonly views: readonly ViewKind[];
    readonly charts: readonly ChartPreset[];
    readonly colorBy: readonly ColorBy[];
  };
  /** What each channel reads at a time: a number, or the name of a state */
  at(t: number): Record<ChannelId, number | string | null>;
  /** A channel of numbers over time; with `points`, thinned to that many, its peaks kept: to 20,000
   * without, more than half an hour of a log of ten values a second */
  series(channel: ChannelId, options?: { from?: number; to?: number; points?: number }): Series;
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
  /** For `tiles.trees`: the first zoom the server has, 0 by default */
  minZoom?: number;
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
