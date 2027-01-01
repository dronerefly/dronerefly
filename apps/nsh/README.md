# DroneRefly on NSH

The next app of DroneRefly, on [NSH](https://github.com/longbridge/nsh): native views on macOS, Windows and Linux, HTML in the browser. In the making beside `apps/app`, which stays the app until this one does all it does.

It keeps the logs opened, by the button, by a drop on the window or from the system, in a library: a folder of its own, `libraries/My flights` in the app's data folder, with a copy of each log. The list shows them by month, or in the order of their length, distance or height. A search narrows it, and filters beside it: the period, the colors, the tags, the aircraft and the batteries, for the totals too. `Add flights`, under the list, takes files or all the logs of a folder. A press picks a flight, two open it, and a right click colors it, renames it or puts it in the trash. The panel at the right (`mod+i`) tells about the flight picked, and keeps its color, its tags and a note in the library; a tag pressed lists the flights that have it. A flight exports from there or from its menu, and all those listed from the menu of their count: the log as it was imported, or a Refly, GPX, KML, GeoJSON or CSV file. The table of the log exports the rows and the columns it shows, and an image enlarged is saved as the log holds it. In the browser the flights stay in memory, until the page closes. This session holds 20 flights or 500 MB at most. There, a log also opens by its address, from `Open from URL` or from that of the page, `?url=https://example.com/flight.txt`, as many times as there are logs: its site must let other sites read it. The address of the page follows what is opened and removed, to share it or load it again. There can be several libraries, each its own folder: the menu under the name makes one, opens the folder of another, on any disk, and goes from one to the other, the flights open staying in their tabs. A library whose disk is away opens by itself when it is back. In the settings, each is taken off the list, which can be undone, or erased; its files are checked, and it is copied or moved whole. One whose database is damaged is made again from its last backup and its logs. An empty library offers example flights to try, which join it.

A library may also be on a DroneRefly server (`apps/server`), read live and shared with others. `Connect to server`, in the same menu, takes its address or an invitation, and the user signs in from the browser: the app never sees the password, and keeps its token as it keeps the DJI key. What others change shows within 30 seconds, or when the window is back in front. What was seen is kept on this computer, 1 GB at most: without a network the library opens as it was, to be looked at and not changed. Each user does what the server lets them, accounts and members are managed on its pages, and two notes written at the same time are both shown, for one to choose. On the web, the server's page opens in another tab, the token is kept by the browser, and what was seen goes with the page.

The page that a server itself gives is already signed in, by its cookie: it opens on the libraries of this server and has these alone, with the account and the way out in the same menu. To try it, with `NSH` naming NSH's command line if it isn't in the path:

```sh
cargo xtask server --next --data data
```

Each flight shows in a tab: its views, with the map, the charts, the table of the log, the analyses and the others in panels to pull, fold, move, enlarge, add and remove, and its timeline. The heights over the ground come a moment later, from the elevation tiles under its track. The user's own views go beside those ready for the kind of flight, until the app quits.

The settings, in the menu of the library or by `mod+,`, act at once and are kept: the theme, the units, the stick mode, the serial numbers, the look of the map, the name of the library. An encrypted DJI log waits in the library until the user's App Key is set there, or given in `DJI_API_KEY`. The key is kept in the keychain of the system, by a debug build in a file of the app's data folder.

```sh
cargo run -p dronerefly-nsh --release
cargo test -p dronerefly-nsh
```

On Linux, install `libgtk-4-dev` and `clang` first.

In the browser, from this folder, with NSH's command line of the same version as in `Cargo.toml`:

```sh
cargo install nsh-cli --version 0.12.0 --locked
nsh run --target web
```

The build needs a clang and an `llvm-ar` that know WebAssembly, for zstd: those of Xcode do not. Name others with `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown`.

The browser must have WebGPU, which it only gives to a page in `https` or at `localhost`: without it, a message stands in place of the map.

The logs are read, and the tiles of the map decoded, in workers made from a `blob:` address. Where a Content-Security-Policy refuses it (`worker-src`), the page does it, and stops while it does.

These are served beside the package, as for `apps/app`: `timezones.tzb`, written by `cargo xtask time-zones <file>`, without which the dates of most logs stay in UTC, the files of `web/`, without which no server can be signed in to, and the relay at `/dji-api/keychains`, without which encrypted DJI logs can't be opened.
