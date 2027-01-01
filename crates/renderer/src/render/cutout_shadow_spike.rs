// Spike, not to ship: the holed faces of movers drawn into live shadow maps.
// See: context/plans/drafts/shadows-through-cutouts/live-experiment.md

use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec4;

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuDevice, GpuMaterial};

use super::kinematic_brush::{KinematicBrushPass, KinematicLevelState};
use super::pipeline_layout::{
    TIMING_PAIR_DYNAMIC_CUBE_DEPTH, TIMING_PAIR_DYNAMIC_SPOT_DEPTH, TIMING_PAIR_SPIKE_CUBE_FIRST,
    TIMING_PAIR_SPIKE_SPOT_FIRST,
};
use super::rigid_occluder_depth::{MoverOccluderAabb, mover_occluders_in_cone};

const SHADER_SOURCE: &str = include_str!("../shaders/cutout_shadow_spike.wgsl");

/// `off`, `solid`, `near`, `both` (the default) or `blocks`.
const SWITCH: &str = "POSTRETRO_SPIKE_CUTOUT_SHADOWS";

/// Frames each setting holds in a `blocks` run.
const BLOCK_FRAMES: u64 = 240;

/// The settings a `blocks` run times. `SolidA` and `SolidB` are one setting
/// entered twice: their difference is the noise.
const ARMS: [(Draw, &str); 4] = [
    (Draw::Solid, "solid_a"),
    (Draw::HolesNear, "holes_near"),
    (Draw::HolesBoth, "holes_both"),
    (Draw::Solid, "solid_b"),
];

/// Every ordered pair of different arms is a neighbour once in these four
/// rows, so what one block leaves behind falls on all arms alike.
const ORDER: [[usize; 4]; 4] = [[0, 1, 3, 2], [1, 2, 0, 3], [2, 3, 1, 0], [3, 0, 2, 1]];

/// The arms' pass timing labels, spot then cube, in `ARMS` order.
pub(super) const SPOT_LABELS: [&str; 4] = [
    "dynamic_spot_depth_upper.solid_a",
    "dynamic_spot_depth_upper.holes_near",
    "dynamic_spot_depth_upper.holes_both",
    "dynamic_spot_depth_upper.solid_b",
];
pub(super) const CUBE_LABELS: [&str; 4] = [
    "dynamic_cube_depth_upper.solid_a",
    "dynamic_cube_depth_upper.holes_near",
    "dynamic_cube_depth_upper.holes_both",
    "dynamic_cube_depth_upper.solid_b",
];

/// How a mover's holed faces enter the shadow maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Draw {
    /// Not at all: the engine before this spike.
    Off,
    /// Through the opaque movers' own pipeline, holes ignored.
    Solid,
    /// Holes tested, back faces culled.
    HolesNear,
    /// Holes tested, nothing culled.
    HolesBoth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switch {
    Fixed(Draw),
    Blocks,
}

impl Switch {
    fn from_env() -> Self {
        match std::env::var(SWITCH).as_deref() {
            Ok("off") => Self::Fixed(Draw::Off),
            Ok("solid") => Self::Fixed(Draw::Solid),
            Ok("near") => Self::Fixed(Draw::HolesNear),
            Ok("both") | Err(_) => Self::Fixed(Draw::HolesBoth),
            Ok("blocks") => Self::Blocks,
            Ok(other) => panic!("{SWITCH}={other:?} is none of off, solid, near, both, blocks"),
        }
    }
}

pub(crate) struct CutoutShadowSpike {
    near: wgpu::RenderPipeline,
    both: wgpu::RenderPipeline,
    switch: Switch,
    /// Shadow frames recorded: a `blocks` run's clock.
    frame: AtomicU64,
}

impl CutoutShadowSpike {
    pub(crate) fn new(
        device: &GpuDevice,
        shadow_depth_format: wgpu::TextureFormat,
        light_space_layout: &wgpu::BindGroupLayout,
        instance_transform_layout: &wgpu::BindGroupLayout,
        material_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cutout Shadow Spike Shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cutout Shadow Spike Pipeline Layout"),
            bind_group_layouts: &[
                Some(light_space_layout),
                Some(instance_transform_layout),
                Some(material_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = |label, cull_mode| {
            device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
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
                    cull_mode,
                    ..Default::default()
                },
                // The opaque movers' depth state, bias included.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: shadow_depth_format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 1.5,
                        clamp: 0.0,
                    },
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
        };
        let switch = Switch::from_env();
        log::warn!("[Cutout shadow spike] {switch:?}");
        Self {
            near: pipeline("Cutout Shadow Near Pipeline", Some(wgpu::Face::Back)),
            both: pipeline("Cutout Shadow Both Pipeline", None),
            switch,
            frame: AtomicU64::new(0),
        }
    }

