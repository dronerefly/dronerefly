# dronerefly.com

The site of DroneRefly, in Astro: one page, a tour of the app with live views of
`@dronerefly/viewer` (crate `dronerefly-viewer-js`) placed between the explanations, all on one clock.

```sh
npm install
npm run dev      # copies the fonts and the viewer into public/, then serves the site
npm run build    # the same, then the static site in dist/
```

- **The viewer** comes from `crates/dronerefly-viewer-js/pkg`, built with `node build.mjs` in that crate;
  `scripts/prepare.mjs` copies it into `public/viewer` at each `dev` and `build`. Without it, the views
  stay empty.
- **The fonts** are the app's (`crates/dronerefly-viewer/assets/fonts`), copied the same way.
- **The demo flights** are the app's examples (`apps/app/assets/examples`), logs of VTO Inc.'s Drone Forensics
  Program (MIT, via NIST CFReDS), copied into `public/flights` the same way. The home draws one at each load, and
  all of the page shows it: `/?flight=rockies` asks for one. Its place and events are in `src/data/tour.ts`; the
  figures, and what the docs draw, in `src/data/flights.json`, made again with `npm run flights`. The docs'
  examples keep to the first, `foothills` (DF082).
- **The visualization suite** was drawn once, in SVG, from real flights: the charts of DF082 in
  `src/data/flights.json`, the tuning analyses of a Betaflight log in `src/data/suite.json`; the attitude and sticks of DF082 in `src/drawings`, painted by the
  app's own panels and written as SVG by the viewer's `drawings` test.
- **The tour** is `src/scripts/tour.ts`: each `.live[data-view]` element becomes a view of its flight,
  made when it comes near the screen; the sticky timeline drives the flight.
- **The tokens** of `src/styles/global.css` are those of the app (`crates/dronerefly-viewer/src/theme.rs`).
- **The guides** (`/guides`) are for pilots, step by step, in `src/content/guides`; their order is `GUIDES` in
  `src/docs/nav.ts`. Their pictures, in `public/guides`, are taken from the web app of `apps/app/dist` by
  `npm run guides`, with Chrome or another browser made on Chromium: take them again when the app changes.
