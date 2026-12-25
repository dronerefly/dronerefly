//! The about window: the app's mark and what it is, then who made it and how this copy was built

use egui::{CornerRadius, RichText, Sense, Ui, Vec2};

use crate::dialogs;
use dronerefly_flight_views::internal::{theme, widgets};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const LICENSE: &str = env!("CARGO_PKG_LICENSE");
const AUTHORS: &str = env!("CARGO_PKG_AUTHORS");
/// Written by `build.rs`
const COMMIT: &str = env!("VIEWER_COMMIT");
const BUILT: &str = env!("VIEWER_BUILT");
const TARGET: &str = env!("VIEWER_TARGET");
const COMPILER: &str = env!("VIEWER_COMPILER");

/// The words of the site's home page
const TAGLINE: &str = "Refly every flight. On your machine.";
const PITCH: &str = "Replay your drone logs in 3D and understand everything they hold, from DJI, \
                     ArduPilot, Betaflight, Parrot and more.";
const REACH: &str = "Open source, nothing uploaded.";
/// The makers are named for the logs the app reads
const NOT_AFFILIATED: &str = "Not affiliated with DJI or any other drone maker.";
/// Asked by the licence of the map in the app, with which the local time of a flight is found
const TIME_ZONES: &str = "Time zones: © OpenStreetMap contributors, under the ODbL.";

/// The content's width, between its margins
const WIDTH: f32 = 480.0;

#[derive(Default)]
pub struct About {
    pub open: bool,
    /// How far the user moved the window from the middle of the app's
    moved: Vec2,
}

/// Shows the window while it is open, until a close, Esc or a click outside. `renderer` names what
/// draws the app, as the GPU's API and name.
pub fn ui(about: &mut About, renderer: &str, ctx: &egui::Context) {
    if !about.open {
        return;
    }
    let id = egui::Id::unique("about");
    // Whole in the app's window, also once that one is smaller. Its size is the last frame's.
    let size = ctx
        .memory(|m| m.area_rect(id))
        .map_or(Vec2::ZERO, |r| r.size());
    let room = ((ctx.content_rect().size() - size) / 2.0).max(Vec2::ZERO);
    about.moved = about.moved.clamp(-room, room);
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, about.moved);
    let response = egui::Modal::new(id)
        .area(area)
        .frame(widgets::dialog_frame().inner_margin(egui::Margin::ZERO))
        .show(ctx, |ui| {
            let size = Vec2::new(WIDTH + 2.0 * dialogs::MARGIN, dialogs::HEADER_HEIGHT);
            let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing);
            let (top, _) = ui.allocate_exact_size(size, Sense::hover());
            // Its top moves it, as a title bar, where no control is
            about.moved += dialogs::drag(ui, top, id);
            if dialogs::header(ui, top, &format!("About {}", crate::NAME)) {
                ui.close();
            }
            egui::Frame::new()
                .inner_margin(dialogs::MARGIN)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = spacing;
                    ui.set_width(WIDTH);
                    content(ui, renderer);
                });
        });
    if response.should_close() {
        about.open = false;
    }
}

/// What the app is, then who made it and how this copy was built
fn content(ui: &mut Ui, renderer: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
        ui.painter()
            .rect_filled(tile, CornerRadius::same(16), crate::logo::ICON_FILL);
        crate::logo::paint(ui.painter(), tile.shrink(10.0), crate::logo::ICON_INK);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(TAGLINE)
                    .font(theme::semibold(15.0))
                    .color(theme::ink()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(PITCH)
                    .font(theme::body(13.5))
                    .color(theme::ink_2()),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(REACH)
                    .font(theme::body(13.5))
                    .color(theme::ink_2()),
            );
            ui.add_space(4.0);
            ui.hyperlink_to(
                RichText::new("View on GitHub")
                    .font(theme::body(13.5))
                    .color(theme::accent()),
                REPOSITORY,
            )
            .on_hover_text(REPOSITORY);
        });
    });
    ui.add_space(18.0);
    let version = if COMMIT.is_empty() {
        VERSION.to_owned()
    } else {
        format!("{VERSION} ({COMMIT})")
    };
    let rows = [
        ("Author", author(AUTHORS)),
        ("Version", version),
        ("Built", BUILT.to_owned()),
        ("Platform", TARGET.to_owned()),
        ("Compiler", COMPILER.to_owned()),
        ("License", LICENSE.to_owned()),
        ("Renderer", renderer.to_owned()),
    ];
    egui::Grid::new("about_rows")
        .num_columns(2)
        .spacing(Vec2::new(16.0, 8.0))
        // Rows of text: as tall as their text, not as a control
        .min_row_height(18.0)
        .show(ui, |ui| {
            for (name, value) in rows.iter().filter(|(_, v)| !v.is_empty()) {
                ui.label(
                    RichText::new(*name)
                        .font(theme::body(13.0))
                        .color(theme::ink_3()),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .font(theme::body(13.0))
                            .color(theme::ink()),
                    )
                    .selectable(true),
                );
                ui.end_row();
            }
        });
    ui.add_space(14.0);
    for note in [TIME_ZONES, NOT_AFFILIATED] {
        ui.label(
            RichText::new(note)
                .font(theme::body(12.0))
                .color(theme::ink_3()),
        );
    }
}

