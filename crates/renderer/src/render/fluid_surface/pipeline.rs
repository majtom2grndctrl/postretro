// Fluid surface pipeline state: group 4's layout, the pipeline's group inventory, blend, depth,
// primitive and vertex-stream layouts, and the two shader-variant pipelines built from them.
// See: context/lib/rendering_pipeline.md §7.3a

// The parent's imports included: the pipeline composes the renderer's shared
// group layouts beside its own and reads the fluid vertex strides.
use super::*;

/// The fragment entry point for `variant`. Each variant is its own entry
/// point so naga's per-entry compaction leaves the reflection globals out of
/// the reflection-free entry's signature; an override constant would not.
pub(crate) fn fluid_fragment_entry_point(variant: FluidShaderVariant) -> &'static str {
    if variant.reflections() {
        "fs_main_reflecting"
    } else {
        "fs_main"
    }
}

/// Group 4, level-scoped: one uniform window (at most 64 KiB) of per-volume
/// rows selected by a dynamic offset, then the water pool's array, share
/// table, distance array and live-lighting sums, and its slot map. The
/// fragment stage reads textures, samplers and uniforms only: the shared
/// groups already spend the whole FRAGMENT storage budget. The slot map is
/// VERTEX-only storage, as the lightmap block table is.
pub(crate) fn fluid_params_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 6] {
    let [
        probe_array,
        probe_table,
        probe_distance,
        probe_sums,
        probe_slots,
    ] = fluid_probe_bind_group_layout_entries();
    [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: NonZeroU64::new(FLUID_PARAMS_WINDOW_BYTES),
            },
            count: None,
        },
        probe_array,
        probe_table,
        probe_distance,
        probe_sums,
        probe_slots,
    ]
}

/// Every BGL entry set the fluid pipeline layout composes, in group order.
/// GPU-free, so the budget tests and the init-time debug assert derive the
/// per-stage inventory from the same builders the layout is created from.
#[cfg(any(test, debug_assertions))]
pub(crate) fn fluid_pipeline_bind_group_layout_entries()
-> [Vec<wgpu::BindGroupLayoutEntry>; FLUID_BIND_GROUP_COUNT] {
    [
        uniform_bind_group_layout_entries().to_vec(),
        material_bind_group_layout_entries().to_vec(),
        lighting_bind_group_layout_entries().to_vec(),
        sh_volume::sh_bind_group_layout_entries(),
        fluid_params_bind_group_layout_entries().to_vec(),
        fluid_scene_inputs_bind_group_layout_entries().to_vec(),
    ]
}

/// Sum one per-stage binding count over the fluid pipeline's groups.
#[cfg(debug_assertions)]
pub(crate) fn fluid_pipeline_stage_count(count: fn(&[wgpu::BindGroupLayoutEntry]) -> u32) -> u32 {
    fluid_pipeline_bind_group_layout_entries()
        .iter()
        .map(|entries| count(entries))
        .sum()
}

/// Straight alpha over the scene. The fragment's alpha is the composite's
/// coverage: the surface over fog, plus the reflection's union coverage
/// W + (1 - W)·a from `fluid_reflection_layered_composite`. Murk alone still
/// hides the scene.
pub(crate) fn fluid_blend_state() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

/// Depth tested like the billboard pass and never written: a fluid face hides
/// nothing drawn after it, so smoke above the water stays undimmed and fog
/// composites over it. Never writing is also what lets the pass open depth
/// read-only and load it in group 5.
pub(crate) fn fluid_depth_stencil_state(format: wgpu::TextureFormat) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Two-sided: a fluid face is seen from inside the volume as well as outside.
pub(crate) fn fluid_primitive_state() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleList,
        front_face: wgpu::FrontFace::Ccw,
        cull_mode: None,
        ..Default::default()
    }
}

pub(super) const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] = [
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
];

/// The second vertex buffer: one drift rate per vertex, texture periods per
/// second, rewritten in place whenever drift re-resolves.
pub(super) const DRIFT_ATTRIBUTES: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: 3,
    format: wgpu::VertexFormat::Float32x2,
}];

/// The third vertex buffer: the face's reflection probe index, written once
/// at install. Bindings are per face and rows per volume, so the index rides
/// the vertex stream, never a row.
pub(super) const PROBE_INDEX_ATTRIBUTES: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: 4,
    format: wgpu::VertexFormat::Uint32,
}];

/// The three vertex streams, at locations 0–4: position, normal and UV;
/// drift; probe index. The fluid and reflection pipelines both read them.
pub(super) fn fluid_vertex_buffer_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 3] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: FLUID_SURFACE_VERTEX_STRIDE as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: FLUID_DRIFT_RATE_STRIDE as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &DRIFT_ATTRIBUTES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: FLUID_PROBE_INDEX_STRIDE as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &PROBE_INDEX_ATTRIBUTES,
        }),
    ]
}

/// One fluid pipeline: `variant` picks the fragment entry point. Everything
/// else is shared, so both variants draw under one layout, vertex layout,
/// blend and depth state.
pub(super) fn create_fluid_pipeline(
    device: &GpuDevice,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    depth_format: wgpu::TextureFormat,
    variant: FluidShaderVariant,
) -> wgpu::RenderPipeline {
    device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(match variant {
            FluidShaderVariant::ReflectionFree => "Fluid Surface Pipeline (reflection-free)",
            FluidShaderVariant::Reflecting => "Fluid Surface Pipeline (reflecting)",
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &fluid_vertex_buffer_layouts(),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: fluid_primitive_state(),
        depth_stencil: Some(fluid_depth_stencil_state(depth_format)),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fluid_fragment_entry_point(variant)),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_COLOR_FORMAT,
                blend: Some(fluid_blend_state()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}
