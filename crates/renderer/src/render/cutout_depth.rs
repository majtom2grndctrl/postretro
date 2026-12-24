// The depth pre-pass's alpha-tested sweep: the pipeline cutout buckets draw
// through, and the bind groups it composes.
// See: context/lib/rendering_pipeline.md §7.2

use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;

/// The sweep's shader. It marches and fills through the text forward's cutout
/// copy does, so the two agree on what each pixel struck.
pub(crate) fn cutout_depth_shader_source() -> String {
    cutout_fill::cutout_march_source(concat!(
        include_str!("../shaders/depth_prepass_cutout.wgsl"),
        "\n",
        include_str!("../shaders/material_shading.wgsl"),
        "\n",
        include_str!("../shaders/surface_depth.wgsl"),
    ))
}

/// The sweep's pipeline: the vertex-only pre-pass's depth and raster state,
/// with the material group bound and a fragment stage that drops holes.
pub(in crate::render) fn build_cutout_depth_pipeline(
    device: &GpuDevice,
    uniform_bind_group_layout: &wgpu::BindGroupLayout,
    texture_bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    cutout_depth_pipeline(
        device,
        uniform_bind_group_layout,
        texture_bind_group_layout,
        &cutout_depth_shader_source(),
    )
}

/// [`build_cutout_depth_pipeline`] over `source`, so a proof can draw the
/// sweep with its march taken out.
pub(in crate::render) fn cutout_depth_pipeline(
    device: &GpuDevice,
    uniform_bind_group_layout: &wgpu::BindGroupLayout,
    texture_bind_group_layout: &wgpu::BindGroupLayout,
    source: &str,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Cutout Depth Pre-Pass Pipeline Layout"),
        bind_group_layouts: &[
            Some(uniform_bind_group_layout),
            Some(texture_bind_group_layout),
        ],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Cutout Depth Pre-Pass Shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Cutout Depth Pre-Pass Pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: postretro_render_data::geometry::WorldVertex::STRIDE
                    as wgpu::BufferAddress,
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
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    // The octahedral normal the march descends along.
                    wgpu::VertexAttribute {
                        offset: 20,
                        shader_location: 2,
                        format: wgpu::VertexFormat::Uint16x2,
                    },
                ],
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
#[path = "cutout_depth_tests.rs"]
pub(crate) mod tests;
