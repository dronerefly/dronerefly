//! The engine of the page: the GPU, egui's context, the viewers and their canvases, and the frame
//! that draws them.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use dronerefly_flight_views::internal::theme;
use dronerefly_flight_views::MapOverlays;
use dronerefly_flight_views::View;
use dronerefly_flight_views::{Event as ViewerEvent, Viewer};
use egui::epaint::mutex::RwLock;
use egui::{Event, Modifiers, Pos2, RawInput, Rect, Theme, ViewportId, ViewportInfo};
use serde_json::Value;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use super::canvas::Listeners;
use super::wake;
use crate::input;
use crate::options::{self, Kind, Wheel};
use crate::settings::Backend;

/// The GPU, which draws in every canvas
pub struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    renderer: Arc<RwLock<egui_wgpu::Renderer>>,
    /// The largest side of a canvas, in pixels
    max_side: u32,
    /// With WebGL, the one canvas it draws in, off the page: the image of each view then goes
    /// into the view's canvas. WebGPU draws in each canvas.
    shared: Option<Shared>,
}

/// The canvas WebGL draws every view in, as large as the last one drawn
struct Shared {
    canvas: web_sys::OffscreenCanvas,
    surface: wgpu::Surface<'static>,
    size: Cell<[u32; 2]>,
}

/// Where the frames of a view go
enum Target {
    /// WebGPU's surface of its canvas
    Surface(wgpu::Surface<'static>),
    /// Its canvas, which takes the image WebGL drew
    Bitmap(web_sys::ImageBitmapRenderingContext),
}

impl Gpu {
    /// The device of the backend asked, else of the other, or why there is none: WebGPU first
    /// when none is asked
    pub async fn new(asked: Option<Backend>) -> Result<Gpu, String> {
        let first = asked.unwrap_or(Backend::WebGpu);
        let open = |backend| async move {
            match backend {
                Backend::WebGpu => Gpu::webgpu().await,
                Backend::WebGl => Gpu::webgl().await,
            }
        };
        let why = match open(first).await {
            Ok(gpu) => return Ok(gpu),
            Err(why) => why,
        };
        let other = match first {
            Backend::WebGpu => Backend::WebGl,
            Backend::WebGl => Backend::WebGpu,
        };
        if asked.is_some() {
            let warning = format!("no {} ({why}): drawn with {}", first.name(), other.name());
            web_sys::console::warn_1(&warning.into());
        }
        open(other).await.map_err(|other_why| {
            format!(
                "no {} ({why}) nor {} ({other_why})",
                first.name(),
                other.name()
            )
        })
    }

    /// What the views are drawn with
    pub fn backend(&self) -> Backend {
        match self.shared {
            Some(_) => Backend::WebGl,
            None => Backend::WebGpu,
        }
    }

    async fn webgpu() -> Result<Gpu, String> {
        if !wgpu::util::is_browser_webgpu_supported().await {
            return Err("the browser has no navigator.gpu".into());
        }
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .map_err(|error| error.to_string())?;
        Gpu::with(instance, adapter, preferred_format(), None).await
    }

