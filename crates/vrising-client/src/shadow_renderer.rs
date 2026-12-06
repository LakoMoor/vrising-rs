//! 2-pass `wgpu` renderer with 2048×2048 PCF Directional Shadow Map, Blinn-Phong specular,
//! gothic atmospheric fog driven by `DayNightCycle`, and 2D HUD overlay pass.

use anyhow::{Context, Result};
use rrising_math::{float3, float4, float4x4};
use rrising_render::{overlay::OverlayDraw, DrawCall, Instance, Vertex, DEPTH_FORMAT};
use wgpu::util::DeviceExt;

const SHADOW_MAP_SIZE: u32 = 2048;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadowFrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub light_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub light_dir: [f32; 4],
    pub ambient: [f32; 4],
    pub fog_color: [f32; 4],
    pub point_light_pos: [[f32; 4]; 4],
    pub point_light_color: [[f32; 4]; 4],
}

/// Build an orthographic light-space matrix centered around `focus` looking along `-light_dir`.
pub fn build_light_view_proj(
    focus: [f32; 3],
    light_dir: [f32; 4],
    half_extent: f32,
) -> [[f32; 4]; 4] {
    let len =
        (light_dir[0] * light_dir[0] + light_dir[1] * light_dir[1] + light_dir[2] * light_dir[2])
            .sqrt()
            .max(1e-4);
    let lx = light_dir[0] / len;
    let ly = light_dir[1] / len;
    let lz = light_dir[2] / len;
    let dist = half_extent * 2.2;
    let eye = float3::new(
        focus[0] + lx * dist,
        focus[1] + ly * dist,
        focus[2] + lz * dist,
    );
    let target = float3::new(focus[0], focus[1], focus[2]);
    let up = if ly.abs() > 0.95 {
        float3::new(0.0, 0.0, 1.0)
    } else {
        float3::new(0.0, 1.0, 0.0)
    };
    let c2w = float4x4::look_at(eye, target, up);
    let view = float4x4::scale(float3::new(1.0, 1.0, -1.0)) * c2w.inverse();

    // Right-handed ortho mapping [-half_extent, +half_extent] x [-half_extent, +half_extent],
    // z in [-near, -far] -> wgpu [0, 1].
    let r = half_extent;
    let near = 1.0f32;
    let far = dist * 2.4;
    let ortho = float4x4::new(
        float4::new(1.0 / r, 0.0, 0.0, 0.0),
        float4::new(0.0, 1.0 / r, 0.0, 0.0),
        float4::new(0.0, 0.0, -1.0 / (far - near), 0.0),
        float4::new(0.0, 0.0, -near / (far - near), 1.0),
    );
    let vp = ortho * view;
    [
        [vp.c0.x, vp.c0.y, vp.c0.z, vp.c0.w],
        [vp.c1.x, vp.c1.y, vp.c1.z, vp.c1.w],
        [vp.c2.x, vp.c2.y, vp.c2.z, vp.c2.w],
        [vp.c3.x, vp.c3.y, vp.c3.z, vp.c3.w],
    ]
}

