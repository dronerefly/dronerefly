# DroneRefly

The viewer of DJI flight logs, on the desktop and in the browser from the same code (egui).

This is the standalone app: the window, the app's menu, the workspaces, their tabs and the docking of their panels, the files and the DJI key. What the panels show, the timeline and the theme are the library `crates/dronerefly-flight-views`, which this app hosts.

## Run

On the desktop:

```sh
cargo run -p dronerefly-app --release
```

The DJI API key set in the settings goes to the system keychain. A debug build (`cargo run` without `--release`) keeps it instead in `dji-api-key.debug`, readable by the user only, in the app's settings folder (`~/Library/Application Support/com.dronerefly.app` on macOS): each build is a new binary, which the macOS keychain would ask to allow on every run.

As a macOS app, with
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) (`cargo install cargo-packager --locked`):

```sh
cd apps/app
cargo packager --release   # target/release/DroneRefly.app, and a .dmg
```

Run from `cargo run`, the app is named after its binary in the menu bar. Its icon,
`assets/brand/icon@2x.png`, is drawn from the mark: `VIEWER_WRITE_ICON=1 cargo test -p
dronerefly-app the_bundles_icon` writes it again after a change to it.

In the browser, with [trunk](https://trunkrs.dev) and the `wasm32-unknown-unknown` target:

```sh
cd apps/app
cargo xtask web        # http://127.0.0.1:8080, with the relay for the encrypted logs
trunk serve            # the same without the relay
trunk build --release --cargo-profile web-release   # the build CI checks, in dist/
```

### Libraries

On the desktop, the flights are kept in libraries: folders with the logs and a database, by default in `libraries` of the app's data folder (`~/Library/Application Support/com.dronerefly.app` on macOS). `src/library` draws them, over the crates `dronerefly-library` and `dronerefly-library-local`. Others are on servers (`apps/server`), over `dronerefly-library-remote`: what is seen of them is kept in the app's cache folder, 1 GB at most, and what signs in to a server is in the system keychain.

On the web, "This session" is there, over `dronerefly-library-memory`: all that is opened goes to it, and is gone once the page is closed. Nothing can be written of its flights, which would be lost: no names, tags nor notes, and the screen says that nothing is saved. It holds 20 flights or 500 MB of logs at most: a page has little memory, and each encrypted log asks our relay for its keys. Those are asked for once: the tab keeps them until it is closed, for a page loaded again. The first screen stays until it has a flight, and a phone only plays. On the desktop, `VIEWER_SESSION=1` shows it in the captures and the tries.

Beside it are the libraries of the servers the user signs in to (`src/platform/sign_in.rs`): the page of the server opens in another tab, and comes back to `signed-in.html`, which tells the app. The browser keeps the token of each server, and nothing of the flights but in the memory of the page. A link (`?url=`) always goes to "This session", never to a server. From an HTTPS page, a server must have HTTPS too, unless it is on the same computer.

When a server of ours gives the page (`dronerefly-server --app`), it says so in it (`src/platform/own_server.rs`). The same build then has the libraries of that server alone: no "This session", no other server, no examples, and `?url=` does nothing. A log is added to the one that is open, or not opened. It opens on the last one used or the first, signed in by the cookie of the browser: it asks nothing and has no token. The app's menu, named after the server, has the pages that manage it, the account and the way out. The menu of the library has the page of its members. On a phone, the flights of the library are a list, and a touch plays one. They are added, sorted and changed from a computer.

### Open a log from its address

On the web, "Open from URL…" in the app's menu opens a log by its address, and `?url=` in the
page's own does at launch. The page's address follows what is opened that way, to share it:

```
https://app.dronerefly.com/?url=https://example.com/flights/log.txt
```

With several, `?url=…&url=…`, the first flight plays, beside the list of "This session" where the others go as they come. One that fails doesn't stop the others, and the next one plays in its place. The address keeps those of all the flights of the session that come from the web, until they are deleted. On a phone, only the first one opens.

The browser downloads it from its site straight into the page: it doesn't go through the app's
server. Its site must let other sites read it, with the header `Access-Control-Allow-Origin`.
An address with a `?`, a `&`, a `#` or a `%` of its own is encoded first, with
`encodeURIComponent`. A relative address is one on the app's own site.

### Example flights

On the web, the empty screen shows example flights to try the app with (`src/examples.rs`). Their
files are in `assets/examples`, fetched when they are shown or opened: a flight file, made from a
log by `dronerefly convert <log> --no-serials --no-images -o <id>.refly`, and a picture of its map, 720 × 450, cropped from
a `VIEWER_SCREENSHOT`. The logs are of VTO Inc.'s Drone Forensics Program (`LICENSE-VTO.txt`). The
pictures show the imagery of the USGS National Map, in the public domain, given as
`VIEWER_IMAGERY`, on the elevation of Mapterhorn with the buildings of OpenStreetMap
(© OpenStreetMap contributors).

`tip-over.refly`, of the same program (DF003, without its serial numbers), isn't on the empty screen: the
site's guide "Crash analysis" opens it with `?url=examples/tip-over.refly`. Nor is `cut-short.refly`
(DF048, the same way), for the guide "Find a lost drone". Nor is
`good-battery.refly` (DF005, `DJIFlightRecord_2017-06-29_11-20-32`, the same way), for the guide "Is my battery still good?", which
opens `rockies.refly` too. Nor is `came-home.refly`
(DF062, `DJIFlightRecord_2018-06-19_14-57-20`, the same way), for the guide "Why did it come home on its own?". Nor is `no-brakes.refly`
(DF001, `DJIFlightRecord_2018-06-19_13-16-58`, the same way), for the guide "Why didn't it stop?".

### Encrypted logs on the web

The web app asks no DJI key. The DJI API refuses requests whose `Origin` is another site, so the
web build asks `/dji-api/keychains` on its own server, which adds its key and forwards to
`https://dev.dji.com/openapi/v1/flight-records/keychains`, without the browser's `Origin`. The log
stays in the browser. On the desktop, the viewer calls the DJI API directly, with the user's key.

`cargo xtask web` runs that relay beside `trunk serve`, and gives trunk its own arguments
(`cargo xtask web --release`). It needs Node.js, and the key in `cloudflare/.dev.vars`, which git
ignores, as `DJI_API_KEY=…`. To run the relay alone, `npm run relay` in `cloudflare/`.

### Deploy on Cloudflare

`cloudflare/` holds the deployment of app.dronerefly.com: the files of `dist/`, and a worker that
runs only for `/dji-api/keychains`. It answers the app's own pages only, limits the requests per
address, and keeps nothing of them. Its key is its secret `DJI_API_KEY`, set once with
`npx wrangler@4 secret put DJI_API_KEY`: without it, the encrypted logs don't open.

```sh
cd apps/app
trunk build --release --cargo-profile web-release
cd cloudflare
npm test          # the worker alone
npm run dev       # the build and the relay, on http://localhost:8787
npm run deploy    # needs a Cloudflare account with the domain
```

For another domain, change `routes` in `wrangler.jsonc`.

## Checks without a person

On the desktop, three variables open a log and save a screenshot, then quit:

```sh
VIEWER_OPEN=tests/fixtures/v11_mavic2.txt VIEWER_AT=10 \
VIEWER_SCREENSHOT=viewer.png cargo run -p dronerefly-app
```

The screenshot is taken once the log is open, the map drawn and the panels settled. It never reads the system keychain, which would ask to allow each new build: an encrypted log needs `DJI_API_KEY`.

`VIEWER_UNITS` shows the values in other units: `metric` (the default), `kmh` or `imperial`. `VIEWER_IMAGERY` drapes the imagery of another tile server on the map's land, by its URL with `{z}`, `{x}` and `{y}` in it, over the one chosen in the settings. `VIEWER_BASEMAP` draws the land as a `map` or as `satellite` imagery (the default). `VIEWER_THEME` draws the viewer `light`, `dark` or as the `system` (the default). `VIEWER_LANGUAGE` names the places of the map in a language, `fr` or `zh-CN`: the system's by default, English in a screenshot. `VIEWER_TAB` opens a tab of the workspace the flight opens, by its name: `battery`. `VIEWER_TABS` opens a workspace made of the app's tabs, by name and separated by commas, `empty` for an empty one, the last one open: `flight,battery,empty`. `VIEWER_MAXIMIZE` shows the group of a panel alone in its tab, by its id: `map`, `details`, `chart_height`… A screenshot run saves neither its choices nor its window size.

It has none of your libraries either, only the one in the folder `VIEWER_LIBRARY`, made if need be. `VIEWER_LIBRARY_IMPORT` adds a log or a folder of them to it, `VIEWER_LIBRARY_CHOOSE` chooses that many flights, `VIEWER_LIBRARY_TICK` ticks the first aircraft and the first battery, `VIEWER_LIBRARY_PLAY` opens the first one with the list beside it, and `VIEWER_LIBRARY_VIEW` shows the totals with `overview`, or the map with `map`, in place of the list. `VIEWER_LIBRARY_HAS` and `VIEWER_LIBRARY_CAN` limit it to these features and rights, as a service would: `VIEWER_LIBRARY_HAS=search,tags VIEWER_LIBRARY_CAN=add`. Without a folder, `VIEWER_SERVER` is the address of a server and `VIEWER_SERVER_TOKEN` what opens it: the first of its libraries is shown.