    /// WebGL's context belongs to one canvas: one off the page, for every view
    async fn webgl() -> Result<Gpu, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(descriptor);
        let canvas = web_sys::OffscreenCanvas::new(1, 1).map_err(|e| format!("{e:?}"))?;
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone()))
            .map_err(|error| error.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|error| error.to_string())?;
        // egui's colors are written as they are: a format that doesn't make them linear
        let formats = surface.get_capabilities(&adapter).formats;
        let format = formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .or(formats.first().copied())
            .ok_or("no format to draw in")?;
        let shared = Shared {
            canvas,
            surface,
            size: Cell::new([0, 0]),
        };
        Gpu::with(instance, adapter, format, Some(shared)).await
    }

    async fn with(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        format: wgpu::TextureFormat,
        shared: Option<Shared>,
    ) -> Result<Gpu, String> {
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("dronerefly"),
            required_limits: adapter.limits(),
            ..Default::default()
        };
        let (device, queue) = adapter
            .request_device(&descriptor)
            .await
            .map_err(|error| error.to_string())?;
        let renderer = egui_wgpu::Renderer::new(&device, format, Default::default());
        let max_side = device.limits().max_texture_dimension_2d;
        device.set_device_lost_callback(|_, _| {
            LOST.set(true);
            wake::soon();
        });
        Ok(Gpu {
            instance,
            adapter,
            device,
            queue,
            format,
            renderer: Arc::new(RwLock::new(renderer)),
            max_side,
            shared,
        })
    }

    /// Where the frames of a canvas go
    fn target(&self, element: &HtmlCanvasElement) -> Result<Target, String> {
        if self.shared.is_some() {
            let context = element
                .get_context("bitmaprenderer")
                .map_err(|e| format!("{e:?}"))?
                .ok_or("the canvas has another context")?;
            return Ok(Target::Bitmap(context.unchecked_into()));
        }
        let target = wgpu::SurfaceTarget::Canvas(element.clone());
        let surface = self
            .instance
            .create_surface(target)
            .map_err(|error| error.to_string())?;
        Ok(Target::Surface(surface))
    }

    /// The surface a canvas's frame is drawn in, of its size
    fn surface<'a>(&'a self, canvas: &'a Canvas) -> &'a wgpu::Surface<'static> {
        match (&canvas.target, &self.shared) {
            (Target::Surface(surface), _) => surface,
            (Target::Bitmap(_), Some(shared)) => {
                if shared.size.get() != canvas.size {
                    shared.canvas.set_width(canvas.size[0]);
                    shared.canvas.set_height(canvas.size[1]);
                    self.configure(&shared.surface, canvas.size);
                    shared.size.set(canvas.size);
                }
                &shared.surface
            }
            (Target::Bitmap(_), None) => unreachable!("a canvas of WebGL with WebGPU"),
        }
    }

    /// What egui's wgpu backend gives the map's renderer
    fn render_state(&self) -> egui_wgpu::RenderState {
        egui_wgpu::RenderState {
            adapter: self.adapter.clone(),
            instance: self.instance.clone(),
            device: self.device.clone(),
            queue: self.queue.clone(),
            target_format: self.format,
            renderer: self.renderer.clone(),
        }
    }

    fn configure(&self, surface: &wgpu::Surface<'static>, [width, height]: [u32; 2]) {
        let Some(mut config) = surface.get_default_config(&self.adapter, width, height) else {
            return;
        };
        config.format = self.format;
        surface.configure(&self.device, &config);
    }

    /// The textures egui made or changed, and those it no longer uses, of a pass drawn or not
    fn textures(&self, delta: &egui::TexturesDelta, renderer: &mut egui_wgpu::Renderer) {
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&self.device, &self.queue, *id, image);
            }
        }
    }

    /// Draws what egui gave into a canvas
    fn paint(&self, ctx: &egui::Context, canvas: &mut Canvas, output: egui::FullOutput) {
        let mut renderer = self.renderer.write();
        self.textures(&output.textures_delta, &mut renderer);
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: canvas.size,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let commands =
            renderer.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
        let frame = match self.surface(canvas).get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                // Drawn again, configured again
                canvas.size = [0, 0];
                canvas.due = true;
                None
            }
            _ => None,
        };
        if let Some(frame) = frame {
            let target = frame.texture.create_view(&Default::default());
            let attachment = wgpu::RenderPassColorAttachment {
                view: &target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            };
            let descriptor = wgpu::RenderPassDescriptor {
                label: Some("view"),
                color_attachments: &[Some(attachment)],
                ..Default::default()
            };
            let mut pass = encoder.begin_render_pass(&descriptor).forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
            drop(pass);
            self.queue
                .submit(commands.into_iter().chain([encoder.finish()]));
            self.queue.present(frame);
            // WebGL's image, into the view's canvas
            if let (Target::Bitmap(context), Some(shared)) = (&canvas.target, &self.shared) {
                if let Ok(image) = shared.canvas.transfer_to_image_bitmap() {
                    context.transfer_from_image_bitmap(&image);
                }
            }
        }
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
    }
}