const OVERLAY_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) local_uv: vec2<f32>,
    @location(3) mask: vec4<f32>,
};
@vertex
fn vs_main(
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) local_uv: vec2<f32>,
    @location(4) mask: vec4<f32>,
) -> VsOut {
    var out: VsOut;
    out.pos = vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    out.color = color;
    out.local_uv = local_uv;
    out.mask = mask;
    return out;
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var c = textureSample(tex, samp, in.uv) * in.color;
    // mask.x > 0.5 -> circular mask centered at (0.5, 0.5) with radius mask.z (default 0.5).
    if in.mask.x > 0.5 {
        let r = select(0.5, in.mask.z, in.mask.z > 0.01);
        let d = length(in.local_uv - vec2<f32>(0.5, 0.5));
        let edge = smoothstep(r, r - 0.02, d);
        c.a = c.a * edge;
    }
    // mask.y > 0.001 -> vertical liquid fill from bottom (local_uv.y = 1.0 at bottom, 0.0 at top).
    // Fill visible where (1.0 - local_uv.y) <= mask.y.
    if in.mask.y > 0.001 {
        let level = 1.0 - in.local_uv.y;
        let fill_alpha = smoothstep(in.mask.y + 0.015, in.mask.y - 0.015, level);
        // Subtle glowing meniscus line right at the liquid surface.
        let meniscus = exp(-abs(level - in.mask.y) * 55.0) * 0.35;
        c = vec4<f32>(c.rgb + vec3<f32>(meniscus, meniscus * 0.25, meniscus * 0.25), c.a * fill_alpha);
    }
    if c.a < 0.004 {
        discard;
    }
    return c;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayVert {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    local_uv: [f32; 2],
    mask: [f32; 4],
}

/// Rich 2D UI quad supporting sprite-atlas UVs, RGBA tint, circular mask, liquid fill, and rotation.
#[derive(Clone, Copy, Debug)]
pub struct UiQuad {
    /// `[x, y, width, height]` in viewport pixels (top-left origin).
    pub rect: [f32; 4],
    /// `[u0, v0, u1, v1]` texture UV coordinates.
    pub uv: [f32; 4],
    /// RGBA tint multiplier.
    pub color: [f32; 4],
    /// `[circle_mask (0/1), vertical_fill (0=off, >0=fill), circle_radius (0=0.5), reserved]`.
    pub mask: [f32; 4],
    /// Clockwise rotation in radians around the quad center.
    pub rotation: f32,
}

impl UiQuad {
    #[allow(dead_code)]
    pub fn sprite(rect: [f32; 4], uv: [f32; 4]) -> Self {
        Self {
            rect,
            uv,
            color: [1.0, 1.0, 1.0, 1.0],
            mask: [0.0, 0.0, 0.0, 0.0],
            rotation: 0.0,
        }
    }

    pub fn tinted(rect: [f32; 4], uv: [f32; 4], color: [f32; 4]) -> Self {
        Self {
            rect,
            uv,
            color,
            mask: [0.0, 0.0, 0.0, 0.0],
            rotation: 0.0,
        }
    }

    pub fn with_circle_mask(mut self, radius: f32) -> Self {
        self.mask[0] = 1.0;
        self.mask[2] = radius;
        self
    }

    pub fn with_vertical_fill(mut self, fill: f32) -> Self {
        self.mask[1] = fill.clamp(0.002, 1.0);
        self
    }

    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = radians;
        self
    }
}

pub struct UiLayer<'a> {
    pub texture: &'a wgpu::TextureView,
    pub quads: &'a [UiQuad],
}

pub struct ShadowRenderer {
    shadow_pipeline: wgpu::RenderPipeline,
    lit_pipeline: wgpu::RenderPipeline,
    cutout_pipeline: wgpu::RenderPipeline,
    vfx_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    shadow_bind_group: wgpu::BindGroup,
    bind_layout: wgpu::BindGroupLayout,
    overlay_bind_layout: wgpu::BindGroupLayout,
    albedo_sampler: wgpu::Sampler,
    ui_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    color_format: wgpu::TextureFormat,
}

