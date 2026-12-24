# dronerefly-flight-log-js

The npm package `@dronerefly/flight-log`, in wasm: [what it does](js/README.md).

It is `crates/dronerefly-flight-log`, with the same API. The Rust side (`src`) runs at once, `js/flight.js` waits for what comes from outside, and `js/index.js` and `js/node.js` load the files of the package, in a page and in Node.

## Build and test

With [wasm-pack](https://github.com/drager/wasm-pack) and Node 20 or later:

```sh
node build.mjs        # the package, in pkg/
node --test           # what it gives for the logs of tests/fixtures
```

The types of the channels, `js/channels.d.ts`, are written from the model: `UPDATE=1 cargo test -p dronerefly-flight-log-js` when it has a new one.