/// The format the browser draws canvases in fastest: `navigator.gpu.getPreferredCanvasFormat()`
fn preferred_format() -> wgpu::TextureFormat {
    let preferred = (|| {
        let navigator = web_sys::window()?.navigator();
        let gpu = js_sys::Reflect::get(&navigator, &"gpu".into()).ok()?;
        let method = js_sys::Reflect::get(&gpu, &"getPreferredCanvasFormat".into()).ok()?;
        let method: js_sys::Function = method.dyn_into().ok()?;
        method.call0(&gpu).ok()?.as_string()
    })();
    match preferred.as_deref() {
        Some("rgba8unorm") => wgpu::TextureFormat::Rgba8Unorm,
        _ => wgpu::TextureFormat::Bgra8Unorm,
    }
}

/// What a canvas was given since its last frame
#[derive(Default)]
pub struct Input {
    pub events: Vec<Event>,
    pub modifiers: Modifiers,
}

/// A view in a canvas
pub struct Canvas {
    pub id: u32,
    pub element: HtmlCanvasElement,
    target: Target,
    viewport: ViewportId,
    pub kind: Kind,
    /// Its panel and options
    view: View,
    /// Its options as JavaScript last read them: a change of the user's raises `change`
    pub options: Value,
    /// What the wheel does over it, which the page keeps: the view knows nothing of it
    pub wheel: Wheel,
    /// Since when, and in which words, it tells how to zoom: the wheel was left to the page
    pub zoom_hint: Option<(f64, &'static str)>,
    /// In pixels, as last configured
    size: [u32; 2],
    pub input: Input,
    /// Whether some of it is on screen
    pub visible: bool,
    /// Whether it must be drawn again
    pub due: bool,
    cursor: &'static str,
    listeners: Option<Listeners>,
}

impl Canvas {
    /// What the wheel does over it, and the fingers with it
    pub fn set_wheel(&mut self, wheel: Wheel) {
        self.wheel = wheel;
        let style = self.element.style();
        let _ = style.set_property("touch-action", wheel.touch_action());
    }

    /// The viewer's id of its view
    pub fn view_id(&self) -> dronerefly_flight_views::ViewId {
        self.view.id()
    }

    /// Leaves the canvas as it was given
    fn leave(&mut self) {
        if let Some(listeners) = self.listeners.take() {
            listeners.remove(&self.element);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.leave();
    }
}

/// A viewer and its canvases
pub struct Slot {
    pub id: u32,
    pub viewer: Viewer,
    pub canvases: Vec<Canvas>,
    /// What hears its events: `(type, value)`
    pub listener: Option<js_sys::Function>,
    /// The viewport its logic runs in, before its views: the playback, the work that ended
    logic: ViewportId,
    /// Its settings, as JavaScript last set them
    pub settings: Value,
    /// Whether the keys of the playback work in its views
    pub shortcuts: bool,
}

impl Slot {
    /// Every canvas drawn on the next frame: what they all show changed
    pub fn all_due(&mut self) {
        for canvas in &mut self.canvases {
            canvas.due = true;
        }
        wake::soon();
    }

    /// Tells the viewer which views there are
    fn set_views(&mut self) {
        let views = self.canvases.iter_mut().map(|canvas| &mut canvas.view);
        self.viewer.set_views(views, MapOverlays::default());
    }

    pub fn canvas(&mut self, id: u32) -> Option<&mut Canvas> {
        self.canvases.iter_mut().find(|canvas| canvas.id == id)
    }

    /// The options of a view as they are now
    pub fn read(&self, id: u32) -> Option<Value> {
        let canvas = self.canvases.iter().find(|canvas| canvas.id == id)?;
        let choices = self.viewer.map_choices(canvas.view.id());
        Some(options::read(
            canvas.kind,
            &canvas.view,
            choices.as_ref(),
            canvas.wheel,
        ))
    }

