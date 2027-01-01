//! The viewer as a JavaScript library (`@dronerefly/flight-views`): each view of a flight drawn in a
//! canvas of the host's page. A viewer has a flight, its clock and its views, a view a canvas; one
//! GPU draws the maps of every viewer.
//!
//! What a view shows and what the pointer does in it are `dronerefly-flight-drawing`'s, as in the
//! app: here are only the canvases, their events and the options as JavaScript writes them. A
//! frame is drawn only when something changed, for the views on screen that it changed.

mod colors;
mod input;
mod options;
mod settings;

#[cfg(target_arch = "wasm32")]
mod web;
