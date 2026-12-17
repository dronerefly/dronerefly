# dronerefly-convert-js

The npm package `@dronerefly/convert`, in wasm: [what it does](js/README.md).

The conversions are those of `crates/dronerefly-convert`. The Rust side (`src`) runs at once, `js/convert.js` waits for what comes from outside, and `js/index.js` and `js/node.js` load the files of the package, in a page and in Node.

## Build and test

With [wasm-pack](https://github.com/drager/wasm-pack) and Node 20 or later:

```sh
node build.mjs        # the package, in pkg/
node --test           # what it gives for the logs of tests/fixtures
```
