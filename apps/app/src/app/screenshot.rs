//! The picture of its own window the app takes for `VIEWER_SCREENSHOT`, once it has settled

use dronerefly_session::Call;
use serde_json::json;

use super::ViewerApp;
use crate::platform::files;

/// `VIEWER_WINDOW=900x640`: the window's size in points, for a screenshot at one of the map's
/// breakpoints
pub fn screenshot_window() -> Option<egui::Vec2> {
    let size = std::env::var("VIEWER_WINDOW").ok()?;
    let (width, height) = size.split_once('x')?;
    Some(egui::vec2(width.parse().ok()?, height.parse().ok()?))
}

/// Seconds from the start that a screenshot's window is asked for its size
const RESIZE_FOR: f64 = 2.0;

pub struct Screenshot {
    path: std::path::PathBuf,
    /// The window's size asked for, asked again until it has it, for `RESIZE_FOR` seconds at
    /// most: a window manager may set its own once the window shows
    window: Option<egui::Vec2>,
    /// When the jobs ended: animations (a modal fading in) take a moment after
    settled_since: Option<f64>,
    /// `VIEWER_ZOOM`: the map nearer or farther by that factor once settled, as its zoom
    /// buttons go, before the shot
    zoom: Option<f32>,
    /// `VIEWER_PLAY`: seconds of playback once settled, before the shot, and when it started;
    /// the same frames at each run, to measure what they cost
    play: Option<f64>,
    playing_since: Option<f64>,
    taken: bool,
}

impl Screenshot {
    /// The one the environment asks for, if any
    pub fn asked() -> Option<Self> {
        use std::env::var_os;

        Some(Screenshot {
            path: var_os("VIEWER_SCREENSHOT")?.into(),
            window: screenshot_window(),
            settled_since: None,
            zoom: var_os("VIEWER_ZOOM").and_then(|s| s.to_str()?.parse().ok()),
            play: var_os("VIEWER_PLAY").and_then(|s| s.to_str()?.parse().ok()),
            playing_since: None,
            taken: false,
        })
    }
}

impl ViewerApp {
    pub fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(screenshot) = &mut self.screenshot else {
            return;
        };
        if screenshot.taken {
            // Until it comes and closes the window: it is read some frames after it was asked
            // for, and nothing else may ask for them
            ctx.request_repaint();
            return;
        }
        // Waits until the jobs end and the map's tiles are drawn, then for the panels and the
        // animations to settle
        let now = ctx.input(|i| i.time);
        if let Some(size) = screenshot.window {
            let have = ctx.content_rect().size();
            if (have - size).length() > 1.0 {
                // Asked again for a while, not against a window manager that keeps its own
                if now < RESIZE_FOR {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                    screenshot.settled_since = None;
                    ctx.request_repaint();
                    return;
                }
                eprintln!(
                    "The window is {}x{}, not {}x{}: the screenshot is taken at its size",
                    have.x, have.y, size.x, size.y
                );
                screenshot.window = None;
            }
        }
        if self.jobs.is_busy() || self.content.viewer.is_busy() {
            screenshot.settled_since = None;
            return;
        }
        let since = *screenshot.settled_since.get_or_insert(now);
        if now - since < 0.6 {
            ctx.request_repaint();
            return;
        }
        if let Some(factor) = screenshot.zoom.take() {
            screenshot.settled_since = None;
            self.content.viewer.zoom_maps(factor);
            ctx.request_repaint();
            return;
        }
        if let Some(seconds) = screenshot.play {
            match screenshot.playing_since {
                None => {
                    screenshot.playing_since = Some(now);
                    self.dispatch(Call::new("playback_play", json!({})));
                    return;
                }
                Some(started) if now - started < seconds => return,
                Some(_) => self.dispatch(Call::new("playback_pause", json!({}))),
            }
        }
        let Some(screenshot) = &mut self.screenshot else {
            return;
        };
        screenshot.taken = true;
        let path = screenshot.path.clone();
        let ctx_ = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |image| {
                if let Err(error) = files::write_png(&path, &image) {
                    eprintln!("{error}");
                }
                ctx_.send_viewport_cmd(egui::ViewportCommand::Close);
            }),
        ));
        ctx.request_repaint();
    }
}
