//! The viewer as a JavaScript library (`@dronerefly/viewer`): each view of a flight drawn in a
//! canvas of the host's page. One engine for the page, a GPU device, egui's context, the fonts and
//! the map's renderer, draws the views of every viewer; a viewer has a flight, its clock and its
//! views, a view a canvas.
//!
//! A frame is drawn only when something changed, for the views on screen that it changed. See
//! `VIEWER_LIB_DESIGN.md`, "One engine, several canvases".

mod input;
mod options;
mod settings;

#[cfg(target_arch = "wasm32")]
mod web;