    /// Options given over those of a view: why not, for the host. Never a `change`.
    pub fn set_options(&mut self, id: u32, given: &Value) -> Result<(), String> {
        let current = self.read(id).ok_or("this view was unmounted")?;
        let canvas = self.canvas(id).ok_or("this view was unmounted")?;
        let kind = canvas.kind;
        let checked = options::check(kind, &options::over(kind, &current, given)?)?;
        let view_id = canvas.view.id();
        canvas.set_wheel(checked.wheel());
        let choices = checked.write(kind, &mut canvas.view);
        self.set_views();
        if let Some(choices) = choices {
            self.viewer.set_map_choices(view_id, &choices);
        }
        let now = self.read(id);
        if let (Some(canvas), Some(now)) = (self.canvas(id), now) {
            canvas.options = now;
            canvas.due = true;
        }
        wake::soon();
        Ok(())
    }
}

/// An event for JavaScript, sent once the page is no longer borrowed: its listener may call the
/// viewer back
pub type Out = (js_sys::Function, &'static str, JsValue);

thread_local! {
    /// Whether the GPU was lost: told to every viewer at the next frame
    static LOST: Cell<bool> = const { Cell::new(false) };
}

pub struct Page {
    gpu: Gpu,
    pub ctx: egui::Context,
    pub slots: Vec<Slot>,
    next: u32,
    /// Whether ⌘ is the command key
    pub mac: bool,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Runs `f` with the page: none before the first viewer, nor while a frame runs
pub fn with_page<R>(f: impl FnOnce(&mut Page) -> R) -> Option<R> {
    PAGE.with(|page| page.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn has_page() -> bool {
    PAGE.with(|page| page.try_borrow().is_ok_and(|page| page.is_some()))
}

/// Starts the page with its GPU: once
pub fn start(gpu: Gpu) {
    if has_page() {
        return;
    }
    let ctx = egui::Context::default();
    let ask = |info: egui::RequestRepaintInfo| {
        let delay = info.delay.as_secs_f64() * 1000.0;
        wake::ask(info.viewport_id, delay.min(1e9));
    };
    ctx.set_request_repaint_callback(move |info| {
        if info.viewport_id != ViewportId::ROOT {
            ask(info);
        }
    });
    // What is asked out of a pass, as when a tile came, is the root's, which has no pass here: egui
    // would call back for the first alone, and wait for its pass to call back again
    ctx.set_repaint_observer(move |info| {
        if info.viewport_id == ViewportId::ROOT {
            ask(info);
        }
    });
    // The browser zooms the page
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    dronerefly_flight_views::install_map_renderer(Some(&gpu.render_state()));
    let agent = web_sys::window().and_then(|w| w.navigator().user_agent().ok());
    let mac = agent.is_some_and(|agent| agent.contains("Mac"));
    let page = Page {
        gpu,
        ctx,
        slots: Vec::new(),
        next: 1,
        mac,
    };
    PAGE.with(|cell| *cell.borrow_mut() = Some(page));
    wake::install(frame);
}

impl Page {
    /// What the views are drawn with
    pub fn backend(&self) -> Backend {
        self.gpu.backend()
    }

    fn next_id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    pub fn add(&mut self, viewer: Viewer, settings: Value, shortcuts: bool) -> u32 {
        let id = self.next_id();
        self.slots.push(Slot {
            id,
            viewer,
            canvases: Vec::new(),
            listener: None,
            logic: ViewportId::from_hash_of(("viewer", id)),
            settings,
            shortcuts,
        });
        id
    }

    pub fn slot(&mut self, id: u32) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|slot| slot.id == id)
    }

    pub fn canvas(&mut self, viewer: u32, id: u32) -> Option<&mut Canvas> {
        self.slot(viewer)?.canvas(id)
    }

    /// Draws a view in a canvas from the next frame on, with these options over its defaults
    pub fn mount(
        &mut self,
        viewer: u32,
        element: HtmlCanvasElement,
        kind: Kind,
        given: &Value,
    ) -> Result<u32, String> {
        if self
            .slots
            .iter()
            .flat_map(|s| &s.canvases)
            .any(|c| c.element == element)
        {
            return Err("this canvas already shows a view".into());
        }
        let checked = options::check(kind, &options::over(kind, &kind.defaults(), given)?)?;
        let wheel = checked.wheel();
        let mut view = View::new(checked.pane(kind));
        let choices = checked.write(kind, &mut view);
        let id = self.next_id();
        let target = self.gpu.target(&element)?;
        let listeners = Listeners::new(&element, viewer, id).map_err(|e| format!("{e:?}"))?;
        let slot = self.slot(viewer).ok_or("this viewer was destroyed")?;
        let view_id = view.id();
        slot.canvases.push(Canvas {
            id,
            element,
            target,
            viewport: ViewportId::from_hash_of(("view", id)),
            kind,
            view,
            options: Value::Null,
            wheel,
            zoom_hint: None,
            size: [0, 0],
            input: Input::default(),
            visible: true,
            due: true,
            cursor: "default",
            listeners: Some(listeners),
        });
        slot.set_views();
        if let Some(choices) = choices {
            slot.viewer.set_map_choices(view_id, &choices);
        }
        let now = slot.read(id).unwrap_or_default();
        if let Some(canvas) = slot.canvas(id) {
            canvas.set_wheel(wheel);
            canvas.options = now;
        }
        wake::soon();
        Ok(id)
    }

    pub fn unmount(&mut self, viewer: u32, id: u32) {
        let Some(slot) = self.slot(viewer) else {
            return;
        };
        slot.canvases.retain(|canvas| canvas.id != id);
        slot.set_views();
    }

    /// Whether egui knows the viewport as one of a canvas or of a viewer's logic
    fn knows(&self, viewport: ViewportId) -> bool {
        let views = self.slots.iter().flat_map(|slot| &slot.canvases);
        self.slots.iter().any(|slot| slot.logic == viewport)
            || views.into_iter().any(|canvas| canvas.viewport == viewport)
    }

    /// A frame: each viewer's logic, then its views that must be drawn and are on screen
    fn frame(&mut self, now: f64, due: &[ViewportId], out: &mut Vec<Out>) {
        // A repaint asked out of a pass: a tile came, work ended
        let everything = due.iter().any(|viewport| !self.knows(*viewport));
        let time = Some(now / 1000.0);
        let system_theme = Some(system_theme());
        let lost = LOST.replace(false);
        let Page {
            gpu, ctx, slots, ..
        } = self;
        for slot in slots {
            if let (true, Some(listener)) = (lost, &slot.listener) {
                let error = js_error("gpu_lost", "the GPU was lost: reload the page");
                out.push((listener.clone(), "error", error));
            }
            let input = RawInput {
                viewport_id: slot.logic,
                viewports: std::iter::once((slot.logic, ViewportInfo::default())).collect(),
                time,
                system_theme,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1.0, 1.0))),
                // As the canvases': egui clears the glyphs of its fonts when a pass's text
                // options differ from the last one's, so each frame would draw them all again
                max_texture_side: Some(gpu.max_side as usize),
                ..Default::default()
            };
            let viewer = &mut slot.viewer;
            let output = ctx.run_ui(input, |ui| {
                viewer.begin_frame(ui.ctx());
                viewer.logic(ui.ctx());
            });
            {
                let mut renderer = gpu.renderer.write();
                gpu.textures(&output.textures_delta, &mut renderer);
                for id in &output.textures_delta.free {
                    renderer.free_texture(id);
                }
            }
            let events = slot.viewer.events();
            if everything || !events.is_empty() {
                slot.canvases
                    .iter_mut()
                    .for_each(|canvas| canvas.due = true);
            }
            emit(slot, events, out);
            for canvas in &mut slot.canvases {
                canvas.due |= due.contains(&canvas.viewport) || !canvas.input.events.is_empty();
                if canvas.due && canvas.visible {
                    canvas.due = false;
                    let shortcuts = slot.shortcuts;
                    draw(
                        gpu,
                        ctx,
                        &mut slot.viewer,
                        canvas,
                        time,
                        system_theme,
                        shortcuts,
                    );
                }
            }
            slot.viewer.end_views();
            changes(slot, out);
            let events = slot.viewer.events();
            if !events.is_empty() {
                slot.all_due();
            }
            emit(slot, events, out);
        }
    }
}

/// Milliseconds the hint of the zoom is shown, the last of them fading
const HINT_SHOWN: f64 = 1500.0;
const HINT_FADE: f64 = 300.0;

/// How much the view darkens under the hint of the zoom, from 0 to 1
const HINT_DIM: f32 = 0.45;

/// How to zoom, over the middle of the view darkened a little: as pages that embed a map tell it
fn zoom_hint(ui: &egui::Ui, rect: Rect, text: &str, opacity: f32) {
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("zoom_hint"));
    let painter = ui.painter().clone().with_layer_id(layer);
    painter.rect_filled(
        rect,
        0.0,
        egui::Color32::from_black_alpha((255.0 * HINT_DIM * opacity) as u8),
    );
    let color = theme::ink().gamma_multiply(opacity);
    let galley = painter.layout_no_wrap(text.to_owned(), theme::body(14.0), color);
    let plate = Rect::from_center_size(rect.center(), galley.size() + egui::vec2(28.0, 16.0));
    let radius = egui::CornerRadius::same(theme::PANEL_RADIUS);
    painter.rect_filled(plate, radius, theme::panel().gamma_multiply(0.92 * opacity));
    painter.galley(plate.center() - galley.size() / 2.0, galley, color);
}

