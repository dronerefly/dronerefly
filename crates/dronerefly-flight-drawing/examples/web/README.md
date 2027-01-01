# A flight in a page

The map of a flight on the GPU, what lies over it, its small views, its states and four charts on Canvas 2D, from `dronerefly-flight-drawing` and with no UI framework. From the root of the repository:

```sh
cargo build -p dronerefly-flight-drawing --example web --target wasm32-unknown-unknown --profile web-release
wasm-bindgen --target web --no-typescript --out-dir crates/dronerefly-flight-drawing/examples/web/pkg target/wasm32-unknown-unknown/web-release/examples/web.wasm
python3 -m http.server 8788
```

Then open `http://localhost:8788/crates/dronerefly-flight-drawing/examples/web/`.
