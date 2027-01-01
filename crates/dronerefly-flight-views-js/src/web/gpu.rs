//! The GPU, which draws the maps: each in one canvas off the page, whose image then goes into the
//! view's own, under what lies over the map.

use std::cell::Cell;

use dronerefly_flight_drawing::map::scene::Drawing;
use dronerefly_map_wgpu::Renderer;
use web_sys::OffscreenCanvas;

use super::wake;
use crate::settings::Backend;

thread_local! {
    /// Whether the GPU was lost: told to every viewer at the next frame
    static LOST: Cell<bool> = const { Cell::new(false) };
}

/// Whether the GPU was lost since the last time
pub fn was_lost() -> bool {
    LOST.replace(false)
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    canvas: OffscreenCanvas,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    pub backend: Backend,
    /// The largest side of a canvas, in pixels
    pub most: u32,
    frames: u64,
}

impl Gpu {
    /// The device of the backend asked, else of the other, or why there is none: WebGPU first
    /// when none is asked
    pub async fn new(asked: Option<Backend>) -> Result<Gpu, String> {
        let first = asked.unwrap_or(Backend::WebGpu);
        let why = match Gpu::open(first).await {
            Ok(gpu) => return Ok(gpu),
            Err(why) => why,
        };
        let other = match first {
            Backend::WebGpu => Backend::WebGl,
            Backend::WebGl => Backend::WebGpu,
        };
        let (first, name) = (first.name(), other.name());
        if asked.is_some() {
            let warning = format!("no {first} ({why}): drawn with {name}");
            web_sys::console::warn_1(&warning.into());
        }
        let opened = Gpu::open(other).await;
        opened.map_err(|other_why| format!("no {first} ({why}) nor {name} ({other_why})"))
    }

    async fn open(backend: Backend) -> Result<Gpu, String> {
        let backends = match backend {
            Backend::WebGpu if !wgpu::util::is_browser_webgpu_supported().await => {
                return Err("the browser has no navigator.gpu".into());
            }
            Backend::WebGpu => wgpu::Backends::BROWSER_WEBGPU,
            Backend::WebGl => wgpu::Backends::GL,
        };
        let why = |error: &dyn std::fmt::Display| error.to_string();
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let canvas = OffscreenCanvas::new(1, 1).map_err(|e| format!("{e:?}"))?;
        let target = wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone());
        let surface = instance.create_surface(target).map_err(|e| why(&e))?;
        let options = wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        };
        let adapter = instance.request_adapter(&options).await;
        let adapter = adapter.map_err(|e| why(&e))?;
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("dronerefly"),
            required_limits: adapter.limits(),
            ..Default::default()
        };
        let (device, queue) = adapter
            .request_device(&descriptor)
            .await
            .map_err(|e| why(&e))?;
        device.set_device_lost_callback(|_, _| {
            LOST.set(true);
            wake::soon();
        });
        let config = surface.get_default_config(&adapter, 1, 1);
        let mut config = config.ok_or("no format to draw in")?;
        // The colors are written as they are: a format that doesn't make them linear
        let formats = surface.get_capabilities(&adapter).formats;
        if let Some(format) = formats.into_iter().find(|format| !format.is_srgb()) {
            config.format = format;
        }
        Ok(Gpu {
            renderer: Renderer::new(&device, &queue, config.format),
            most: device.limits().max_texture_dimension_2d,
            device,
            queue,
            canvas,
            surface,
            config,
            backend,
            frames: 0,
        })
    }

    /// Starts a frame of the page: the maps not drawn for a while are freed
    pub fn begin(&mut self) {
        self.frames += 1;
    }

    /// The image of a map's frame, to be taken at once; none while the GPU has no room for it
    pub fn draw(&mut self, id: u32, drawing: &Drawing) -> Option<&OffscreenCanvas> {
        let [width, height] = drawing.frame.size;
        if [self.config.width, self.config.height] != [width, height] {
            self.canvas.set_width(width);
            self.canvas.set_height(height);
            (self.config.width, self.config.height) = (width, height);
            self.surface.configure(&self.device, &self.config);
        }
        let image = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(image)
            | wgpu::CurrentSurfaceTexture::Suboptimal(image) => image,
            _ => {
                // Configured again by the next one
                self.config.width = 0;
                return None;
            }
        };
        let target = image.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let (device, queue, id) = (&self.device, &self.queue, u64::from(id));
        let renderer = &mut self.renderer;
        renderer.prepare(device, queue, &mut encoder, id, self.frames, &drawing.frame);
        if let Some(names) = &drawing.names {
            renderer.write(device, queue, id, names);
        }
        let attachment = wgpu::RenderPassColorAttachment {
            view: &target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("map"),
            color_attachments: &[Some(attachment)],
            ..Default::default()
        });
        renderer.paint(&mut pass, id);
        if drawing.names.is_some() {
            renderer.paint_names(&mut pass, id);
        }
        drop(pass);
        queue.submit([encoder.finish()]);
        queue.present(image);
        Some(&self.canvas)
    }
}
