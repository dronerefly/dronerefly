// The tour: each `.live[data-view]` of the page becomes a view of @dronerefly/flight-views, one viewer per
// flight, all of a flight's views on its clock. Where the viewer can't draw (no WebGPU nor WebGL 2, or
// the package not built), the views stay empty.

type Lib = {
  createViewer(options?: Record<string, unknown>): Promise<Viewer>;
};
type Viewer = {
  open(bytes: ArrayBuffer): Promise<Flight>;
  createView(kind: string, canvas: HTMLCanvasElement, options?: unknown): View;
  play(): void;
  pause(): void;
  seek(t: number): void;
  range: [number, number] | null;
  set(settings: Record<string, unknown>): void;
  readonly time: number;
  readonly playing: boolean;
  on(event: string, listener: (value: any) => void): () => void;
};
type View = { set(options: Record<string, unknown>): void };
type Flight = { at(t: number): Record<string, number | string | null> };
type Loaded = { viewer: Viewer; flight: Flight };

/** The page's flight, drawn before its first paint: all the views show it, on one clock */
const FLIGHT = document.documentElement.dataset.flight ?? "foothills";

/** Seconds the charts show */
const CHARTS = 60;

const VIEWER = "/flight-views/index.js";
const theme = () => (document.documentElement.dataset.theme === "light" ? "light" : "dark");
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)").matches;

const loaded = new Map<string, Promise<Loaded>>();
const durations: Record<string, number> = {};
let lib: Promise<Lib> | null = null;

function library(): Promise<Lib> {
  // A whole URL: Vite's dev server leaves it alone, where it would refuse a file of public/ imported by path
  lib ??= import(/* @vite-ignore */ new URL(VIEWER, location.origin).href) as Promise<Lib>;
  return lib;
}

/** The page's surface under the views, in each theme: the views fill their canvas with it */
function colors() {
  const of = (theme: string) => {
    const probe = document.createElement("div");
    probe.dataset.theme = theme;
    probe.hidden = true;
    document.body.append(probe);
    let panel = getComputedStyle(probe).getPropertyValue("--color-panel").trim();
    probe.remove();
    // The viewer takes #rrggbb: #fff is #ffffff
    if (/^#[0-9a-f]{3}$/i.test(panel)) panel = "#" + [...panel.slice(1)].map((c) => c + c).join("");
    return /^#[0-9a-f]{6}$/i.test(panel) ? { background: panel } : undefined;
  };
  return { dark: of("dark"), light: of("light") };
}

function load(id: string): Promise<Loaded> {
  let flight = loaded.get(id);
  if (!flight) {
    flight = (async () => {
      const { createViewer } = await library();
      const viewer = await createViewer({ theme: theme(), colors: colors() });
      const bytes = await (await fetch(`/flights/${id}.refly`)).arrayBuffer();
      const flight = await viewer.open(bytes);
      // A minute around the playhead rather than the whole flight
      viewer.range = [0, CHARTS];
      return { viewer, flight };
    })();
    loaded.set(id, flight);
  }
  return flight;
}

const views = new Map<HTMLElement, View>();

async function mount(live: HTMLElement) {
  const id = live.dataset.flight ?? FLIGHT;
  const canvas = live.querySelector("canvas")!;
  const options = JSON.parse(live.dataset.options ?? "{}");
  const hero = live.hasAttribute("data-hero");
  if (hero) Object.assign(options, heroOptions(live));
  const { viewer } = await load(id);
  // A flight of its own shows the moment it is there for
  if (live.dataset.at) viewer.seek(Number(live.dataset.at));
  const view = viewer.createView(live.dataset.view!, canvas, options);
  views.set(live, view);
  // The hero's aircraft beside its copy, as the copy moves with the width of the page
  if (hero) new ResizeObserver(() => view.set(heroOptions(live))).observe(live);
  // Shown once it has drawn: its first frames come with the next ones of the page
  requestAnimationFrame(() => requestAnimationFrame(() => live.classList.add("ready")));
}

/** The hero's map as its copy leaves room for it: beside its title on a wide page, above it on a narrow one.
 * Every option each time, as those left out stay as they were. */
function heroOptions(live: HTMLElement) {
  const copy = live.closest("section")?.querySelector("[data-hero-copy]");
  if (!copy) return {};
  const map = live.getBoundingClientRect();
  // The title's own width: the copy's is what the values beside it leave, and those change as it flies
  const title = (copy.querySelector("h1") ?? copy).getBoundingClientRect();
  if (title.width < map.width * 0.6) {
    // In the middle of what the title leaves of the page's column, not of the map, wider than it
    const column = copy.parentElement!;
    const end = column.getBoundingClientRect().right - parseFloat(getComputedStyle(column).paddingRight);
    const left = Math.max(0, title.right + end - map.left - map.right);
    return { padding: { top: 0, right: 0, bottom: 0, left }, tilt: 8, distance: 45, scene: { traffic: true } };
  }
  // The aircraft low in what is above the title, for the sky; the other aircraft, mostly out of
  // so narrow a view, would only pile up their arrows on its edges
  const above = Math.max(0, title.top - map.top);
  return { padding: { top: above * 0.3, right: 0, bottom: map.height - above, left: 0 }, tilt: 5, distance: 45, scene: { traffic: false } };
}

function warn(error: unknown) {
  console.warn("The tour can't draw its views:", error);
}

function fail(live: HTMLElement, error: unknown) {
  warn(error);
  live.classList.add("failed");
}

/** Its loader, shown only with the script that takes it away: its own, or one in its middle */
function showLoader(live: HTMLElement) {
  let loader = live.querySelector<HTMLElement>("[data-loading]");
  if (!loader) {
    loader = document.createElement("div");
    loader.dataset.loading = "";
    loader.className = "absolute inset-0 flex items-center justify-center";
    const text = document.createElement("p");
    text.className = "caps text-[10px] text-ink-3";
    text.textContent = "Loading…";
    loader.append(text);
    live.append(loader);
  }
  loader.hidden = false;
}

// Views are made when they come near the screen
const near = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      near.unobserve(entry.target);
      const live = entry.target as HTMLElement;
      mount(live).catch((error) => fail(live, error));
    }
  },
  { rootMargin: "600px 0px" },
);
document.querySelectorAll<HTMLElement>(".live[data-view]").forEach((live) => {
  showLoader(live);
  near.observe(live);
});

