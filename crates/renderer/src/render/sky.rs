// Sky faces' own forward sweep: its shader, layouts and one pipeline for each
// set of colour targets forward has.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

mod level;

use std::sync::OnceLock;

use postretro_level_format::sky::SkySection;
use postretro_render_cpu::sky::SkyFrame;

use super::forward_pipelines::{scene_colour_target, static_diffuse_format};
use super::gpu_create::{GpuCreate, in_family};
use super::queue_writes::QueueWrites;
use super::{DEPTH_FORMAT, GpuDevice};
pub(in crate::render) use level::{SkyEye, SkyLevel};
use postretro_memory::Family;

const SKY_SHADER_SOURCE: &str = include_str!("../shaders/sky.wgsl");

/// The colour targets a frame's forward pass draws into, which the sky fills
/// too, or a reflection of it reads a hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::render) enum SkyTargets {
    /// The scene colour alone.
    One,
    /// And the static diffuse, which a sky leaves alone.
    Two,
    /// And the colour with no highlight, which a sky has none of.
    Three,
}

/// The sky's layouts, held from full init, and its pipelines, built by the
/// first level with a sky and kept for the renderer's life: few levels have
/// one, and a level without one must cost what it did. A level build makes
/// them off the main thread, so no frame waits.
pub(crate) struct SkyPipelines {
    layout: wgpu::PipelineLayout,
    sky_layout: wgpu::BindGroupLayout,
    shader: OnceLock<wgpu::ShaderModule>,
    one: OnceLock<wgpu::RenderPipeline>,
    /// Two targets and three, on a level with glossy faces.
    glossy: OnceLock<[wgpu::RenderPipeline; 2]>,
}

impl SkyPipelines {
    /// Holds the layouts and builds no pipeline. Group 0 is forward's.
    pub(in crate::render) fn new(
        device: &GpuDevice,
        uniform_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let buffer = |binding, visibility, ty, size| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(size),
            },
            count: None,
        };
        // Integer fetches alone: an order map read between texels would invent
        // times nobody painted.
        let unfiltered = wgpu::TextureSampleType::Float { filterable: false };
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sky Bind Group Layout"),
            entries: &[
                buffer(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                    size_of::<SkyFrame>() as u64,
                ),
                buffer(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BufferBindingType::Storage { read_only: true },
                    size_of::<u32>() as u64,
                ),
                texture(2, unfiltered),
                texture(3, unfiltered),
                texture(4, wgpu::TextureSampleType::Uint),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Sky Pipeline Layout"),
            bind_group_layouts: &[Some(uniform_layout), Some(&sky_layout)],
            immediate_size: 0,
        });
        Self {
            layout,
            sky_layout,
            shader: OnceLock::new(),
            one: OnceLock::new(),
            glossy: OnceLock::new(),
        }
    }

    /// A level's skies on the GPU, its images decoded as they go up, and every
    /// pipeline they can be drawn with that no earlier level built. A `glossy`
    /// level has forward's other targets.
    pub(in crate::render) fn build(
        &self,
        device: &GpuDevice,
        writes: &dyn QueueWrites,
        sky: &SkySection,
        glossy: bool,
    ) -> SkyLevel {
        self.one
            .get_or_init(|| self.pipeline(device, SkyTargets::One));
        if glossy {
            self.glossy.get_or_init(|| {
                [SkyTargets::Two, SkyTargets::Three].map(|targets| self.pipeline(device, targets))
            });
        }
        in_family(Family::Materials, || {
            SkyLevel::new(device, writes, &self.sky_layout, sky)
        })
    }

    /// `None` until a level build has made it.
    pub(in crate::render) fn for_targets(
        &self,
        targets: SkyTargets,
    ) -> Option<&wgpu::RenderPipeline> {
        match targets {
            SkyTargets::One => self.one.get(),
            SkyTargets::Two => self.glossy.get().map(|forms| &forms[0]),
            SkyTargets::Three => self.glossy.get().map(|forms| &forms[1]),
        }
    }

    fn pipeline(&self, device: &GpuDevice, targets: SkyTargets) -> wgpu::RenderPipeline {
        let shader = self.shader.get_or_init(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Sky Shader"),
                source: wgpu::ShaderSource::Wgsl(SKY_SHADER_SOURCE.into()),
            })
        });
        let masked = Some(wgpu::ColorTargetState {
            format: static_diffuse_format(),
            blend: None,
            write_mask: wgpu::ColorWrites::empty(),
        });
        let highlight_free = Some(wgpu::ColorTargetState {
            format: super::glossy_floor::highlight_free_format(device.features()),
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let all = [scene_colour_target(), masked, highlight_free];
        let (label, entry, count) = match targets {
            SkyTargets::One => ("Sky Pipeline", "fs_main", 1),
            SkyTargets::Two => ("Sky Pipeline (static diffuse masked)", "fs_main", 2),
            SkyTargets::Three => ("Sky Pipeline (highlight-free)", "fs_main_highlight_free", 3),
        };
        device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: postretro_render_data::geometry::WorldVertex::STRIDE
                        as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    // position: vec3<f32> at offset 0
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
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
                // The pre-pass wrote a sky face's depth, as any wall's.
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Equal),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                targets: &all[..count],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod wrap_tests;