impl ShadowRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vrising_pbr_shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader_pbr.wgsl").into()),
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow_lit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow_only_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow_only_pl"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });

        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow_lit_pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let vert_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        };
        let inst_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow_depth_pipeline"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(vert_layout.clone()), Some(inst_layout.clone())],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Front),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let make_lit = |label: &str, vs: &str, fs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipe_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(vert_layout.clone()), Some(inst_layout.clone())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let lit_pipeline = make_lit("shadow_lit_opaque", "vs_main", "fs_main");
        let cutout_pipeline = make_lit("shadow_lit_cutout", "vs_cutout_wind", "fs_cutout");
        let vfx_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vfx_additive_pipeline"),
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vert_layout.clone()), Some(inst_layout.clone())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_vfx_additive"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::OVER,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let ov_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud_overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(OVERLAY_WGSL.into()),
        });
        let overlay_bind_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("hud_overlay_bgl"),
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
        let ov_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud_overlay_pl"),
            bind_group_layouts: &[Some(&overlay_bind_layout)],
            immediate_size: 0,
        });
        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud_overlay_pipe"),
            layout: Some(&ov_pl),
            vertex: wgpu::VertexState {
                module: &ov_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OverlayVert>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 8,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 16,
                            shader_location: 2,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                        wgpu::VertexAttribute {
                            offset: 32,
                            shader_location: 3,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 40,
                            shader_location: 4,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ov_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let albedo_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("albedo_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let ui_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui_clamp_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow_cmp_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow_frame_uniforms"),
            size: std::mem::size_of::<ShadowFrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow_only_bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow_map_2048"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());

        Self {
            shadow_pipeline,
            lit_pipeline,
            cutout_pipeline,
            vfx_pipeline,
            overlay_pipeline,
            shadow_bind_group,
            bind_layout,
            overlay_bind_layout,
            albedo_sampler,
            ui_sampler,
            shadow_sampler,
            uniforms,
            shadow_view,
            color_format,
        }
    }

    fn prepare_draws<'a>(
        &self,
        device: &wgpu::Device,
        list: &[DrawCall<'a>],
    ) -> Vec<(
        &'a rrising_render::GpuMesh,
        bool,
        u32,
        wgpu::Buffer,
        wgpu::BindGroup,
    )> {
        let mut out = Vec::with_capacity(list.len());
        for d in list {
            if d.instances.is_empty() || d.mesh.index_count == 0 {
                continue;
            }
            let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("inst_buf"),
                contents: bytemuck::cast_slice(d.instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow_lit_bg"),
                layout: &self.bind_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(d.texture),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.albedo_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&self.shadow_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                    },
                ],
            });
            out.push((d.mesh, d.cutout, d.instances.len() as u32, ibuf, bg));
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_scene_and_ui(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        frame: &ShadowFrameUniforms,
        draws: &[DrawCall<'_>],
        vfx_draws: &[DrawCall<'_>],
        ui_layers: &[UiLayer<'_>],
    ) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(frame));

        let prepared = self.prepare_draws(device, draws);
        let vfx_prepared = self.prepare_draws(device, vfx_draws);

        // Pass 1: 2048x2048 Directional Shadow Map.
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.shadow_pipeline);
            rp.set_bind_group(0, &self.shadow_bind_group, &[]);
            for (mesh, _, count, ibuf, _) in &prepared {
                rp.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                rp.set_vertex_buffer(1, ibuf.slice(..));
                rp.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(0..mesh.index_count as u32, 0, 0..*count);
            }
        }

        // Pass 2: Lit scene with 3x3 PCF soft shadows + fog.
        let sky = frame.fog_color;
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lit_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(sky[0]),
                            g: f64::from(sky[1]),
                            b: f64::from(sky[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for (mesh, cutout, count, ibuf, bg) in &prepared {
                rp.set_pipeline(if *cutout {
                    &self.cutout_pipeline
                } else {
                    &self.lit_pipeline
                });
                rp.set_bind_group(0, bg, &[]);
                rp.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                rp.set_vertex_buffer(1, ibuf.slice(..));
                rp.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(0..mesh.index_count as u32, 0, 0..*count);
            }
            // Additive glowing energy VFX (Shadowbolt core, crimson-violet aura & sparks).
            if !vfx_prepared.is_empty() {
                rp.set_pipeline(&self.vfx_pipeline);
                for (mesh, _, count, ibuf, bg) in &vfx_prepared {
                    rp.set_bind_group(0, bg, &[]);
                    rp.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    rp.set_vertex_buffer(1, ibuf.slice(..));
                    rp.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..mesh.index_count as u32, 0, 0..*count);
                }
            }
        }

        // Pass 3: 1:1 2D UI Overlay (sprites, atlases, circular masks, liquid fill, text).
        if !ui_layers.is_empty() {
            let mut ov_prepared = Vec::new();
            let fw = width.max(1) as f32;
            let fh = height.max(1) as f32;
            for layer in ui_layers {
                if layer.quads.is_empty() {
                    continue;
                }
                let mut verts = Vec::with_capacity(layer.quads.len() * 6);
                for q in layer.quads {
                    let [x, y, rw, rh] = q.rect;
                    let [u0, v0, u1, v1] = q.uv;
                    let cx = x + rw * 0.5;
                    let cy = y + rh * 0.5;
                    let (sin_r, cos_r) = q.rotation.sin_cos();
                    let to_ndc = |px: f32, py: f32| -> [f32; 2] {
                        let dx = px - cx;
                        let dy = py - cy;
                        let rx = cx + dx * cos_r - dy * sin_r;
                        let ry = cy + dx * sin_r + dy * cos_r;
                        [(rx / fw) * 2.0 - 1.0, 1.0 - (ry / fh) * 2.0]
                    };
                    let p00 = to_ndc(x, y);
                    let p10 = to_ndc(x + rw, y);
                    let p11 = to_ndc(x + rw, y + rh);
                    let p01 = to_ndc(x, y + rh);
                    verts.extend_from_slice(&[
                        OverlayVert {
                            pos: p00,
                            uv: [u0, v0],
                            color: q.color,
                            local_uv: [0.0, 0.0],
                            mask: q.mask,
                        },
                        OverlayVert {
                            pos: p10,
                            uv: [u1, v0],
                            color: q.color,
                            local_uv: [1.0, 0.0],
                            mask: q.mask,
                        },
                        OverlayVert {
                            pos: p11,
                            uv: [u1, v1],
                            color: q.color,
                            local_uv: [1.0, 1.0],
                            mask: q.mask,
                        },
                        OverlayVert {
                            pos: p00,
                            uv: [u0, v0],
                            color: q.color,
                            local_uv: [0.0, 0.0],
                            mask: q.mask,
                        },
                        OverlayVert {
                            pos: p11,
                            uv: [u1, v1],
                            color: q.color,
                            local_uv: [1.0, 1.0],
                            mask: q.mask,
                        },
                        OverlayVert {
                            pos: p01,
                            uv: [u0, v1],
                            color: q.color,
                            local_uv: [0.0, 1.0],
                            mask: q.mask,
                        },
                    ]);
                }
                let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("ui_ov_vb"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ui_ov_bg"),
                    layout: &self.overlay_bind_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(layer.texture),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.ui_sampler),
                        },
                    ],
                });
                ov_prepared.push((vb, verts.len() as u32, bg));
            }
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hud_overlay_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.overlay_pipeline);
            for (vb, vcount, bg) in &ov_prepared {
                rp.set_bind_group(0, bg, &[]);
                rp.set_vertex_buffer(0, vb.slice(..));
                rp.draw(0..*vcount, 0..1);
            }
        }
    }

    /// Render a 256×256 top-down orthographic live minimap of the actual 3D terrain & cliffs
    /// centered above `focus`, returning a `TextureView` for compositing inside `Map_Frame`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_minimap_topdown(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        focus: [f32; 3],
        half_extent: f32,
        light_dir: [f32; 4],
        ambient: [f32; 4],
        draws: &[DrawCall<'_>],
    ) -> wgpu::TextureView {
        let size = 256u32;
        let vp = build_light_view_proj(focus, [0.02, 0.999, 0.02, 1.0], half_extent);
        let map_frame = ShadowFrameUniforms {
            view_proj: vp,
            light_view_proj: build_light_view_proj(focus, light_dir, half_extent * 1.4),
            camera_pos: [focus[0], focus[1] + half_extent * 2.2, focus[2], 1.0],
            light_dir,
            ambient: [ambient[0] * 1.1, ambient[1] * 1.1, ambient[2] * 1.1, 1.0],
            fog_color: [0.08, 0.11, 0.10, 0.002],
            point_light_pos: [[0.0; 4]; 4],
            point_light_color: [[0.0; 4]; 4],
        };
        self.render_to_texture_ui(device, queue, size, size, &map_frame, draws, &[], &[])
    }

    /// Render the full 3-pass shadowed scene + additive VFX + 1:1 UI into an on-GPU texture
    /// (zero CPU readback), returning a `TextureView` ready to blit onto a window surface.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_texture_ui(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        frame: &ShadowFrameUniforms,
        draws: &[DrawCall<'_>],
        vfx_draws: &[DrawCall<'_>],
        ui_layers: &[UiLayer<'_>],
    ) -> wgpu::TextureView {
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow_gpu_color"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
        self.render_to_view_ui(
            device,
            queue,
            &color_view,
            width,
            height,
            frame,
            draws,
            vfx_draws,
            ui_layers,
        );
        color_view
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_view_ui(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        frame: &ShadowFrameUniforms,
        draws: &[DrawCall<'_>],
        vfx_draws: &[DrawCall<'_>],
        ui_layers: &[UiLayer<'_>],
    ) {
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow_surface_depth"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&Default::default());
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("shadow_surface_enc"),
        });
        self.encode_scene_and_ui(
            device,
            queue,
            &mut enc,
            color_view,
            &depth_view,
            width,
            height,
            frame,
            draws,
            vfx_draws,
            ui_layers,
        );
        queue.submit(Some(enc.finish()));
    }

    #[allow(clippy::too_many_arguments, dead_code)]
    pub fn render_offscreen(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        frame: &ShadowFrameUniforms,
        draws: &[DrawCall<'_>],
        overlays: &[OverlayDraw<'_>],
    ) -> Result<(u32, u32, Vec<u8>)> {
        let quad_vecs: Vec<Vec<UiQuad>> = overlays
            .iter()
            .map(|ov| ov.rects.iter().map(|&r| UiQuad::sprite(r, ov.uv)).collect())
            .collect();
        let layers: Vec<UiLayer<'_>> = overlays
            .iter()
            .zip(quad_vecs.iter())
            .map(|(ov, qs)| UiLayer {
                texture: ov.texture,
                quads: qs.as_slice(),
            })
            .collect();
        self.render_offscreen_ui(device, queue, width, height, frame, draws, &[], &layers)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_offscreen_ui(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        frame: &ShadowFrameUniforms,
        draws: &[DrawCall<'_>],
        vfx_draws: &[DrawCall<'_>],
        ui_layers: &[UiLayer<'_>],
    ) -> Result<(u32, u32, Vec<u8>)> {
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow_offscreen_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow_offscreen_depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&Default::default());

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("shadow_2pass_enc"),
        });
        self.encode_scene_and_ui(
            device,
            queue,
            &mut enc,
            &color_view,
            &depth_view,
            width,
            height,
            frame,
            draws,
            vfx_draws,
            ui_layers,
        );

        // Readback RGBA8.
        let unpadded = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow_readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().context("shadow map readback channel")??;
        let mapped = slice.get_mapped_range()?;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            let start = row * padded as usize;
            let row_bytes = &mapped[start..start + unpadded as usize];
            if self.color_format == wgpu::TextureFormat::Bgra8UnormSrgb
                || self.color_format == wgpu::TextureFormat::Bgra8Unorm
            {
                for px in row_bytes.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            } else {
                rgba.extend_from_slice(row_bytes);
            }
        }
        drop(mapped);
        readback.unmap();
        Ok((width, height, rgba))
    }
}
