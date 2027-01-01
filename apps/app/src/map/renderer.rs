//! The map drawn with wgpu in a GPU view of NSH, on its render thread where there is one.

use std::sync::{Arc, Mutex};

use dronerefly_map::Frame;
use dronerefly_map::labels::Names;
use dronerefly_map_wgpu::Renderer;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker, wgpu};

/// The last frame of the map, from the engine's thread to the one that draws
#[derive(Default)]
pub struct Shown(Mutex<Last>);

#[derive(Default)]
struct Last {
    frame: Option<(Frame, Option<Names>)>,
    waker: Option<GpuWaker>,
}

impl Shown {
    pub fn show(&self, frame: Frame, names: Option<Names>) {
        let mut last = self.0.lock().unwrap();
        last.frame = Some((frame, names));
        if let Some(waker) = &last.waker {
            waker.wake();
        }
    }
}

pub struct MapRenderer {
    shown: Arc<Shown>,
    /// Made for the format of the view
    renderer: Option<(wgpu::TextureFormat, Renderer)>,
}

impl MapRenderer {
    pub fn new(shown: Arc<Shown>) -> Self {
        MapRenderer {
            shown,
            renderer: None,
        }
    }
}

impl GpuRenderer for MapRenderer {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.shown.0.lock().unwrap().waker = Some(cx.waker());
    }

    fn render(&mut self, out: &mut GpuFrame<'_>) {
        let last = self.shown.0.lock().unwrap().frame.clone();
        let Some((mut frame, names)) = last else {
            return;
        };
        // The view may have been resized since the frame was made
        frame.size = [out.width(), out.height()];
        let (device, queue) = (out.device().clone(), out.queue().clone());
        let (format, target) = (out.format(), out.target().clone());
        let renderer = match &mut self.renderer {
            Some((made_for, renderer)) if *made_for == format => renderer,
            made => {
                &mut made
                    .insert((format, Renderer::new(&device, &queue, format)))
                    .1
            }
        };
        let encoder = out.encoder();
        renderer.show(&device, &queue, encoder, &target, &frame, names.as_ref());
    }
}
