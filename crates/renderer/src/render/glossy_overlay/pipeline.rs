// The glossy overlay's render pipeline: its own groups' layout entries, its
// additive blend, and the Equal-depth redraw over forward's vertex stream.
// See: context/lib/rendering_pipeline.md §7.3a (Glossy world faces), §10

use crate::render::GpuDevice;
use std::num::NonZeroU64;

use postretro_level_format::reflection_probes::REFLECTION_PROBE_LOBE_COUNT;
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_STRIDE, FLUID_PROBE_SUM_STRIDE, FLUID_PROBE_TABLE_HEADER_BYTES,
};

use crate::render::gpu_create::GpuCreate;
use crate::render::{DEPTH_FORMAT, SCENE_COLOR_FORMAT};

/// The world probe stream: one `u32` per world vertex, vertex slot 1.
const WORLD_PROBE_STRIDE: u64 = 4;
const WORLD_PROBE_SHADER_LOCATION: u32 = 3;
/// The world vertex's packed tangent, at forward's offset, after the probe
/// stream's location.
const TANGENT_SHADER_LOCATION: u32 = 4;

/// The world vertex's attributes the glossy redraw reads: position, UV and
/// normal at forward's offsets and locations, and the tangent at forward's
/// offset, after the probe stream's location.
const WORLD_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] = [
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32x2,
    },
    wgpu::VertexAttribute {
        offset: 20,
        shader_location: 2,
        format: wgpu::VertexFormat::Uint16x2,
    },
    wgpu::VertexAttribute {
        offset: 24,
        shader_location: TANGENT_SHADER_LOCATION,
        format: wgpu::VertexFormat::Uint16x2,
    },
];

const WORLD_PROBE_ATTRIBUTES: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: WORLD_PROBE_SHADER_LOCATION,
    format: wgpu::VertexFormat::Uint32,
}];

/// A glossy redraw's vertex streams: slot 0 the world vertex buffer, slot 1
/// the level's world probe stream.
pub(crate) fn glossy_vertex_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: postretro_render_data::geometry::WorldVertex::STRIDE
                as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WORLD_VERTEX_ATTRIBUTES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: WORLD_PROBE_STRIDE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WORLD_PROBE_ATTRIBUTES,
        }),
    ]
}

/// Forward's rasterization, so a glossy redraw covers the fragments forward
/// shaded.
pub(crate) fn glossy_primitive_state() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleList,
        front_face: wgpu::FrontFace::Ccw,
        cull_mode: Some(wgpu::Face::Back),
        ..Default::default()
    }
}

/// The level probe group's entries: the world pool's colour array, share
/// table, distance array and sums, each read by the fragment stage alone,
/// the table and sums as storage sized to the pool; then its level-id → slot
/// map, read by the vertex stage alone.
pub(crate) fn glossy_overlay_probe_layout_entries() -> [wgpu::BindGroupLayoutEntry; 5] {
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    let storage = |binding, size: usize| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(size as u64),
        },
        count: None,
    };
    [
        texture(0),
        storage(1, FLUID_PROBE_TABLE_HEADER_BYTES + FLUID_PROBE_STRIDE),
        texture(2),
        storage(3, REFLECTION_PROBE_LOBE_COUNT * FLUID_PROBE_SUM_STRIDE),
        crate::render::fluid_reflection_probes::probe_slot_map_entry(4),
    ]
}

/// The frame inputs group's entries: D_static, read by `textureLoad` at the
/// fragment's pixel, the probe reads' linear-clamp sampler, and the floor
/// layer's target (or its placeholder), read by the `_floor` entries alone.
pub(crate) fn glossy_overlay_inputs_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    let texture = |binding, filterable| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        texture(0, false),
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        texture(2, true),
    ]
}

/// The overlay's additive composite: source × 1 + destination × 1 over the
/// HDR scene colour, a signed source, alpha kept.
pub(crate) fn glossy_overlay_blend_state() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

pub(super) fn overlay_pipeline(
    device: &GpuDevice,
    layout: &wgpu::PipelineLayout,
    source: &str,
    fragment_entry: &str,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Glossy Overlay Shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Glossy Overlay Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &glossy_vertex_buffers(),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: glossy_primitive_state(),
        // Equal against the pre-pass depth, as forward tests it; a mover or
        // character drawn over the face since fails it.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Equal),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_COLOR_FORMAT,
                blend: Some(glossy_overlay_blend_state()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
