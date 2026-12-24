//! The renderer's pipelines, made once per device.

use std::collections::HashMap;

use super::gpu::{heights_group, image_group, upload_heights, upload_image, COLOR, DEPTH, SAMPLES};
use super::Renderer;
use dronerefly_map::buildings::{BuildingVertex, ShadeVertex};
use dronerefly_map::labels::NameVertex;
use dronerefly_map::land::GridVertex;
use dronerefly_map::line::{CurtainVertex, LineVertex};
use dronerefly_map::mesh::SolidVertex;
use dronerefly_map::stars::StarInstance;
use dronerefly_map::trees::{Tree, TreeVertex};

impl Renderer {
    /// The pipelines for frames of `target` format, the host's
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, target: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dronerefly-map"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dronerefly-map uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dronerefly-map image"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let heights_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dronerefly-map elevation"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let cast_layout = super::cast::layout(device);
        let terrain_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dronerefly-map terrain"),
            bind_group_layouts: &[
                Some(&uniform_layout),
                Some(&image_layout),
                Some(&heights_layout),
                Some(&cast_layout),
            ],
            immediate_size: 0,
        });
        let building_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dronerefly-map buildings"),
            bind_group_layouts: &[Some(&uniform_layout), None, None, Some(&cast_layout)],
            immediate_size: 0,
        });
        let caster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dronerefly-map shadows"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&uniform_layout)],
            immediate_size: 0,
        });
        let solid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dronerefly-map solid"),
            bind_group_layouts: &[Some(&uniform_layout)],
            immediate_size: 0,
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dronerefly-map copy"),
            bind_group_layouts: &[None, Some(&image_layout)],
            immediate_size: 0,
        });

        let attributes = |formats: &[wgpu::VertexFormat]| -> Vec<wgpu::VertexAttribute> {
            let mut offset = 0;
            formats
                .iter()
                .enumerate()
                .map(|(location, &format)| {
                    let attribute = wgpu::VertexAttribute {
                        format,
                        offset,
                        shader_location: location as u32,
                    };
                    offset += format.size();
                    attribute
                })
                .collect()
        };
        use wgpu::VertexFormat::{Float32, Float32x2, Float32x3, Float32x4, Unorm8x4};
        let terrain_attributes = attributes(&[Float32x4]);
        let solid_attributes = attributes(&[Float32x3, Float32x3, Unorm8x4]);
        let building_attributes = attributes(&[Float32x3, Float32x3, Unorm8x4, Float32, Float32x4]);
        let curtain_attributes = attributes(&[Float32x3, Unorm8x4, Float32]);
        let shade_attributes = attributes(&[Float32x3, Float32]);
        let line_attributes = attributes(&[
            Float32x3, Float32x3, Float32x2, Unorm8x4, Float32, Float32x2,
        ]);
        // An instance, after the vertex's three: its model's columns and its opacity
        let instance_attributes: Vec<wgpu::VertexAttribute> =
            attributes(&[Float32x4, Float32x4, Float32x4, Float32x4, Float32])
                .into_iter()
                .map(|a| wgpu::VertexAttribute {
                    shader_location: a.shader_location + 3,
                    ..a
                })
                .collect();

        let premultiplied = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        struct Spec<'a> {
            layout: &'a wgpu::PipelineLayout,
            vertex: &'a str,
            fragment: &'a str,
            attributes: &'a [wgpu::VertexAttribute],
            stride: u64,
            blend: Option<wgpu::BlendState>,
            depth_write: bool,
            cull: Option<wgpu::Face>,
            /// Draws where it is nearer than what is there, or with `Greater`, where it is hidden
            compare: wgpu::CompareFunction,
            /// What it writes of the color: nothing for a pass that writes the depth only
            write: wgpu::ColorWrites,
            /// The attributes of each instance, and their stride
            instance: Option<(&'a [wgpu::VertexAttribute], u64)>,
        }
        let pipeline = |spec: Spec| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("dronerefly-map"),
                layout: Some(spec.layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(spec.vertex),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: spec.stride,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: spec.attributes,
                        }),
                        spec.instance
                            .map(|(attributes, stride)| wgpu::VertexBufferLayout {
                                array_stride: stride,
                                step_mode: wgpu::VertexStepMode::Instance,
                                attributes,
                            }),
                    ][..if spec.instance.is_some() { 2 } else { 1 }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(spec.fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR,
                        blend: spec.blend,
                        write_mask: spec.write,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: spec.cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(spec.depth_write),
                    depth_compare: Some(spec.compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        // The tiles drawn whole, then those drawn in part, which leave pixels out
        let terrain = ["fs_terrain_whole", "fs_terrain"].map(|fragment| {
            pipeline(Spec {
                layout: &terrain_layout,
                vertex: "vs_terrain",
                fragment,
                attributes: &terrain_attributes,
                stride: std::mem::size_of::<GridVertex>() as u64,
                blend: None,
                depth_write: true,
                cull: None,
                compare: wgpu::CompareFunction::LessEqual,
                write: wgpu::ColorWrites::ALL,
                instance: None,
            })
        });
        let solid = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_solid",
            fragment: "fs_solid",
            attributes: &solid_attributes,
            stride: std::mem::size_of::<SolidVertex>() as u64,
            blend: Some(premultiplied),
            depth_write: true,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: None,
        });
        // Sinking onto the ground with its line, as the buildings rise from theirs
        let curtain = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_curtain",
            fragment: "fs_curtain",
            attributes: &curtain_attributes,
            stride: std::mem::size_of::<CurtainVertex>() as u64,
            blend: Some(premultiplied),
            depth_write: false,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: None,
        });
        // A line's segments: those drawn whole, then those that leave pixels out, dashed or
        // clear
        let lines = |depth_write: bool, compare: wgpu::CompareFunction| {
            ["fs_line_solid", "fs_line"].map(|fragment| {
                pipeline(Spec {
                    layout: &solid_layout,
                    vertex: "vs_line",
                    fragment,
                    attributes: &line_attributes,
                    stride: std::mem::size_of::<LineVertex>() as u64,
                    blend: Some(premultiplied),
                    depth_write,
                    cull: None,
                    compare,
                    write: wgpu::ColorWrites::ALL,
                    instance: None,
                })
            })
        };
        let casing = lines(false, wgpu::CompareFunction::LessEqual);
        let line = lines(true, wgpu::CompareFunction::LessEqual);
        // A tree of the shape's vertices, each of its instances after them
        let tree_attributes = attributes(&[Float32x3, Float32x3, Float32]);
        let tree_instance: Vec<wgpu::VertexAttribute> =
            attributes(&[Float32x3, Float32x4, Unorm8x4, Float32])
                .into_iter()
                .map(|a| wgpu::VertexAttribute {
                    shader_location: a.shader_location + 3,
                    ..a
                })
                .collect();
        let tree_stride = std::mem::size_of::<Tree>() as u64;
        // Both sides of the walls: a part raised above the ground has no floor to hold the light
        let casters = |vertex: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("dronerefly-map shadows"),
                layout: Some(&caster_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: None,
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let caster = casters(
            "vs_caster",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<BuildingVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &building_attributes,
            })],
        );
        let tree_caster = casters(
            "vs_tree_caster",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TreeVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &tree_attributes,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: tree_stride,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &tree_instance,
                }),
            ],
        );
        let trees = pipeline(Spec {
            layout: &building_layout,
            vertex: "vs_tree",
            fragment: "fs_tree",
            attributes: &tree_attributes,
            stride: std::mem::size_of::<TreeVertex>() as u64,
            blend: None,
            depth_write: true,
            cull: Some(wgpu::Face::Back),
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: Some((&tree_instance, tree_stride)),
        });
        let buildings = pipeline(Spec {
            layout: &building_layout,
            vertex: "vs_building",
            fragment: "fs_building",
            attributes: &building_attributes,
            stride: std::mem::size_of::<BuildingVertex>() as u64,
            blend: None,
            depth_write: true,
            cull: Some(wgpu::Face::Back),
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: None,
        });
        // The least of the light left by the strips over a pixel, in the image's alpha
        let least = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Min,
        };
        let shade = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_shade",
            fragment: "fs_shade",
            attributes: &shade_attributes,
            stride: std::mem::size_of::<ShadeVertex>() as u64,
            blend: Some(wgpu::BlendState {
                color: least,
                alpha: least,
            }),
            depth_write: false,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALPHA,
            instance: None,
        });
        // A line where something hides it, faintly
        let hidden = lines(false, wgpu::CompareFunction::Greater);
        let ghost_depth = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_solid",
            fragment: "fs_ghost",
            attributes: &solid_attributes,
            stride: std::mem::size_of::<SolidVertex>() as u64,
            blend: None,
            depth_write: true,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::empty(),
            instance: None,
        });
        let ghost = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_solid",
            fragment: "fs_ghost",
            attributes: &solid_attributes,
            stride: std::mem::size_of::<SolidVertex>() as u64,
            blend: Some(premultiplied),
            depth_write: false,
            cull: None,
            compare: wgpu::CompareFunction::Equal,
            write: wgpu::ColorWrites::ALL,
            instance: None,
        });
        let tinted = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_solid",
            fragment: "fs_tint",
            attributes: &solid_attributes,
            stride: std::mem::size_of::<SolidVertex>() as u64,
            blend: Some(premultiplied),
            depth_write: false,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: None,
        });
        // The models that are one among many, translucent: not hidden by each other
        let instanced = pipeline(Spec {
            layout: &solid_layout,
            vertex: "vs_instance",
            fragment: "fs_solid",
            attributes: &solid_attributes,
            stride: std::mem::size_of::<SolidVertex>() as u64,
            blend: Some(premultiplied),
            depth_write: false,
            cull: None,
            compare: wgpu::CompareFunction::LessEqual,
            write: wgpu::ColorWrites::ALL,
            instance: Some((
                &instance_attributes,
                std::mem::size_of::<super::Instance>() as u64,
            )),
        });
        // One triangle over the view, behind everything, drawn after the land where nothing
        // is yet: it leaves the depth as it is
        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map sky"),
            layout: Some(&solid_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // The land darkened by what its alpha holds, opaque again; only where there is some:
        // where nothing is drawn yet, the background keeps its own alpha
        let shaded = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map sky"),
            layout: Some(&solid_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shaded"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::DstAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        // A square per star, behind everything as the sky and after it: its light added to the
        // sky's, where the land leaves it
        let star_attributes = attributes(&[Float32x4, Float32, Unorm8x4]);
        let added = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let stars = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map stars"),
            layout: Some(&solid_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_star"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<StarInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &star_attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_star"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend: Some(wgpu::BlendState {
                        color: added,
                        alpha: added,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        // A square per symbol, of its size on the screen, over everything: no depth hides it
        let symbol_attributes = attributes(&[Float32x4, Unorm8x4, Unorm8x4, Float32]);
        let symbols = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map symbols"),
            layout: Some(&solid_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_symbol"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<super::SymbolInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &symbol_attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_symbol"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend: Some(premultiplied),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLES,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map copy"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if target.is_srgb() {
                    "fs_blit_linear"
                } else {
                    "fs_blit_gamma"
                }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        // Over what is there, both in sRGB with their alpha in their colors
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let name_attributes = attributes(&[Float32x2, Float32x2, Unorm8x4]);
        let names = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dronerefly-map names"),
            layout: Some(&blit_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_name"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<NameVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &name_attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if target.is_srgb() {
                    "fs_name_linear"
                } else {
                    "fs_name_gamma"
                }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target,
                    blend: Some(over),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dronerefly-map"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let max_size = device.limits().max_texture_dimension_2d;
        let white = upload_image(device, queue, &[(1, 1, &[255; 4])]);
        let blank = image_group(device, &image_layout, &sampler, &white);
        let sea_level = heights_group(
            device,
            &heights_layout,
            &upload_heights(device, queue, 1, &[0.0]),
        );
        let uncast = super::cast::none(device, &cast_layout);
        let map = super::map::MapPainter::new(device, &shader, &blit_layout);
        Renderer {
            terrain,
            solid,
            curtain,
            casing,
            line,
            buildings,
            caster,
            tree_caster,
            trees,
            tree_shapes: super::trees::Shapes::new(device),
            shade,
            shaded,
            hidden,
            ghost_depth,
            ghost,
            tinted,
            instanced,
            symbols,
            blit,
            names,
            sky,
            stars,
            star_instances: Default::default(),
            uniform_layout,
            image_layout,
            heights_layout,
            cast_layout,
            uncast,
            sea_level,
            sampler,
            blank,
            max_size,
            map,
            views: HashMap::new(),
        }
    }
}
