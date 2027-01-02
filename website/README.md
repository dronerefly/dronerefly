# dronerefly.com

The site of DroneRefly, in Astro: one page, a tour of the app with live views of
`@dronerefly/flight-views` (crate `dronerefly-flight-views-js`) placed between the explanations, all on one clock.

```sh
npm install
npm run dev      # copies the fonts and the viewer into public/, then serves the site
npm run build    # the same, then the static site in dist/
```

- **The viewer** comes from `crates/dronerefly-flight-views-js/pkg`, built with `node build.mjs` in that crate;
  `scripts/prepare.mjs` copies it into `public/flight-views` at each `dev` and `build`. Without it, the views
  stay empty.
- **The fonts** are the app's (`assets/fonts`), copied the same way.
- **The demo flights** are the app's examples (`apps/app/assets/examples`), logs of VTO Inc.'s Drone Forensics
  Program (MIT, via NIST CFReDS), copied into `public/flights` the same way. The home draws one at each load, and
  all of the page shows it: `/?flight=rockies` asks for one. Its place and events are in `src/data/tour.ts`; the
  figures, and what the docs draw, in `src/data/flights.json`, made again with `npm run flights`. The docs'
  examples keep to the first, `foothills` (DF082).
- **The visualization suite** is the app's panels, still, of Betaflight quads. `npm run suite -- <log> 55` draws its
  charts with the app's own code (`src/suite/draw.rs`), of a Blackbox log around one time, to
  `src/data/suite/drawings.json`: run it again when they change. The log isn't in the repository. The spectrum and the
  step response, in `src/data/suite/tuning.json`, were worked out once from such a log.
- **The tour** is `src/scripts/tour.ts`: each `.live[data-view]` element becomes a view of its flight,
  made when it comes near the screen; the sticky timeline drives the flight.
- **What goes by itself** (the pictures of the app, the libraries, the cameras, the metrics) is `src/scripts/auto.ts`, on
  each `[data-auto]`: a mouse in there, or in its `[data-auto-zone]`, holds it and chooses, a press ends it but for
  the pictures.
- **The libraries** of the home (`src/components/Libraries.astro`) are the app's menu and list, redrawn: made up,
  in `src/data/libraries.ts`. Follow the app when its own change.
- **The tokens** of `src/styles/global.css` are those of the app (`apps/app/src/look.rs`).
- **The page of the server** (`/server`) is for who shares flights: a club, a school, a team. Its installation is told
  step by step in the guide `your-own-server`.
- **The community page** (`/community`) and the links to Discord and GitHub: their addresses are in
  `src/data/links.ts`.
- **The guides** (`/guides`) are for pilots, step by step, in `src/content/guides`; their order is `GUIDES` in
  `src/docs/nav.ts`. Their pictures, in `public/guides`, are taken from the web app of `apps/app/dist` by
  `npm run guides`, with Chrome or another browser made on Chromium: take them again when the app changes.

  1. Build the app: `cargo xtask app`.
  2. `npm run guides` takes them all, `npm run guides -- lost-end tip-found` those named.
  3. Look at each one. When the app's look moved things, correct the points clicked, in `SHOTS` of
     `scripts/guides.mjs`, and the frames, in `src/components/guides/marks.json`: both in points of a window of
     1280 × 720. Those of "Tune your quad" need a Blackbox log, which isn't in the repository: give it as
     `TUNING_LOG`. The page draws the same frames over the picture, to make them glow.
  4. Read the guides again: they name the app's tabs, panels and buttons, and the values the pictures show.
- **The pictures of the whole app** (`public/app`, in the dark and in the light) are taken by `npm run app`, from the
  same web app served with a library made up for them: `src/demo/library.rs` has its flights, names, tags and dates,
  to bring forward as they age. Those named `club-…`, of the page of the server, are of the same library shared
  by the members of a club, and of the pages of the server. `npm run app -- flight` takes one.
- **The picture of the links** (`public/og.jpg`), shown by social networks and chats, is made from
  `public/app/flight-dark.webp` by `npm run og`: make it again after that one.

## Deploy on Cloudflare

`wrangler.jsonc` puts the files of `dist/` on dronerefly.com, and `public/_headers` tells browsers which to keep.
Build the two packages first, or the live views stay empty:

```sh
(cd ../crates/dronerefly-flight-views-js && node build.mjs)
(cd ../crates/dronerefly-flight-log-js && node build.mjs)
npm run deploy    # builds the site, then needs a Cloudflare account with the domain
```

For another domain, change `routes` in `wrangler.jsonc` and `site` in `astro.config.mjs`.
