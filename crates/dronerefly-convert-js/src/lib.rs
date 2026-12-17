//! Flight logs turned into flight files, and flight files into other formats, for JavaScript: the
//! package `@dronerefly/convert`.
//!
//! What is here runs at once and waits for nothing. What has to wait, the keys of an encrypted log
//! and the map of the time zones, is asked from JavaScript between two calls (`js/convert.js`): a
//! panic on a damaged file is then an error of the call, where it would leave a promise of ours
//! pending for ever.

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod convert;
#[cfg(target_arch = "wasm32")]
mod web;