// The hero: plays at once, in a loop, and writes its own values
const hero = document.querySelector<HTMLElement>("[data-hero]");
if (hero) {
  const start: number = JSON.parse(document.getElementById("page")?.dataset.starts ?? "{}")[hero.dataset.flight ?? FLIGHT] ?? 0;
  load(hero.dataset.flight ?? FLIGHT)
    .then(({ viewer, flight }) => {
      const hud = {
        height: document.querySelector('[data-hud="height"]'),
        speed: document.querySelector('[data-hud="speed"]'),
        mode: document.querySelector('[data-hud="mode"]'),
      };
      const write = (el: Element | null, text: string) => {
        if (el && el.textContent !== text) el.textContent = text;
      };
      viewer.on("time", (t: number) => {
        const v = flight.at(t);
        const height = v.height_above_takeoff;
        const speed = v.horizontal_speed;
        write(hud.height, typeof height === "number" ? `${height.toFixed(1)} m` : "— m");
        write(hud.speed, typeof speed === "number" ? `${speed.toFixed(1)} m/s` : "— m/s");
        write(hud.mode, String(v.flight_mode ?? "—"));
      });
      viewer.on("playing", (playing: boolean) => {
        const end = durations[hero.dataset.flight ?? FLIGHT] ?? Infinity;
        if (!playing && viewer.time >= end - 0.5 && !reduceMotion) {
          viewer.seek(start);
          viewer.play();
        }
      });
      if (start) viewer.seek(start);
      if (!reduceMotion) viewer.play();
    })
    .catch((error) => fail(hero, error));
}

// The camera buttons drive the map of their section
document.querySelectorAll<HTMLButtonElement>("[data-camera]").forEach((button) => {
  button.addEventListener("click", () => {
    const section = button.closest("section")!;
    const live = section.querySelector<HTMLElement>('.live[data-view="map"]');
    const view = live && views.get(live);
    view?.set({ camera: button.dataset.camera });
    section.querySelectorAll("[data-camera]").forEach((other) => other.setAttribute("aria-pressed", String(other === button)));
  });
});

