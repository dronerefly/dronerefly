# dronerefly.com

The site of DroneRefly, in Astro: one page, a tour of the app with live views of
`@dronerefly/viewer` (crate `dronerefly-viewer-js`) placed between the explanations, all on one clock.

```sh
npm install
npm run dev      # copies the fonts and the viewer into public/, then serves the site
npm run build    # the same, then the static site in dist/
```

- **The viewer** comes from `crates/dronerefly-viewer-js/pkg`, built with `node build.mjs` in that crate;
  `scripts/prepare.mjs` copies it into `public/viewer` at each `dev` and `build`. Without it, the page
  shows its drawings in place of the views.
- **The fonts** are the app's (`crates/dronerefly-viewer/assets/fonts`), copied the same way.
- **The demo flight** is a log of VTO Inc.'s Drone Forensics Program (MIT, via NIST CFReDS):
  `public/flights/df082.refly`, and the drawings of `src/data/flights.json` shown until the views draw.
  Made again with `LOGS=<folder of the VTO logs> npm run flights`.
- **The visualization suite** was drawn once, in SVG, from real flights: the charts of DF082 and the tuning analyses
  of a Betaflight log in `src/data/suite.json`; the attitude and sticks of DF082 in `src/drawings`, painted by the
  app's own panels and written as SVG by the viewer's `drawings` test.
- **The tour** is `src/scripts/tour.ts`: each `.live[data-view]` element becomes a view of its flight,
  made when it comes near the screen; the sticky timeline drives the flight.
- **The tokens** of `src/styles/global.css` are those of the app (`crates/dronerefly-viewer/src/theme.rs`).