/// Draws a view in its canvas
fn draw(
    gpu: &Gpu,
    ctx: &egui::Context,
    viewer: &mut Viewer,
    canvas: &mut Canvas,
    time: Option<f64>,
    system_theme: Option<Theme>,
    shortcuts: bool,
) {
    let (width, height) = (
        canvas.element.client_width(),
        canvas.element.client_height(),
    );
    if width <= 0 || height <= 0 {
        return;
    }
    let density = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()) as f32;
    let pixels = |points: i32| ((points as f32 * density).round() as u32).clamp(1, gpu.max_side);
    let size = [pixels(width), pixels(height)];
    if size != canvas.size {
        canvas.element.set_width(size[0]);
        canvas.element.set_height(size[1]);
        canvas.size = size;
        if let Target::Surface(surface) = &canvas.target {
            gpu.configure(surface, size);
        }
    }
    // From the page rather than its events: a canvas focused by a click is while it handles it
    let document = web_sys::window().and_then(|w| w.document());
    let active = document.and_then(|d| d.active_element());
    let focused = active.is_some_and(|element| &element == canvas.element.as_ref());
    let info = ViewportInfo {
        native_pixels_per_point: Some(density),
        focused: Some(focused),
        ..Default::default()
    };
    let input = RawInput {
        viewport_id: canvas.viewport,
        viewports: std::iter::once((canvas.viewport, info)).collect(),
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(width as f32, height as f32),
        )),
        max_texture_side: Some(gpu.max_side as usize),
        time,
        predicted_dt: 1.0 / 60.0,
        events: std::mem::take(&mut canvas.input.events),
        focused,
        system_theme,
        ..Default::default()
    };
    // How to zoom, a while after the wheel was left to the page, then fading
    let hint = canvas.zoom_hint.and_then(|(since, text)| {
        let shown = (HINT_SHOWN - (wake::now() - since)) / HINT_FADE;
        (shown > 0.0).then_some((text, shown.min(1.0) as f32))
    });
    if hint.is_some() {
        wake::ask(canvas.viewport, 1000.0 / 30.0);
    } else {
        canvas.zoom_hint = None;
    }
    let (id, view) = (canvas.id, &mut canvas.view);
    let output = ctx.run_ui(input, |ui| {
        viewer.begin_frame(ui.ctx());
        if focused && shortcuts {
            viewer.shortcuts(ui.ctx());
        }
        let rect = ui.max_rect();
        // Ids apart from the other views', which share egui's memory
        ui.push_id(id, |ui| {
            ui.painter().rect_filled(rect, 0.0, theme::bg());
            viewer.show(ui, view);
        });
        if let Some((text, opacity)) = hint {
            zoom_hint(ui, rect, text, opacity);
        }
    });
    let cursor = input::cursor(output.platform_output.cursor_icon);
    if cursor != canvas.cursor {
        canvas.cursor = cursor;
        let _ = canvas.element.style().set_property("cursor", cursor);
    }
    for command in &output.platform_output.commands {
        run(command);
    }
    gpu.paint(ctx, canvas, output);
}

