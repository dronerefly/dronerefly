# DroneRefly

The app, on [NSH](https://github.com/longbridge/nsh): native views on macOS, Windows and Linux, HTML in the browser.

It keeps the logs opened, by the button, by a drop on the window or from the system, in a library: a folder of its own, `libraries/My flights` in the app's data folder, with a copy of each log. The list shows them by month, or in the order of their length, distance or height. A search narrows it, and filters beside it: the period, the colors, the tags, the aircraft and the batteries, for the totals too. `Add flights`, under the list, takes files or all the logs of a folder. A press picks a flight, two open it, and a right click colors it, renames it or puts it in the trash. The panel at the right (`mod+i`) tells about the flight picked, and keeps its color, its tags and a note in the library; a tag pressed lists the flights that have it. A flight exports from there or from its menu, and all those listed from the menu of their count: the log as it was imported, or a Refly, GPX, KML, GeoJSON or CSV file. The table of the log exports the rows and the columns it shows, and an image enlarged is saved as the log holds it. In the browser the flights stay in memory, until the page closes. This session holds 20 flights or 500 MB at most. There, a log also opens by its address, from `Open from URL` or from that of the page, `?url=https://example.com/flight.txt`, as many times as there are logs: its site must let other sites read it. The address of the page follows what is opened and removed, to share it or load it again. There can be several libraries, each its own folder: the menu under the name makes one, opens the folder of another, on any disk, and goes from one to the other, the flights open staying in their tabs. A library whose disk is away opens by itself when it is back. In the settings, each is taken off the list, which can be undone, or erased; its files are checked, and it is copied or moved whole. One whose database is damaged is made again from its last backup and its logs. An empty library offers example flights to try, which join it.

A library may also be on a DroneRefly server (`apps/server`), read live and shared with others. `Connect to server`, in the same menu, takes its address or an invitation, and the user signs in from the browser: the app never sees the password, and keeps its token as it keeps the DJI key. What others change shows within 30 seconds, or when the window is back in front. What was seen is kept on this computer, 1 GB at most: without a network the library opens as it was, to be looked at and not changed. Each user does what the server lets them, accounts and members are managed on its pages, and two notes written at the same time are both shown, for one to choose. On the web, the server's page opens in another tab, the token is kept by the browser, and what was seen goes with the page.

The page that a server itself gives is already signed in, by its cookie: it opens on the libraries of this server and has these alone, with the account and the way out in the same menu. To try it:

```sh
cargo xtask server --data data
```

Each flight shows in a tab: its views, with the map, the charts, the table of the log, the analyses and the others in panels to pull, fold, move, enlarge, add and remove, and its timeline. The heights over the ground come a moment later, from the elevation tiles under its track. The user's own views go beside those ready for the kind of flight, until the app quits.

The settings, in the menu of the library or by `mod+,`, act at once and are kept: the theme, the units, the stick mode, the serial numbers, the look of the map, the name of the library. An encrypted DJI log waits in the library until the user's App Key is set there, or given in `DJI_API_KEY`. The key is kept in the keychain of the system, by a debug build in a file of the app's data folder.

## On the desktop

```sh
cargo run -p dronerefly-app --release
cargo test -p dronerefly-app
```

On Linux, install `libgtk-4-dev` and `clang` first.

As an app to install, with NSH's command line of the same version as in `Cargo.toml`:

```sh
cargo install --git https://github.com/longbridge/nsh --rev f98303b6c31c498ccdfc4a383542695d966aae43 nsh-cli --locked
cd apps/app
nsh package --target macos --sign -   # .nsh/out/DroneRefly.app, for this Mac alone
```

`--target linux --format deb` and `--target windows` make those of the other systems, each on its own.

## In the browser

The build needs the `wasm32-unknown-unknown` target, NSH's command line as above, wasm-bindgen's of the version in `Cargo.lock`, and a clang and an `llvm-ar` that know WebAssembly, for zstd: those of Xcode do not. Name others with `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown`. `NSH` names NSH's command line if it isn't in the path.

```sh
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo xtask app    # the web app, in apps/app/dist
cargo xtask web    # the same, served on http://localhost:8787 with the relay
```

To work on it, `nsh run --target web` from here builds again at each change, without what is served beside the app.

The map is drawn with WebGPU, which browsers only give to a page in `https` or at `localhost`, else with WebGL 2. Without either, a message stands in place of the map.

The logs are read, and the tiles of the map decoded, in workers made from a `blob:` address. Where a Content-Security-Policy refuses it (`worker-src`), the page does it, and stops while it does.

`cargo xtask app` puts these beside the package: `timezones.tzb`, without which the dates of most logs stay in UTC, the files of `web/`, without which no server can be signed in to, and the example flights.

### Encrypted logs

The web app asks no DJI key. The DJI API refuses requests whose `Origin` is another site, so the app asks `/dji-api/keychains` on its own server, which adds its key and forwards to `https://dev.dji.com/openapi/v1/flight-records/keychains`, without the browser's `Origin`. The log stays in the browser.

`cargo xtask web` runs that relay. It needs Node.js, and the key in `cloudflare/.dev.vars`, which git ignores, as `DJI_API_KEY=…`.

### Deploy on Cloudflare

`cloudflare/` holds the deployment of app.dronerefly.com: the files of `dist/`, and a worker that runs only for `/dji-api/keychains`. It answers the app's own pages only, limits the requests per address, and keeps nothing of them. Its key is its secret `DJI_API_KEY`, set once with `npx wrangler@4 secret put DJI_API_KEY`: without it, the encrypted logs don't open.

```sh
cargo xtask app
cd apps/app/cloudflare
npm test          # the worker alone
npm run deploy    # needs a Cloudflare account with the domain
```

For another domain, change `routes` in `wrangler.jsonc`.

## Example flights

Their files are in `assets/examples`: a flight file, made from a log by `dronerefly convert <log> --no-serials --no-images -o <id>.refly`, and for those the site shows, a picture of its map, 720 × 450. The logs are of VTO Inc.'s Drone Forensics Program (`LICENSE-VTO.txt`). The pictures show the imagery of the USGS National Map, in the public domain, on the elevation of Mapterhorn with the buildings of OpenStreetMap (© OpenStreetMap contributors).

The site's guides open them by their address, `?url=examples/rockies.refly`:

| File | Log | Guide |
|---|---|---|
| `tip-over.refly` | DF003 | Crash analysis |
| `cut-short.refly` | DF048 | Find a lost drone |
| `good-battery.refly` | DF005, `DJIFlightRecord_2017-06-29_11-20-32` | Is my battery still good?, with `rockies.refly` |
| `came-home.refly` | DF062, `DJIFlightRecord_2018-06-19_14-57-20` | Why did it come home on its own? |
| `no-brakes.refly` | DF001, `DJIFlightRecord_2018-06-19_13-16-58` | Why didn't it stop? |
