// Shadow quads: one instance per letter, retained per text span, and the
// pipeline that draws them.
// See: context/lib/ui.md §5

use bytemuck::{Pod, Zeroable};
use glyphon::TextBounds;

use postretro_ui::{UiTextShadow, UiUniform};

use super::atlas::{Mask, MaskId};
use super::build::{MASK_FORMAT, write_retained};
use crate::render::gpu_create::GpuCreate;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

pub(super) const SHADOW_WGSL: &str = include_str!("../../../shaders/ui_text_shadow.wgsl");

/// One letter's shadow. Mirrors `Shadow` in the draw shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct ShadowInstance {
    rect: [f32; 4],
    outline_origin: [f32; 2],
    blur_origin: [f32; 2],
    outline_size: [f32; 2],
    blur_size: [f32; 2],
    tile_origin: [f32; 2],
    texels_per_px: [f32; 2],
    outline_ramp: [f32; 2],
    strength: f32,
    depth: f32,
    color: [f32; 4],
}

const SHADOW_ATTRIBUTES: [wgpu::VertexAttribute; 11] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Float32x2,
    2 => Float32x2,
    3 => Float32x2,
    4 => Float32x2,
    5 => Float32x2,
    6 => Float32x2,
    7 => Float32x2,
    8 => Float32,
    9 => Float32,
    10 => Float32x4,
];

impl ShadowInstance {
    /// `pen` is the drawn letter's pen position in device px, its quarter-pixel
    /// fraction included. `None` when `bounds` cuts all of the shadow.
    pub(super) fn new(
        mask: &Mask,
        pen: [f32; 2],
        shadow: &UiTextShadow,
        depth: f32,
        bounds: TextBounds,
    ) -> Option<Self> {
        let letter = [
            pen[0] + mask.letter.offset[0] as f32,
            pen[1] + mask.letter.offset[1] as f32,
        ];
        let blur_px = mask.plan.blur.px_per_texel as f32;
        let blur_margin = mask.plan.blur.margin() as f32 * blur_px;
        let blur_origin = [
            letter[0] - blur_margin + shadow.offset[0],
            letter[1] - blur_margin + shadow.offset[1],
        ];
        let blur_size = mask.plan.blur.size(mask.letter.size).map(|n| n as f32);
        let mut rect = [
            blur_origin[0],
            blur_origin[1],
            blur_origin[0] + blur_size[0] * blur_px,
            blur_origin[1] + blur_size[1] * blur_px,
        ];

        let mut outline_px = 1.0;
        let mut outline_origin = letter;
        let mut outline_ramp = [0.0; 2];
        let outline_size = mask.plan.outline_size(mask.letter.size).map(|n| n as f32);
        if let Some(outline) = mask.plan.outline {
            outline_px = outline.px_per_texel as f32;
            let margin = outline.margin() as f32 * outline_px;
            outline_origin = [letter[0] - margin, letter[1] - margin];
            // The mask holds `1 - distance / margin`, and distance runs half a
            // texel past the ink's edge. Coverage falls from 1 to 0 over the
            // pixel centred on the outline's rim.
            outline_ramp = [shadow.outline + 0.5 + 0.5 * outline_px - margin, margin];
            for axis in 0..2 {
                rect[axis] = rect[axis].min(outline_origin[axis]);
                rect[axis + 2] =
                    rect[axis + 2].max(outline_origin[axis] + outline_size[axis] * outline_px);
            }
        }

        let rect = [
            rect[0].max(bounds.left as f32),
            rect[1].max(bounds.top as f32),
            rect[2].min(bounds.right as f32),
            rect[3].min(bounds.bottom as f32),
        ];
        (rect[0] < rect[2] && rect[1] < rect[3]).then(|| Self {
            rect,
            outline_origin,
            blur_origin,
            outline_size,
            blur_size,
            tile_origin: mask.origin.map(|n| n as f32),
            texels_per_px: [1.0 / outline_px, 1.0 / blur_px],
            outline_ramp,
            strength: shadow.strength,
            depth,
            color: shadow.color,
        })
    }
}

/// One text span's shadows, kept with its glyph vertices.
#[derive(Default)]
pub(in crate::render::ui) struct SpanShadows {
    buffer: Option<GpuBuffer>,
    count: u32,
    /// The masks the span holds in the atlas while it is on screen, one entry
    /// per letter.
    pub(super) held: Vec<MaskId>,
}

impl SpanShadows {
    /// Replace the span's shadows. Returns whether that uploaded anything.
    pub(super) fn store(
        &mut self,
        device: &GpuDevice,
        uploads: &UploadQueue,
        instances: &[ShadowInstance],
    ) -> bool {
        self.count = instances.len() as u32;
        if instances.is_empty() {
            return false;
        }
        write_retained(
            device,
            uploads,
            &mut self.buffer,
            "UI Text Shadow Instance Buffer",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(instances),
        );
        true
    }
}

pub(super) struct ShadowDraw {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    /// Held for its ledger row; the bind group binds `atlas_view`.
    _atlas: GpuTexture,
    pub(super) atlas_view: wgpu::TextureView,
}

impl ShadowDraw {
    pub(super) fn new(
        device: &GpuDevice,
        color_format: wgpu::TextureFormat,
        depth_stencil: wgpu::DepthStencilState,
        viewport: &GpuBuffer,
        atlas_size: u32,
    ) -> Self {
        let atlas = {
            let _claim = postretro_memory::family(postretro_memory::Family::Ui);
            device.new_texture(&wgpu::TextureDescriptor {
                label: Some("UI Text Shadow Atlas"),
                size: wgpu::Extent3d {
                    width: atlas_size,
                    height: atlas_size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: MASK_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let atlas_view = atlas.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("UI Text Shadow Sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("UI Text Shadow BGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<UiUniform>() as u64
                        ),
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
            ],
        });
        let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("UI Text Shadow Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: viewport.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI Text Shadow Shader"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("UI Text Shadow Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("UI Text Shadow Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ShadowInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &SHADOW_ATTRIBUTES,
                })],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_stencil),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            bind_group,
            _atlas: atlas,
            atlas_view,
        }
    }

    pub(super) fn draw(&self, shadows: &SpanShadows, pass: &mut wgpu::RenderPass<'_>) {
        let Some(buffer) = shadows.buffer.as_ref().filter(|_| shadows.count > 0) else {
            return;
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, 0..shadows.count);
    }
}
