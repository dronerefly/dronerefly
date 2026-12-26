//! The flight log viewer, on the desktop and in the browser from the same code.

mod app;
mod content;
mod controls;
mod desktop;
mod dialogs;
#[cfg(any(target_arch = "wasm32", test))]
mod examples;
mod flights;
mod home;
#[cfg(not(target_arch = "wasm32"))]
mod library;
mod loading;
mod logo;
mod phone;
mod platform;
mod shell;
mod toasts;
mod workspaces;

/// The app's name: the window's title without a flight, its menu's, and the brand of the web page
const NAME: &str = "DroneRefly";

/// The app's icon, for the window and the Dock: on the web the page's icon is `icon.svg`
#[cfg(not(target_arch = "wasm32"))]
fn icon() -> egui::IconData {
    const SIZE: u32 = 256;
    egui::IconData {
        rgba: logo::icon_rgba(SIZE),
        width: SIZE,
        height: SIZE,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    // Where each frame's time goes, for `puffin_viewer`: egui's, wgpu's and the viewer's scopes
    #[cfg(feature = "profile")]
    let _profiler = {
        puffin::set_scopes_on(true);
        let address = format!("127.0.0.1:{}", puffin_http::DEFAULT_PORT);
        let server = puffin_http::Server::new(&address).expect("the profiler's port is free");
        eprintln!("Profiling: run `puffin_viewer --url {address}`");
        server
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(NAME)
        // A screenshot's window opens at its size, rather than growing to it once shown
        .with_inner_size(app::screenshot_window().unwrap_or(egui::vec2(1280.0, 800.0)))
        // Narrower for a screenshot at the map's smallest breakpoint
        .with_min_inner_size(if app::screenshot_window().is_some() {
            [320.0, 400.0]
        } else {
            [720.0, 480.0]
        })
        .with_drag_and_drop(true)
        .with_icon(icon());
    // On macOS the top bar is the title bar: the content goes under it, the window's buttons over
    // the top bar, as in the system's own apps
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        // A screenshot is taken at the first size, not at the size the user left
        persist_window: std::env::var_os("VIEWER_SCREENSHOT").is_none(),
        ..Default::default()
    };
    let app: eframe::AppCreator<'_> = Box::new(|cc| Ok(Box::new(app::ViewerApp::new(cc))));
    #[cfg(target_os = "macos")]
    {
        use winit::event_loop::EventLoop;

        let events = EventLoop::<eframe::UserEvent>::with_user_event().build()?;
        platform::opened::listen();
        let mut app = eframe::create_native(NAME, options, app, &events);
        events.run_app(&mut app)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    eframe::run_native(NAME, options, app)
}

/// Starts in the page's `<canvas id="viewer">`; the loading message is replaced by the error if
/// the app fails to start
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|window| window.document()) else {
            return;
        };
        let canvas = document
            .get_element_by_id("viewer")
            .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let result = match canvas {
            Some(canvas) => {
                platform::tiles::start();
                eframe::WebRunner::new()
                    .start(
                        canvas,
                        eframe::WebOptions::default(),
                        Box::new(|cc| Ok(Box::new(app::ViewerApp::new(cc)))),
                    )
                    .await
            }
            None => Err("no <canvas id=\"viewer\"> in the page".into()),
        };
        if let Some(loading) = document.get_element_by_id("loading") {
            match result {
                Ok(()) => loading.remove(),
                Err(error) => loading.set_text_content(Some(&format!(
                    "The viewer failed to start: {}",
                    error.as_string().unwrap_or_else(|| format!("{error:?}"))
                ))),
            }
        }
    });
}