/// What egui asks of the browser
fn run(command: &egui::OutputCommand) {
    let Some(window) = web_sys::window() else {
        return;
    };
    match command {
        egui::OutputCommand::CopyText(text) => {
            let _ = window.navigator().clipboard().write_text(text);
        }
        egui::OutputCommand::OpenUrl(open) => {
            let _ = window.open_with_url_and_target(&open.url, "_blank");
        }
        _ => {}
    }
}

/// The theme of the system, which "system" follows
fn system_theme() -> Theme {
    let dark = web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .is_some_and(|query| query.matches());
    if dark {
        Theme::Dark
    } else {
        Theme::Light
    }
}

/// An error with its code, as the API's
pub fn js_error(code: &str, message: &str) -> JsValue {
    let error = js_sys::Error::new(message);
    let _ = js_sys::Reflect::set(&error, &"code".into(), &code.into());
    error.into()
}

/// The options the user changed in the views: `change`, with the view's id and its options
fn changes(slot: &mut Slot, out: &mut Vec<Out>) {
    let ids: Vec<u32> = slot.canvases.iter().map(|canvas| canvas.id).collect();
    for id in ids {
        let Some(now) = slot.read(id) else { continue };
        let Some(canvas) = slot.canvas(id) else {
            continue;
        };
        if canvas.options == now {
            continue;
        }
        canvas.options = now.clone();
        if let Some(listener) = &slot.listener {
            let value = js_sys::Array::of2(&id.into(), &to_js(&now));
            out.push((listener.clone(), "change", value.into()));
        }
    }
}