    /// Whether a mover with holed faces belongs in the shadow passes.
    pub(crate) fn casts(&self) -> bool {
        self.switch != Switch::Fixed(Draw::Off)
    }

    /// The `blocks` arm this frame draws, as an index into `ARMS`.
    fn arm(&self) -> Option<usize> {
        let block = self.frame.load(Ordering::Relaxed) / BLOCK_FRAMES;
        (self.switch == Switch::Blocks)
            .then(|| ORDER[(block / 4 % 4) as usize][(block % 4) as usize])
    }

    fn draw(&self) -> Draw {
        match self.switch {
            Switch::Fixed(draw) => draw,
            Switch::Blocks => self.arm().map_or(Draw::Off, |arm| ARMS[arm].0),
        }
    }

    /// Step a `blocks` run's clock. Once a frame, after the last shadow pass.
    pub(crate) fn end_frame(&self) {
        self.frame.fetch_add(1, Ordering::Relaxed);
    }

    /// The timing pair this frame's spot loop writes.
    pub(crate) fn spot_pair(&self) -> usize {
        self.arm().map_or(TIMING_PAIR_DYNAMIC_SPOT_DEPTH, |arm| {
            TIMING_PAIR_SPIKE_SPOT_FIRST + arm
        })
    }

    /// The timing pair this frame's cube loop writes.
    pub(crate) fn cube_pair(&self) -> usize {
        self.arm().map_or(TIMING_PAIR_DYNAMIC_CUBE_DEPTH, |arm| {
            TIMING_PAIR_SPIKE_CUBE_FIRST + arm
        })
    }

    /// The label of this frame's spot entity depth pass: the arm's in a
    /// `blocks` run, so a Metal trace can tell them apart.
    pub(crate) fn spot_pass_label(&self, usual: &'static str) -> &'static str {
        self.arm().map_or(usual, |arm| SPOT_LABELS[arm])
    }

    /// [`Self::spot_pass_label`] for a cube face.
    pub(crate) fn cube_pass_label(&self, usual: &'static str) -> &'static str {
        self.arm().map_or(usual, |arm| CUBE_LABELS[arm])
    }

    /// Draw the holed faces of every mover in the cone. Returns how many
    /// movers drew.
    #[allow(clippy::too_many_arguments)] // Mirrors `record_kinematic_movers`.
    pub(crate) fn record(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        solid: &wgpu::RenderPipeline,
        kinematic_brush: &KinematicBrushPass,
        kinematic_level: &KinematicLevelState,
        materials: &[GpuMaterial],
        mover_aabbs: &[MoverOccluderAabb],
        light_space_bind_group: &wgpu::BindGroup,
        dynamic_offset: u32,
        cone_planes: &[Vec4; 6],
    ) -> u32 {
        let draw = self.draw();
        let pipeline = match draw {
            Draw::Off => return 0,
            Draw::Solid => solid,
            Draw::HolesNear => &self.near,
            Draw::HolesBoth => &self.both,
        };
        let mut submitted = 0;
        for mover in mover_occluders_in_cone(mover_aabbs, cone_planes) {
            let Some(index) = kinematic_level.mover_draw_index_for_mover_id(mover.mover_id) else {
                continue;
            };
            let Some(active) = kinematic_brush.active_draw_for_mover_draw_index(index) else {
                continue;
            };
            let mut spans = kinematic_level.holed_shadow_spans(index).peekable();
            if spans.peek().is_none() {
                continue;
            }
            if submitted == 0 {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, light_space_bind_group, &[dynamic_offset]);
                pass.set_bind_group(1, kinematic_brush.instance_transform_bind_group(), &[]);
                pass.set_vertex_buffer(0, kinematic_level.shared_vertex_buffer().slice(..));
                pass.set_index_buffer(
                    kinematic_level.shared_index_buffer().slice(..),
                    wgpu::IndexFormat::Uint32,
                );
            }
            for span in spans {
                if draw != Draw::Solid {
                    let material = GpuMaterial::or_placeholder(materials, span.material_index);
                    pass.set_bind_group(2, &material.bind_group, &[]);
                }
                pass.draw_indexed(
                    span.indices,
                    0,
                    active.instance_index..active.instance_index + 1,
                );
            }
            submitted += 1;
        }
        submitted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutout_shadow_spike_wgsl_passes_naga_validation() {
        let module = naga::front::wgsl::parse_str(SHADER_SOURCE).expect("must parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("must pass naga validation");
    }

    #[test]
    fn every_arm_follows_every_other_once() {
        let mut pairs: Vec<_> = ORDER
            .iter()
            .flat_map(|row| row.windows(2).map(|pair| (pair[0], pair[1])))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        assert_eq!(pairs.len(), 12);
    }
}
