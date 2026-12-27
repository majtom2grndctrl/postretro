// Kinematic-brush ghost pipelines (a colour and a depth-only draw per mode),
// their instance upload, each ghost's placed shape for the sort, and draw
// recording over the mover pass's geometry.
// See: context/lib/rendering_pipeline.md §7.9

use std::sync::{Arc, OnceLock};

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, LevelResourceSet};
use postretro_render_cpu::ghost_instance::{
    KINEMATIC_GHOST_INSTANCE_SIZE, KinematicGhostInstance, pack_kinematic_ghost_instance,
};
use postretro_render_cpu::ghost_transparency::GhostTransparency;

use super::ghost_pipeline::{
    GhostDrawStep, GhostPipelineState, GhostPipelines, ghost_cutout_depth_pipeline_state,
};
use super::kinematic_brush::KinematicLevelState;
use super::kinematic_ghost_shape::{MoverGhostBounds, MoverGhostShape};
use super::{GpuMaterial, SCENE_COLOR_FORMAT};

/// Unlit mover ghost shader with the shared ghost look helper appended. It
/// binds no lights, shadows or SH.
pub(super) const KINEMATIC_GHOST_SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/kinematic_ghost.wgsl"),
    "\n",
    include_str!("../shaders/ghost_look.wgsl"),
    "\n",
    include_str!("../shaders/screen_door.wgsl"),
    "\n",
    // `post_retro_texel_uv`, which `sample_post_retro` reconstructs through.
    include_str!("../shaders/material_shading.wgsl"),
);

/// The mover pass's world vertex stream; unlit, so only position and base UV
/// are declared.
static KINEMATIC_GHOST_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] = [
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
];

fn kinematic_ghost_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: postretro_render_data::geometry::WorldVertex::STRIDE as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &KINEMATIC_GHOST_VERTEX_ATTRIBUTES,
    }
}

/// One packed ghost instance's draw: which mover's geometry, at which slot of
/// the ghost instance buffer, and its geometry's placed bounds, which the
/// frame sorts ghosts by.
#[derive(Debug, Clone, Copy, PartialEq)]
struct GhostDraw {
    mover_id: u32,
    instance_index: u32,
    bounds: MoverGhostBounds,
}

/// What every mover ghost pipeline shares.
struct GhostPipelineParts {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
}