/// JSON as JavaScript's objects, its maps as objects
pub fn to_js(value: &impl serde::Serialize) -> JsValue {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    value.serialize(&serializer).unwrap_or(JsValue::NULL)
}

/// The viewer's events, as JavaScript hears them
fn emit(slot: &Slot, events: Vec<ViewerEvent>, out: &mut Vec<Out>) {
    let Some(listener) = &slot.listener else {
        return;
    };
    for event in events {
        let (name, value): (&'static str, JsValue) = match event {
            ViewerEvent::FlightLoaded => ("opened", JsValue::NULL),
            ViewerEvent::FlightClosed => ("closed", JsValue::NULL),
            ViewerEvent::PlayheadChanged { t } => ("time", t.into()),
            ViewerEvent::PlayingChanged { playing } => ("playing", playing.into()),
            ViewerEvent::SpeedChanged { speed } => ("speed", speed.into()),
            ViewerEvent::SelectionChanged { selection } => (
                "selection",
                selection.map_or(JsValue::NULL, |range| {
                    js_sys::Array::of2(&range.start.into(), &range.end.into()).into()
                }),
            ),
            ViewerEvent::ChannelsChanged => ("updated", JsValue::NULL),
            ViewerEvent::Notified { message, .. } => ("message", message.into()),
            ViewerEvent::ExportRequested { channels, rows } => (
                "exportRequested",
                serde_wasm_bindgen::to_value(
                    &serde_json::json!({ "channels": channels, "rows": rows }),
                )
                .unwrap_or(JsValue::NULL),
            ),
            _ => continue,
        };
        out.push((listener.clone(), name, value));
    }
}

/// A frame of the page, asked by [`wake`]
fn frame() {
    let now = wake::now();
    let due = wake::due(now);
    let mut out = Vec::new();
    with_page(|page| page.frame(now, &due, &mut out));
    for (listener, name, value) in out {
        let _ = listener.call2(&JsValue::NULL, &name.into(), &value);
    }
    wake::plan();
}