/// The authors' names, without their emails: `Name <email>:Other` as Cargo gives them
fn author(authors: &str) -> String {
    authors
        .split(':')
        .map(|a| a.split('<').next().unwrap_or(a).trim())
        .filter(|a| !a.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// What draws the app: the graphics API, then the GPU when the system names it
pub fn renderer(state: Option<&eframe::egui_wgpu::RenderState>) -> String {
    let Some(state) = state else {
        return String::new();
    };
    let info = state.adapter.get_info();
    let api = match info.backend {
        eframe::egui_wgpu::wgpu::Backend::Vulkan => "Vulkan".to_owned(),
        eframe::egui_wgpu::wgpu::Backend::Metal => "Metal".to_owned(),
        eframe::egui_wgpu::wgpu::Backend::Dx12 => "DirectX 12".to_owned(),
        eframe::egui_wgpu::wgpu::Backend::Gl if cfg!(target_arch = "wasm32") => "WebGL".to_owned(),
        eframe::egui_wgpu::wgpu::Backend::Gl => "OpenGL".to_owned(),
        eframe::egui_wgpu::wgpu::Backend::BrowserWebGpu => "WebGPU".to_owned(),
        other => format!("{other:?}"),
    };
    if info.name.is_empty() {
        api
    } else {
        format!("{api}, {}", info.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dronerefly_flight_views::{Palettes, Theme};

    #[test]
    fn the_window_is_moved_by_its_top_and_stays_in_the_app() {
        let ctx = egui::Context::default();
        theme::apply(&ctx, &Palettes::default(), Theme::Dark);
        let mut about = About {
            open: true,
            ..Default::default()
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| super::ui(&mut about, "", ui.ctx()));
            output.textures_delta.clear();
            let window = ctx.memory(|m| m.area_rect(egui::Id::unique("about")));
            (about.moved, about.open, window.unwrap())
        };
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![]);
        frame(vec![]);
        let (_, _, window) = frame(vec![]);

        // By the title's text, then far past the app's edge
        let title = window.min + Vec2::new(40.0, 28.0);
        frame(vec![egui::Event::PointerMoved(title)]);
        frame(vec![button(title, true)]);
        let to = title + Vec2::new(30.0, 20.0);
        frame(vec![egui::Event::PointerMoved(to)]);
        let (moved, open, _) = frame(vec![]);
        assert_eq!((moved, open), (Vec2::new(30.0, 20.0), true));
        let far = title - Vec2::splat(2000.0);
        frame(vec![egui::Event::PointerMoved(far)]);
        frame(vec![button(far, false)]);
        let (_, open, window) = frame(vec![]);
        assert!(open);
        assert!(screen.expand(1.0).contains_rect(window), "{window:?}");

        // Its content does not move it
        let (before, _, window) = frame(vec![]);
        let inside = window.center();
        frame(vec![egui::Event::PointerMoved(inside)]);
        frame(vec![button(inside, true)]);
        let to = inside + Vec2::splat(40.0);
        frame(vec![egui::Event::PointerMoved(to)]);
        let (after, _, _) = frame(vec![button(to, false)]);
        assert_eq!(before, after);
    }

    #[test]
    fn authors_lose_their_emails() {
        assert_eq!(author("Ann Lee <ann@example.com>"), "Ann Lee");
        assert_eq!(author("Ann Lee <a@b.c>:Bo"), "Ann Lee, Bo");
        assert_eq!(author(""), "");
    }
}
