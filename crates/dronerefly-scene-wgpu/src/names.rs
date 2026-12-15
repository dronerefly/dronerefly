//! The names of the map on the GPU: the triangles of their letters, new at each frame, and
//! the image of their glyphs, put there again only when it changed. They are drawn over the
//! image of their view, in the host's frame: a name that fades doesn't draw the scene again.

use super::Renderer;
use dronerefly_scene::labels::Names;

/// The image of the glyphs: their colors as written, in sRGB, not turned to linear light
const GLYPHS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The fewest bytes a buffer of the names is made for
const SMALLEST: u64 = 4096;

/// The names of a view on the GPU
#[derive(Default)]
pub(super) struct NamesGpu {
    /// The image of the glyphs there, by its key
    atlas: Option<((u64, u64), wgpu::BindGroup)>,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    /// The indices to draw, and the bytes of the vertices and of the indices they take
    count: u32,
    bytes: (u64, u64),
}

impl Renderer {
    /// Puts the names of a view of this frame on the GPU, to be drawn by
    /// [`Renderer::paint_names`]: after [`Renderer::prepare`], which makes the view
    pub fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: u64, names: &Names) {
        // Taken out of the renderer while it is used with it
        let Some(mut view) = self.views.remove(&id) else {
            return;
        };
        let gpu = &mut view.names;
        let (vertices, indices): (&[u8], &[u8]) = (
            bytemuck::cast_slice(&names.vertices),
            bytemuck::cast_slice(&names.indices),
        );
        gpu.count = names.indices.len() as u32;
        gpu.bytes = (vertices.len() as u64, indices.len() as u64);
        if gpu.count > 0 {
            store(
                device,
                queue,
                &mut gpu.vertices,
                vertices,
                wgpu::BufferUsages::VERTEX,
            );
            store(
                device,
                queue,
                &mut gpu.indices,
                indices,
                wgpu::BufferUsages::INDEX,
            );
            let atlas = &names.atlas;
            let there = gpu.atlas.as_ref().is_some_and(|(key, _)| *key == atlas.key);
            if !there && atlas.size[0] > 0 && atlas.size[1] > 0 {
                let image = upload_glyphs(device, queue, atlas.size, &atlas.pixels);
                gpu.atlas = Some((atlas.key, self.image_group(device, &image)));
            }
        }
        self.views.insert(id, view);
    }

    /// Draws the names of a view over its image in the host's frame, in the viewport the host
    /// set: after [`Renderer::paint`]
    pub fn paint_names(&self, pass: &mut wgpu::RenderPass<'_>, id: u64) {
        let Some(names) = self.views.get(&id).map(|view| &view.names) else {
            return;
        };
        let (Some((_, atlas)), Some(vertices), Some(indices), true) = (
            &names.atlas,
            &names.vertices,
            &names.indices,
            names.count > 0,
        ) else {
            return;
        };
        pass.set_pipeline(&self.names);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..names.bytes.0));
        pass.set_index_buffer(indices.slice(..names.bytes.1), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..names.count, 0, 0..1);
    }
}

/// Writes bytes into a buffer kept from a frame to the next, made again only to hold more
fn store(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut Option<wgpu::Buffer>,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) {
    let needed = bytes.len() as u64;
    let buffer = match buffer {
        Some(buffer) if buffer.size() >= needed => buffer,
        _ => buffer.insert(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dronerefly-scene names"),
            size: needed.next_power_of_two().max(SMALLEST),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })),
    };
    queue.write_buffer(buffer, 0, bytes);
}

fn upload_glyphs(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    pixels: &[u8],
) -> wgpu::TextureView {
    let extent = wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dronerefly-scene glyphs"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: GLYPHS,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size[0]),
            rows_per_image: Some(size[1]),
        },
        extent,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
