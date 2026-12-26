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
- **The fonts** are the app's (`crates/dronerefly-flight-views/assets/fonts`), copied the same way.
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
- **The tokens** of `src/styles/global.css` are those of the app (`crates/dronerefly-flight-views/src/theme.rs`).
- **The community page** (`/community`) and the links to Discord and GitHub: their addresses are in
  `src/data/links.ts`.
- **The guides** (`/guides`) are for pilots, step by step, in `src/content/guides`; their order is `GUIDES` in
  `src/docs/nav.ts`. Their pictures, in `public/guides`, are taken from the web app of `apps/app/dist` by
  `npm run guides`, with Chrome or another browser made on Chromium: take them again when the app changes.

  1. Build the app: `trunk build --release --cargo-profile web-release` in `apps/app`.
  2. `npm run guides` takes them all, `npm run guides -- lost-end tip-found` those named.
  3. Look at each one. When the app's look moved things, correct the points clicked, in `SHOTS` of
     `scripts/guides.mjs`, and the frames, in `src/components/guides/marks.json`: both in points of a window of
     1280 × 720. The page draws the same frames over the picture, to make them glow.
  4. Read the guides again: they name the app's tabs, panels and buttons, and the values the pictures show.
- **The picture of the links** (`public/og.jpg`), shown by social networks and chats, is made from the guides'
  picture `flight.webp` by `npm run og`: make it again after the guides'.

## Deploy on Cloudflare

`wrangler.jsonc` puts the files of `dist/` on dronerefly.com, and `public/_headers` tells browsers which to keep.
Build the two packages first, or the live views stay empty:

```sh
(cd ../crates/dronerefly-flight-views-js && node build.mjs)
(cd ../crates/dronerefly-flight-log-js && node build.mjs)
npm run deploy    # builds the site, then needs a Cloudflare account with the domain
```

For another domain, change `routes` in `wrangler.jsonc` and `site` in `astro.config.mjs`.
