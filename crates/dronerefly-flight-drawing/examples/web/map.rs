//! The map of a flight on the canvas of a page: its GPU, its tiles, and the user's moves.

use std::sync::Arc;
use std::time::Duration;

use dronerefly_flight_drawing::map::choices::{Camera, Choices, Display, MapLook};
use dronerefly_flight_drawing::map::hands::{pinched, wheeled, Moves, Pair};
use dronerefly_flight_drawing::map::mapbox::Mapbox;
use dronerefly_flight_drawing::map::scene::{Drawing, Scene};
use dronerefly_flight_drawing::map::traffic::Spotted;
use dronerefly_map::platform::{Failure, Fetching, Platform, Work};
use dronerefly_map::{Drag, Viewport};
use dronerefly_map_text::{Face, Typeface};
use dronerefly_map_wgpu::Renderer;
use js_sys::{Function, Promise};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::HtmlCanvasElement;

use super::Viewer;

const INTER: &[u8] =
    include_bytes!("../../../dronerefly-flight-views/assets/fonts/Inter-Variable.ttf");

/// The page as the map's platform: `wake` is told in how many milliseconds a frame is due
struct Page {
    wake: Function,
}

impl Platform for Page {
    fn fetch(&self, url: String) -> Fetching {
        Box::pin(async {
            let response = ehttp::fetch_async(ehttp::Request::get(url)).await;
            let response = response.map_err(Failure::Failed)?;
            match response.status {
                204 | 404 | 410 => Err(Failure::Missing),
                200..=299 => Ok(response.bytes),
                status => Err(Failure::Failed(format!("status {status}"))),
            }
        })
    }

    fn spawn(&self, work: Work) {
        spawn_local(work);
    }

    fn wake(&self, after: Duration) {
        let after = after.as_millis() as f64;
        drop(self.wake.call1(&JsValue::NULL, &after.into()));
    }

    /// The browser draws and answers the user before the next timer
    fn pause(&self) -> Work {
        let next = Promise::new(&mut |resolve: Function, _| {
            let later = web_sys::window().map(|w| w.set_timeout_with_callback(&resolve));
            if !matches!(later, Some(Ok(_))) {
                drop(resolve.call0(&JsValue::NULL));
            }
        });
        Box::pin(async {
            drop(JsFuture::from(next).await);
        })
    }
}

/// The GPU on a canvas
#[wasm_bindgen]
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    backend: &'static str,
}

#[wasm_bindgen]
impl Gpu {
    /// With WebGPU where the browser has it, else with WebGL 2
    pub async fn open(canvas: HtmlCanvasElement) -> Result<Gpu, JsError> {
        // Asked before the canvas is taken: it has one kind of context for good
        let has_webgpu = wgpu::util::is_browser_webgpu_supported().await;
        let (backends, backend) = match has_webgpu {
            true => (wgpu::Backends::BROWSER_WEBGPU, "WebGPU"),
            false => (wgpu::Backends::GL, "WebGL 2"),
        };
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await?;
        let config = surface.get_default_config(&adapter, 1, 1);
        let mut config = config.ok_or_else(|| JsError::new("no format to draw in"))?;
        // The colors are written as they are
        let formats = surface.get_capabilities(&adapter).formats;
        if let Some(format) = formats.into_iter().find(|format| !format.is_srgb()) {
            config.format = format;
        }
        Ok(Gpu {
            renderer: Renderer::new(&device, &queue, config.format),
            device,
            queue,
            surface,
            config,
            backend,
        })
    }

    #[wasm_bindgen(getter)]
    pub fn backend(&self) -> String {
        self.backend.to_owned()
    }
}

impl Gpu {
    /// Draws a frame; not while the canvas has no image for it
    fn show(&mut self, drawing: &Drawing) -> bool {
        let [width, height] = drawing.frame.size;
        if [self.config.width, self.config.height] != [width, height] {
            (self.config.width, self.config.height) = (width, height);
            self.surface.configure(&self.device, &self.config);
        }
        let image = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(image)
            | wgpu::CurrentSurfaceTexture::Suboptimal(image) => image,
            _ => {
                // Configured again by the next one
                self.config.width = 0;
                return false;
            }
        };
        let target = image.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let (device, queue) = (&self.device, &self.queue);
        let (frame, names) = (&drawing.frame, drawing.names.as_ref());
        self.renderer
            .show(device, queue, &mut encoder, &target, frame, names);
        queue.submit([encoder.finish()]);
        queue.present(image);
        true
    }
}