// Tabs: each shows its panel, whose views are made as it first shows
document.querySelectorAll<HTMLElement>('[role="tablist"]').forEach((list) => {
  const tabs = [...list.querySelectorAll<HTMLButtonElement>("[data-tab]")];
  const select = (tab: HTMLButtonElement) => {
    for (const other of tabs) {
      const on = other === tab;
      other.setAttribute("aria-selected", String(on));
      other.tabIndex = on ? 0 : -1;
      const panel = document.getElementById(other.getAttribute("aria-controls")!);
      if (panel) panel.hidden = !on;
    }
  };
  tabs.forEach((tab, i) => {
    tab.tabIndex = i === 0 ? 0 : -1;
    tab.addEventListener("click", () => select(tab));
    // Left and right arrows go from tab to tab
    tab.addEventListener("keydown", (event) => {
      const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
      if (!step) return;
      const next = tabs[(i + step + tabs.length) % tabs.length];
      select(next);
      next.focus();
    });
  });
});

// Jumps to a moment of a flight
document.querySelectorAll<HTMLButtonElement>("[data-seek]").forEach((button) => {
  button.addEventListener("click", () => {
    const id = button.dataset.flight ?? FLIGHT;
    load(id)
      .then(({ viewer }) => {
        viewer.pause();
        viewer.seek(Number(button.dataset.seek));
        follow(id);
      })
      .catch(warn);
  });
});

// The timelines drive the flight, all on its clock: one in each section that shows it
const timelines = [...document.querySelectorAll<HTMLElement>("[data-timeline]")].map((bar) => ({
  bar,
  clock: bar.querySelector("[data-clock]")!,
  total: bar.querySelector("[data-total]")!,
  track: bar.querySelector<HTMLElement>("[data-track]")!,
  scrub: bar.querySelector<HTMLInputElement>("[data-scrub]")!,
  play: bar.querySelector<HTMLButtonElement>("[data-play]")!,
  icon: bar.querySelector("[data-play-icon]")!,
}));
let active = "";
let unbind: (() => void)[] = [];

// A finger drives a bar from anywhere on it: by itself, a phone's moves only when its knob is taken. It does
// once it slides along it or is lifted, as one that goes up or down scrolls the page.
for (const { track, scrub } of timelines) {
  const KNOB = 16;
  let from: number | null = null;
  const to = (event: PointerEvent) => {
    const box = scrub.getBoundingClientRect();
    const share = (event.clientX - box.left - KNOB / 2) / (box.width - KNOB);
    scrub.value = String(Math.min(Math.max(share, 0), 1) * Number(scrub.max));
    scrub.dispatchEvent(new Event("input"));
  };
  track.addEventListener("pointerdown", (event) => {
    if (event.pointerType !== "touch" || !event.isPrimary) return;
    from = event.clientX;
    track.setPointerCapture(event.pointerId);
  });
  track.addEventListener("pointermove", (event) => {
    if (from === null || !event.isPrimary) return;
    if (Math.abs(event.clientX - from) > 4) from = Infinity;
    if (from === Infinity) to(event);
  });
  track.addEventListener("pointerup", (event) => {
    if (from !== null && event.isPrimary) to(event);
    from = null;
  });
  track.addEventListener("pointercancel", () => (from = null));
}

function follow(id: string) {
  if (!timelines.length || id === active) return;
  active = id;
  load(id)
    .then(({ viewer }) => {
      if (active !== id) return;
      unbind.forEach((stop) => stop());
      const duration = durations[id] ?? 0;
      for (const { bar, total, scrub, play } of timelines) {
        bar.classList.remove("invisible");
        scrub.max = String(duration);
        total.textContent = `/ ${format(duration)}`;
        play.onclick = () => (viewer.playing ? viewer.pause() : viewer.play());
        scrub.oninput = () => viewer.seek(scrub.valueAsNumber);
      }
      const show = (playing: boolean) => {
        for (const { icon, play } of timelines) {
          icon.setAttribute("d", playing ? "M3 2h3v10H3zM8 2h3v10H8z" : "M3 1l9 6-9 6z");
          play.setAttribute("aria-label", playing ? "Pause" : "Play");
        }
      };
      show(viewer.playing);
      unbind = [
        viewer.on("time", (t: number) => {
          const text = format(t);
          for (const { clock, scrub } of timelines) {
            scrub.value = String(t);
            if (clock.textContent !== text) clock.textContent = text;
          }
        }),
        viewer.on("playing", show),
      ];
    })
    .catch(warn);
}

function format(t: number) {
  const total = Math.round(t);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

for (const [id, d] of Object.entries(JSON.parse(document.getElementById("page")?.dataset.durations ?? "{}"))) durations[id] = Number(d);

follow(FLIGHT);

// The theme: the toggle sets it for the site, the viewers follow
addEventListener("themechange", () => {
  for (const flight of loaded.values()) flight.then(({ viewer }) => viewer.set({ theme: theme() })).catch(() => {});
});
