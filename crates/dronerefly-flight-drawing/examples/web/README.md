# Charts on Canvas 2D

Four charts of a flight in a page, drawn by `dronerefly-flight-drawing` with no UI framework. From the root of the repository:

```sh
cargo build -p dronerefly-flight-drawing --example web --target wasm32-unknown-unknown --profile web-release
wasm-bindgen --target web --no-typescript --out-dir crates/dronerefly-flight-drawing/examples/web/pkg target/wasm32-unknown-unknown/web-release/examples/web.wasm
python3 -m http.server 8788
```

Then open `http://localhost:8788/crates/dronerefly-flight-drawing/examples/web/`.
