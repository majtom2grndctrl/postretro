// The depth pre-pass's alpha-tested sweep: the pipeline cutout buckets draw
// through, and the bind groups it composes.
// See: context/lib/rendering_pipeline.md §7.2

use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;

pub(crate) const CUTOUT_DEPTH_SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/depth_prepass_cutout.wgsl"),
    "\n",
    include_str!("../shaders/material_shading.wgsl"),
);

/// The sweep's pipeline: the vertex-only pre-pass's depth and raster state,
/// with the material group bound and a fragment stage that drops holes.
pub(in crate::render) fn build_cutout_depth_pipeline(
    device: &GpuDevice,
    uniform_bind_group_layout: &wgpu::BindGroupLayout,
    texture_bind_group_layout: &wgpu::BindGroupLayout,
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
        source: wgpu::ShaderSource::Wgsl(CUTOUT_DEPTH_SHADER_SOURCE.into()),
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
mod tests;
