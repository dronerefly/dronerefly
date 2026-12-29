# DroneRefly on NSH

The next app of DroneRefly, on [NSH](https://github.com/longbridge/nsh): native views on macOS, Windows and Linux, HTML in the browser. In the making beside `apps/app`, which stays the app until this one does all it does.

It lists the example flights and opens each in a tab: its views, with the map, the charts, the table of the log, the analyses and the others in panels to pull, fold, move, enlarge, add and remove, and its timeline. The user's own views go beside those ready for the kind of flight. No log nor library can be opened yet, and nothing is kept from one start to the next.

```sh
cargo run -p dronerefly-nsh --release
cargo test -p dronerefly-nsh
```

On Linux, install `libgtk-4-dev` and `clang` first.

In the browser, from this folder, with NSH's command line of the same version as in `Cargo.toml`:

```sh
cargo install nsh-cli --version 0.11.1 --locked
nsh run --target web
```

The build needs a clang and an `llvm-ar` that know WebAssembly, for zstd: those of Xcode do not. Name others with `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown`.

The browser must have WebGPU: without it the map stays empty.

The tiles of the map are decoded in workers made from a `blob:` address. Where a Content-Security-Policy refuses it (`worker-src`), they are decoded in the page, which slows the map while it moves.
