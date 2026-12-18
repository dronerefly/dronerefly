//! The window around the app, which the top bar stands for. On macOS the top bar is the title
//! bar: the content goes under it, and the system's buttons sit over its left end, centered on
//! its height. Elsewhere the system keeps its title bar, and on the web the page has none.
//! Dragging an empty place of the top bar moves the window, a double click zooms it, and the
//! window's title names the open flight.

use egui::{Context, Rect, Response, Sense, Ui, ViewportCommand};

/// The top bar as the window's title bar
#[derive(Default)]
pub struct TitleBar {
    /// From the window's left edge to the end of the system's buttons, with room after them;
    /// 0 without buttons over the top bar
    pub buttons: f32,
    /// The pointer is over one of the top bar's controls, not over an empty place
    pub over_control: bool,
}

#[cfg(target_os = "macos")]
impl TitleBar {
    /// Puts the system's buttons at the middle of the top bar, `height` high. In full screen they
    /// hide with the menu bar.
    pub fn place_buttons(&mut self, frame: &eframe::Frame, ctx: &Context, height: f32) {
        /// After the zoom button
        const GAP: f32 = 14.0;
        let full_screen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        // The window's points are the system's, egui's follow its zoom
        let zoom = ctx.zoom_factor();
        let end = (!full_screen)
            .then(|| {
                with_window(frame, |window| {
                    center_buttons(window, f64::from(height * zoom))
                })
            })
            .flatten();
        self.buttons = end.map_or(0.0, |end| end as f32 / zoom + GAP);
    }
}

/// What `f` tells of the system's window
#[cfg(target_os = "macos")]
fn with_window<R>(
    frame: &eframe::Frame,
    f: impl FnOnce(&objc2_app_kit::NSWindow) -> Option<R>,
) -> Option<R> {
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = frame.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the handle's view is the window's content view, alive while the frame is drawn,
    // and the app draws on the main thread
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    f(&*view.window()?)
}

/// Whether the system moves the window when its title bar is dragged. Not while the pointer is
/// over a control of the top bar, such as a tab, which takes the drag.
#[cfg(target_os = "macos")]
pub fn set_movable(frame: &eframe::Frame, movable: bool) {
    with_window(frame, |window| {
        if window.isMovable() != movable {
            window.setMovable(movable);
        }
        Some(())
    });
}

/// Centers the system's window buttons in a bar `height` high at the window's top, as far from
/// its left edge as from its top, and returns where they end. The system puts them back at its own
/// place when the window resizes: called every frame, it moves them only when they moved.
#[cfg(target_os = "macos")]
fn center_buttons(window: &objc2_app_kit::NSWindow, height: f64) -> Option<f64> {
    use objc2_app_kit::NSWindowButton;

    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let others = [
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ]
    .map(|kind| window.standardWindowButton(kind));
    // The buttons are in the title bar's view, in its container, which takes the bar's height
    // SAFETY: views of the window, read and moved on the main thread
    let container = unsafe { close.superview().and_then(|bar| bar.superview()) }?;
    let mut rect = container.frame();
    let bottom = window.frame().size.height - height;
    if (rect.size.height - height).abs() > 0.5 || (rect.origin.y - bottom).abs() > 0.5 {
        rect.size.height = height;
        rect.origin.y = bottom;
        container.setFrame(rect);
    }
    let size = close.frame().size;
    let top = (height - size.height) / 2.0;
    // Their spacing is the system's: kept from the first two
    let spacing = match &others[0] {
        Some(next) => next.frame().origin.x - close.frame().origin.x,
        None => 20.0,
    };
    let mut end = top + size.width;
    let buttons = std::iter::once(Some(close)).chain(others);
    for (index, button) in buttons.enumerate() {
        let Some(button) = button else {
            continue;
        };
        let mut origin = button.frame().origin;
        let x = top + index as f64 * spacing;
        if (origin.x - x).abs() > 0.5 || (origin.y - top).abs() > 0.5 {
            origin.x = x;
            origin.y = top;
            button.setFrameOrigin(origin);
        }
        end = x + size.width;
    }
    Some(end)
}

/// The empty places of the top bar, `rect`, move and zoom the window as a title bar does. Called
/// before the bar's controls are added, which take the pointer over it.
pub fn title_bar(ui: &mut Ui, rect: Rect) -> Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with("title_bar"),
        Sense::click_and_drag(),
    );
    if cfg!(not(target_arch = "wasm32")) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if response.double_clicked() {
            let zoomed = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!zoomed));
        }
    }
    response
}

/// Whether the pointer is over a control that takes the drags over the title bar, `empty`
pub fn over_control(ui: &Ui, empty: &Response) -> bool {
    let pointer = ui.input(|i| i.pointer.latest_pos());
    pointer.is_some_and(|p| empty.rect.contains(p)) && !empty.hovered() && !empty.dragged()
}

/// Names the window, or on the web the page's tab, after `title`
pub fn set_title(ctx: &Context, title: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    ctx.send_viewport_cmd(ViewportCommand::Title(title.to_owned()));
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        if let Some(document) = web_sys::window().and_then(|window| window.document()) {
            document.set_title(title);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_takes_the_drags_of_the_title_bar() {
        let ctx = Context::default();
        let frame = |x: f32| {
            let mut over = false;
            let bar = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 32.0));
            let input = egui::RawInput {
                screen_rect: Some(bar.with_max_y(200.0)),
                events: vec![egui::Event::PointerMoved(egui::pos2(x, 16.0))],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let empty = title_bar(ui, bar);
                over = over_control(ui, &empty);
                let tab = Rect::from_min_size(egui::pos2(100.0, 4.0), egui::vec2(80.0, 24.0));
                ui.interact(tab, ui.scope_id().with("tab"), Sense::click_and_drag());
            });
            output.textures_delta.clear();
            over
        };
        frame(140.0);
        assert!(frame(140.0));
        frame(300.0);
        assert!(!frame(300.0));
    }
}