impl GhostPipelineParts {
    fn create(
        &self,
        device: &GpuDevice,
        state: GhostPipelineState,
        label: &str,
    ) -> wgpu::RenderPipeline {
        device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(kinematic_ghost_vertex_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: state.cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(state.depth),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(state.fragment_entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_COLOR_FORMAT,
                    blend: state.blend,
                    write_mask: state.write_mask,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// The depth draw of a ghost's spans whose texture has holes, one pipeline per
/// mode, built by the first level whose movers wear such a texture. A level
/// build readies it as it does those movers' own pipelines
/// (`SeeThroughMoverPipelines`), so no frame waits for one. They share the
/// pass's one layout, so a ghost's spans switch between them and the rest
/// freely.
pub(crate) struct CutoutGhostPipelines {
    parts: GhostPipelineParts,
    depth_format: wgpu::TextureFormat,
    /// Blend, then dither.
    depth: OnceLock<[wgpu::RenderPipeline; 2]>,
}

impl CutoutGhostPipelines {
    /// Build them if `level` needs them and no earlier level did.
    pub(in crate::render) fn prepare(&self, device: &GpuDevice, level: &LevelResourceSet) {
        if !level.kinematic.has_cutouts() {
            return;
        }
        self.depth.get_or_init(|| {
            [
                (
                    GhostTransparency::Blend,
                    "Kinematic Ghost Blend Cutout Depth Pipeline",
                ),
                (
                    GhostTransparency::Dither,
                    "Kinematic Ghost Dither Cutout Depth Pipeline",
                ),
            ]
            .map(|(mode, label)| {
                let state = ghost_cutout_depth_pipeline_state(mode, self.depth_format);
                self.parts.create(device, state, label)
            })
        });
    }

    fn for_mode(&self, mode: GhostTransparency) -> Option<&wgpu::RenderPipeline> {
        let [blend, dither] = self.depth.get()?;
        Some(match mode {
            GhostTransparency::Blend => blend,
            GhostTransparency::Dither => dither,
        })
    }

    #[cfg(test)]
    pub(in crate::render) fn built(&self) -> bool {
        self.depth.get().is_some()
    }
}

/// Mover ghosts: their own 80-byte instance list (model plus packed look),
/// never deduplicated by mover id, drawn unlit through the mod's
/// `render.ghosts` mode over the mover pass's vertex and index buffers. Never
/// part of shadow depth, occluder bounds or SH sample regions.
pub(crate) struct KinematicGhostPass {
    pipelines: GhostPipelines,
    /// A level build holds a handle too.
    cutouts: Arc<CutoutGhostPipelines>,
    instance_bind_group_layout: wgpu::BindGroupLayout,
    instance_buffer: GpuBuffer,
    /// Instances the buffer holds.
    instance_capacity: usize,
    instance_bind_group: wgpu::BindGroup,
    /// This frame's packed instances, retained scratch.
    instance_bytes: Vec<u8>,
    draws: Vec<GhostDraw>,
}

impl KinematicGhostPass {
    /// One layout for both draw steps ([`super::ghost_pipeline`]): group 0
    /// camera, group 1 the world material, group 2 the ghost instances. No
    /// light, shadow or SH group, so mover ghosts add nothing to any fragment
    /// binding budget. Every pipeline targets the scene colour, so both draws
    /// of a ghost share one pass with the skinned ghosts; the depth-only one
    /// writes no colour.
    pub(crate) fn new(
        device: &GpuDevice,
        depth_format: wgpu::TextureFormat,
        camera_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Ghost Shader"),
            source: wgpu::ShaderSource::Wgsl(KINEMATIC_GHOST_SHADER_SOURCE.into()),
        });
        let instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Kinematic Ghost Instance BGL"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Kinematic Ghost Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),
                Some(material_bgl),
                Some(&instance_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let parts = GhostPipelineParts { shader, layout };
        let pipelines = GhostPipelines::build("Kinematic", depth_format, |state, label| {
            parts.create(device, state, label)
        });
        let cutouts = Arc::new(CutoutGhostPipelines {
            parts,
            depth_format,
            depth: OnceLock::new(),
        });
        let instance_buffer = create_instance_buffer(device, 1);
        let instance_bind_group =
            create_instance_bind_group(device, &instance_bind_group_layout, &instance_buffer);
        Self {
            pipelines,
            cutouts,
            instance_bind_group_layout,
            instance_buffer,
            instance_capacity: 1,
            instance_bind_group,
            instance_bytes: Vec::new(),
            draws: Vec::new(),
        }
    }

    /// The pipelines a level build readies for its cutout movers' ghosts.
    pub(in crate::render) fn cutout_pipelines(&self) -> &Arc<CutoutGhostPipelines> {
        &self.cutouts
    }

    /// Replace this frame's mover ghosts. An instance whose mover this level
    /// did not upload is skipped. No allocation once the buffer and scratch
    /// have grown to the frame's ghost count.
    pub(crate) fn upload(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        instances: &[KinematicGhostInstance],
        brush: &KinematicLevelState,
    ) {
        self.draws.clear();
        self.instance_bytes.clear();
        for instance in instances {
            let Some(local_bounds) = brush.mover_bounds(instance.mover_id) else {
                continue;
            };
            self.draws.push(GhostDraw {
                mover_id: instance.mover_id,
                instance_index: self.draws.len() as u32,
                bounds: MoverGhostBounds::new(instance.transform, local_bounds),
            });
            self.instance_bytes
                .extend_from_slice(&pack_kinematic_ghost_instance(
                    instance.transform,
                    instance.look,
                ));
        }
        if self.draws.is_empty() {
            return;
        }
        if self.draws.len() > self.instance_capacity {
            self.instance_capacity = self.draws.len().next_power_of_two();
            self.instance_buffer = create_instance_buffer(device, self.instance_capacity);
            self.instance_bind_group = create_instance_bind_group(
                device,
                &self.instance_bind_group_layout,
                &self.instance_buffer,
            );
        }
        queue.write_buffer(&self.instance_buffer, 0, &self.instance_bytes);
    }

    /// Drop this frame's ghosts: level geometry changed, so mover ids moved.
    pub(crate) fn clear(&mut self) {
        self.draws.clear();
        self.instance_bytes.clear();
    }

    pub(crate) fn has_draws(&self) -> bool {
        !self.draws.is_empty()
    }

    /// Each mover ghost's placed shape, in draw-slot order: its geometry
    /// bounds, and its mover's triangles as `brush` keeps them.
    pub(super) fn draw_shapes<'a>(
        &'a self,
        brush: &'a KinematicLevelState,
    ) -> impl Iterator<Item = MoverGhostShape<'a>> + 'a {
        self.draws.iter().map(move |draw| {
            MoverGhostShape::new(draw.bounds, brush.mover_triangles(draw.mover_id))
        })
    }

    /// Record the mover ghost in slot `draw` as `step` of its draw pair,
    /// through `mode`'s pipelines: one draw per material span, from the mover
    /// pass's shared geometry. A cutout's holes stay out of its depth, so what
    /// is behind shows through them; glass is as solid as any span, whatever
    /// its texture's alpha. Group 0 (camera) must be set by the caller; this
    /// sets the instances and each span's world material, which the shared
    /// layout needs bound for both steps.
    pub(super) fn record_ghost(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        brush: &KinematicLevelState,
        materials: &[GpuMaterial],
        draw: u32,
        mode: GhostTransparency,
        step: GhostDrawStep,
    ) {
        let Some(draw) = self.draws.get(draw as usize) else {
            return;
        };
        let Some(spans) = brush.material_spans(draw.mover_id) else {
            return;
        };
        pass.set_pipeline(self.pipelines.for_step(mode, step));
        pass.set_bind_group(2, &self.instance_bind_group, &[]);
        pass.set_vertex_buffer(0, brush.shared_vertex_buffer().slice(..));
        pass.set_index_buffer(
            brush.shared_index_buffer().slice(..),
            wgpu::IndexFormat::Uint32,
        );
        let instances = draw.instance_index..draw.instance_index + 1;
        let mut cutting = false;
        for span in spans {
            let cuts = span.cutout && step == GhostDrawStep::Depth;
            if cuts != cutting {
                let pipeline = if cuts {
                    let Some(cutout_depth) = self.cutouts.for_mode(mode) else {
                        debug_assert!(false, "a level build prepares its cutout movers' ghosts");
                        return;
                    };
                    cutout_depth
                } else {
                    self.pipelines.for_step(mode, step)
                };
                pass.set_pipeline(pipeline);
                cutting = cuts;
            }
            let material = GpuMaterial::or_placeholder(materials, span.material_index);
            pass.set_bind_group(1, &material.bind_group, &[]);
            pass.draw_indexed(span.indices, 0, instances.clone());
        }
    }
}

fn create_instance_buffer(device: &GpuDevice, capacity: usize) -> GpuBuffer {
    let _claim = postretro_memory::family(postretro_memory::Family::WorldGeometry);
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("Kinematic Ghost Instance Buffer"),
        size: (capacity * KINEMATIC_GHOST_INSTANCE_SIZE) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_instance_bind_group(
    device: &GpuDevice,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Kinematic Ghost Instance Bind Group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

#[cfg(test)]
#[path = "kinematic_ghost_tests.rs"]
pub(crate) mod tests;