#[wasm_bindgen]
pub struct MapView {
    gpu: Gpu,
    pub(super) scene: Scene,
    pub(super) choices: Choices,
    /// The aircraft around the drone in the last frame
    pub(super) around: Vec<Spotted>,
    moves: Moves,
    fingers: Option<Pair>,
    pub(super) viewport: Viewport,
}

#[wasm_bindgen]
impl Viewer {
    pub fn map(&self, gpu: Gpu, wake: Function, dark: bool) -> MapView {
        let choices = Choices {
            camera: Camera::Free,
            display: Display::of("Flight"),
            dark,
            look: MapLook::default(),
            servers: Mapbox::default().servers(),
            trees: false,
            language: Default::default(),
            framing: Default::default(),
        };
        let inter = Face::new(INTER).axis(*b"wght", 400.0);
        let lettering = Typeface::new(vec![inter]);
        let page = Arc::new(Page { wake });
        MapView {
            gpu,
            scene: Scene::new(&self.flight, page, lettering, choices.clone()),
            choices,
            around: Vec::new(),
            moves: Moves::default(),
            fingers: None,
            viewport: Viewport {
                size: [0.0; 2],
                ..Viewport::default()
            },
        }
    }
}

#[wasm_bindgen]
impl MapView {
    pub fn resize(&mut self, w: f32, h: f32, scale: f32) {
        self.viewport = Viewport {
            origin: [0.0; 2],
            size: [w, h],
            scale,
        };
    }

    /// Whether another frame is to follow
    pub fn draw(&mut self, viewer: &Viewer, now: f64, dt: f32) -> bool {
        let [w, h] = self.viewport.size;
        if w < 1.0 || h < 1.0 {
            return false;
        }
        let gestures = self.moves.take(now, dt);
        let t = viewer.playhead();
        let drawing = self.scene.frame(&gestures, &self.viewport, t);
        let Some(drawing) = drawing else { return false };
        let is_shown = self.gpu.show(&drawing);
        self.around = drawing.around;
        !is_shown || drawing.again
    }

    pub fn cameras(&self) -> Vec<String> {
        Camera::ALL.map(|camera| camera.name().to_owned()).into()
    }

    pub fn set_camera(&mut self, index: usize) {
        self.choices.camera = Camera::ALL[index];
        self.scene.choose(self.choices.clone());
    }

    pub fn set_drawn(&mut self, drawn: bool) {
        self.choices.display.drawn = drawn;
        self.scene.choose(self.choices.clone());
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.choices.dark = dark;
        self.scene.choose(self.choices.clone());
    }

    pub fn toggle_flat(&mut self) {
        self.scene.toggle_flat();
    }

    pub fn fit(&mut self) {
        self.scene.fit();
    }

    pub fn face_north(&mut self) {
        self.scene.face_north();
    }

    pub fn credits(&self) -> String {
        self.scene.credits()
    }

    pub fn press(&mut self, at: f64) {
        self.moves.press(at);
    }

    pub fn point(&mut self, x: f32, y: f32) {
        self.moves.point(Some([x, y]));
    }

    pub fn drag(&mut self, dx: f32, dy: f32, turns: bool) {
        let kind = if turns { Drag::Turn } else { Drag::Pan };
        self.moves.drag(kind, [dx, dy]);
    }

    pub fn release(&mut self) {
        self.fingers = None;
        self.moves.release();
    }

    pub fn wheel(&mut self, x: f32, y: f32, by: f32, ctrl: bool) {
        self.moves.zoom(wheeled(by, ctrl), Some([x, y]));
    }

    /// A step of a pinch on a touchpad, where the browser tells it apart from the wheel
    pub fn pinch(&mut self, x: f32, y: f32, by: f32) {
        self.moves.zoom(pinched(by), Some([x, y]));
    }

    /// Where two fingers are, each time they move
    pub fn fingers(&mut self, a: &[f32], b: &[f32]) {
        let now = [[a[0], a[1]], [b[0], b[1]]];
        let pair = self.fingers.get_or_insert_with(|| Pair::new(now));
        if let Some(does) = pair.go(now) {
            self.moves.follow(does, self.choices.camera);
        }
    }
}
