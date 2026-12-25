// Renderer-owned draw path for PRL-loaded kinematic brush movers.
// See: context/lib/rendering_pipeline.md §7.2, §7.3

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};
use std::collections::HashMap;

use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};
use postretro_render_cpu::frame_uniforms::SpecularStyle;
use postretro_render_cpu::planar_reflection::aabb_in_planes;
use postretro_render_data::cone_frustum::Aabb;

use super::glossy_floor::ColourOutputs;
use super::*;
pub(crate) use beauty::MoverBeautyPipelines;
use beauty::beauty_pipeline;
#[cfg(test)]
pub(crate) use beauty::{beauty_fragment_entry, highlight_free_fragment_entry};
use panes::MoverPane;
pub(crate) use see_through::SeeThroughMoverPipelines;
#[cfg(test)]
pub(crate) use see_through::{cutout_fragment_entry, glass_fragment_entry, glass_mover_source};
use surface_runs::ClassedFaces;

const INSTANCE_ENTRY_SIZE: usize = 64;
const KINEMATIC_LIGHT_PARAMS_SIZE: usize = 32;
#[cfg(test)]
const KINEMATIC_BIND_GROUP_COUNT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KinematicMoverInstance {
    pub mover_id: u32,
    pub transform: glam::Mat4,
}

/// The group-2 light params `build_light_params_bytes` serializes.
#[derive(Clone, Copy)]
struct KinematicLightParams {
    light_count: u32,
    time: f32,
    light_term_mask: u32,
    ambient_floor: f32,
    dynamic_light_count: u32,
    /// Descriptor-bearing prefix: dynamic tier plus section-45 animated tail.
    scripted_light_count: u32,
    indirect_scale: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MaterialRange {
    material_index: usize,
    index_start: u32,
    index_count: u32,
}

impl MaterialRange {
    fn material<'a>(&self, materials: &'a [GpuMaterial]) -> &'a GpuMaterial {
        materials
            .get(self.material_index)
            .or_else(|| materials.first())
            .expect("renderer always keeps a placeholder material bind group")
    }

    fn indices(&self) -> std::ops::Range<u32> {
        self.index_start..self.index_start + self.index_count
    }

    /// Draw it for the instance at `instance_index`, its material at group 1.
    fn record_range(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        materials: &[GpuMaterial],
        instance_index: u32,
    ) {
        pass.set_bind_group(1, &self.material(materials).bind_group, &[]);
        pass.draw_indexed(self.indices(), 0, instance_index..instance_index + 1);
    }
}

/// One uploaded mover's draws, by the class of the texture each face wears.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UploadedMoverDraw {
    mover_id: u32,
    opaque_ranges: Vec<MaterialRange>,
    cutout_ranges: Vec<MaterialRange>,
    /// Its glass, for a pass that draws a mover whole (its ghost). The scene
    /// draws glass a face at a time, from the level's `panes`.
    glass_ranges: Vec<MaterialRange>,
    /// Its opaque faces for a depth pass: one span over the whole mover when
    /// no face is see-through.
    opaque_runs: Vec<MoverIndexRange>,
    /// Its opaque and cutout faces: all it writes depth for.
    solid_runs: Vec<MoverIndexRange>,
    /// What it draws into a light's shadow: `opaque_runs` unless a brush is
    /// see-through.
    shadow_runs: Vec<MoverIndexRange>,
}

/// A span of the shared index buffer that a pass binding no material draws in
/// one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MoverIndexRange {
    pub(crate) index_start: u32,
    pub(crate) index_count: u32,
}

/// One material's span of a mover ([`KinematicLevelState::material_spans`]).
pub(super) struct MoverMaterialSpan {
    /// The world material the span binds.
    pub(super) material_index: usize,
    pub(super) indices: std::ops::Range<u32>,
    /// Whether its texture has holes to cut.
    pub(super) cutout: bool,
}

/// One active mover's dense transform-buffer index. `mover_draw_index` is the
/// stable key for geometry metadata; it deliberately is not the game-side
/// mover id, which the depth recorder resolves through `KinematicBrushPass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ActiveMoverDraw {
    pub(crate) mover_draw_index: usize,
    pub(crate) instance_index: u32,
}

/// The mover pass's renderer-lifetime half: pipeline, layouts, the per-frame
/// instance buffer and draw lists. Mover geometry and its light groups are a
/// level's (`KinematicLevelState`).
pub(crate) struct KinematicBrushPass {
    /// One beauty pipeline per specular style, both built here at full init,
    /// so a style change compiles nothing (rendering_pipeline.md §4, Style
    /// transport).
    beauty_pipelines: MoverBeautyPipelines,
    /// Depth-only `vs_depth` pipeline recorded into a view's depth pre-pass.
    depth_pipeline: wgpu::RenderPipeline,
    /// The module and layout `depth_pipeline` builds from: the clip path a
    /// coverage pipeline (`coverage.rs`) shares, so they cannot drift.
    clip_module: wgpu::ShaderModule,
    clip_layout: wgpu::PipelineLayout,
    /// The pipelines cutout and glass faces draw through, built by the first
    /// level that needs them. A level build holds a handle too.
    see_through: std::sync::Arc<SeeThroughMoverPipelines>,
    instance_buffer: GpuBuffer,
    instance_capacity: usize,
    instance_bind_group_layout: wgpu::BindGroupLayout,
    instance_bind_group: wgpu::BindGroup,
    light_bind_group_layout: wgpu::BindGroupLayout,
    /// Whether this frame's mirror draws read the mirror's light records.
    mirror_light_records: bool,
    light_params_buffer: GpuBuffer,
    cube_array_supported: bool,
    /// Every present mover transform, including camera-PVS-culled shadow casters.
    active_draws: Vec<ActiveMoverDraw>,
    active_draw_lookup: HashMap<usize, ActiveMoverDraw>,
    /// Camera-visible subset of `active_draws` for the beauty pass.
    beauty_draws: Vec<ActiveMoverDraw>,
    instance_bytes: Vec<u8>,
    /// The style each `record_draws` bound, per view, in record order: what
    /// tests read to prove which pipeline drew.
    #[cfg(test)]
    bound_styles: std::sync::Mutex<Vec<(MoverViewKind, SpecularStyle)>>,
    /// The output form each `record_draws` bound, in record order.
    #[cfg(test)]
    bound_outputs: std::sync::Mutex<Vec<ColourOutputs>>,
    /// What [`Self::beauty_variant`] rebuilds the beauty pipelines over.
    #[cfg(test)]
    beauty_layout: wgpu::PipelineLayout,
    #[cfg(test)]
    depth_format: wgpu::TextureFormat,
}

/// One level's mover geometry, its lookups, and the group-2 light bind
/// groups over that level's light buffers. Lives in the level's resource set.
pub(crate) struct KinematicLevelState {
    vertex_buffer: GpuBuffer,
    index_buffer: GpuBuffer,
    index_count: u32,
    movers: Vec<UploadedMoverDraw>,
    mover_lookup: HashMap<u32, usize>,
    /// Every mover's glass faces, one sorted unit each, by mover then face.
    panes: Vec<MoverPane>,
    /// Each uploaded mover's local geometry bounds, parallel to `movers`: a
    /// ghost of it sorts among the frame's ghosts by these bounds under its
    /// model transform.
    mover_bounds: Vec<Aabb>,
    /// Every uploaded mover's triangles in its local space, three positions
    /// each (36 bytes a triangle), one mover's after another; each mover's
    /// span is parallel to `movers`. CPU-only: the ghost sort asks which of a
    /// carrying mover's surfaces lie between the eye and its rider. Replaced
    /// at its exact size on every geometry install.
    mover_triangles: Vec<[glam::Vec3; 3]>,
    mover_triangle_spans: Vec<std::ops::Range<usize>>,
    /// Group 2 over this level's light buffers, main view and mirror.
    light_groups: LevelLightGroups,
}

const SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/kinematic_brush.wgsl"),
    "\n",
    include_str!("../shaders/material_shading.wgsl"),
    "\n",
    include_str!("../shaders/sh_indirection.wgsl"),
    "\n",
    include_str!("../shaders/sh_sample.wgsl"),
    "\n",
    include_str!("../shaders/curve_eval.wgsl"),
    "\n",
    include_str!("../shaders/light_falloff.wgsl"),
    "\n",
    include_str!("../shaders/light_eval.wgsl"),
    "\n",
    include_str!("../shaders/shadow_sample.wgsl"),
    "\n",
    include_str!("../shaders/shadow_sample_static_cache.wgsl"),
    "\n",
    // Surface Depth shares ONE march with the static world forward pass; see
    // the snippet inventory in `pipeline_layout.rs`.
    include_str!("../shaders/surface_depth.wgsl"),
    "\n",
);

/// The mover pass's composed WGSL, for GPU-free shader-contract tests. The
/// Surface Depth parity test reads it here so it compares the REAL composed
/// source rather than a second hand-maintained concat.
#[cfg(test)]
pub(crate) fn composed_shader_source() -> &'static str {
    SHADER_SOURCE
}

fn shader_source(cube_array_supported: bool) -> std::borrow::Cow<'static, str> {
    if cube_array_supported {
        std::borrow::Cow::Borrowed(SHADER_SOURCE)
    } else {
        std::borrow::Cow::Owned(crate::render::strip_point_shadow_cube(SHADER_SOURCE))
    }
}

fn build_instance_entry(model: glam::Mat4) -> [u8; INSTANCE_ENTRY_SIZE] {
    let mut bytes = [0u8; INSTANCE_ENTRY_SIZE];
    for (i, value) in model.to_cols_array().iter().enumerate() {
        let offset = i * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
    }
    bytes
}

/// Serialize the 32-byte uniform row shared with `KinematicLightParams` in
/// `kinematic_brush.wgsl`. The dynamic-tier count sits at byte 16, the
/// descriptor-bearing dynamic-plus-animated count at byte 20; bytes 28..32
/// are padding. The specular style picks a pipeline instead of riding here.
fn build_light_params_bytes(params: KinematicLightParams) -> [u8; KINEMATIC_LIGHT_PARAMS_SIZE] {
    let mut bytes = [0u8; KINEMATIC_LIGHT_PARAMS_SIZE];
    bytes[0..4].copy_from_slice(&params.light_count.to_ne_bytes());
    bytes[4..8].copy_from_slice(&params.time.to_ne_bytes());
    bytes[8..12].copy_from_slice(&params.light_term_mask.to_ne_bytes());
    bytes[12..16].copy_from_slice(&params.ambient_floor.to_ne_bytes());
    bytes[16..20].copy_from_slice(&params.dynamic_light_count.to_ne_bytes());
    bytes[20..24].copy_from_slice(&params.scripted_light_count.to_ne_bytes());
    bytes[24..28].copy_from_slice(&params.indirect_scale.to_ne_bytes());
    bytes
}

fn light_bind_group_layout_entries(cube_array_supported: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    let storage_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let mut entries = vec![
        storage_entry(0),
        storage_entry(1),
        storage_entry(2),
        storage_entry(3),
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(KINEMATIC_LIGHT_PARAMS_SIZE as u64),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(
                    crate::lighting::spot_shadow::LIGHT_SPACE_MATRICES_SIZE,
                ),
            },
            count: None,
        },
    ];
    if cube_array_supported {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 8,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::CubeArray,
                multisampled: false,
            },
            count: None,
        });
    }
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 9,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    });
    if cube_array_supported {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 10,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::CubeArray,
                multisampled: false,
            },
            count: None,
        });
    }
    entries
}

/// Group 3: the frame's per-instance model transforms.
fn instance_bind_group_layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn pack_vertex(
    vertex: &postretro_level_format::geometry::Vertex,
) -> postretro_render_data::geometry::WorldVertex {
    postretro_render_data::geometry::WorldVertex {
        position: vertex.position,
        base_uv: vertex.uv,
        normal_oct: vertex.normal_oct,
        tangent_packed: vertex.tangent_packed,
        lightmap_uv: vertex.lightmap_uv,
        lightmap_block: vertex.lightmap_block,
        // Movers never sample the animated lightmap atlas.
        animated_block: 0,
    }
}

/// One triangle's local positions; `None` when an index falls past the
/// mover's vertices.
fn triangle_positions(
    vertices: &[postretro_level_format::geometry::Vertex],
    corners: &[u32],
) -> Option<[glam::Vec3; 3]> {
    let position = |slot: usize| {
        let vertex = vertices.get(*corners.get(slot)? as usize)?;
        Some(glam::Vec3::from_array(vertex.position))
    };
    Some([position(0)?, position(1)?, position(2)?])
}

fn material_index(texture_index: u32, material_count: usize) -> usize {
    if texture_index == postretro_level_format::geometry::NO_TEXTURE {
        return 0;
    }
    let index = texture_index as usize;
    if index < material_count { index } else { 0 }
}

const MOVER_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] = [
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
        shader_location: 3,
        format: wgpu::VertexFormat::Uint16x2,
    },
];

/// One vertex layout and primitive state for the mover depth and colour
/// pipelines, so both rasterize the same triangles with the same culling.
fn mover_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: postretro_render_data::geometry::WorldVertex::STRIDE as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &MOVER_VERTEX_ATTRIBUTES,
    }
}

fn mover_primitive_state() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: wgpu::PrimitiveTopology::TriangleList,
        front_face: wgpu::FrontFace::Ccw,
        cull_mode: Some(wgpu::Face::Back),
        ..Default::default()
    }
}

/// Which view a mover recording serves. Depth and colour recording for a
/// view walk the same [`KinematicBrushPass::view_draws`] list, so a mover in
/// one is in the other: one missing from the depth leaves a hole under the
/// colour draw's `Equal` test, one missing from the colour leaves an unshaded
/// depth silhouette.
#[derive(Clone, Copy)]
pub(crate) enum MoverView {
    /// The main camera: every camera-visible mover.
    Main,
    /// The planar mirror: the camera-visible movers whose world bounds reach
    /// the mirror's cull frustum and its clip plane's upper side.
    Mirror {
        cull_planes: [glam::Vec4; 6],
        clip_plane: glam::Vec4,
    },
}

/// A [`MoverView`] without its cull data, as the bound-style report names it.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoverViewKind {
    Main,
    Mirror,
}

impl KinematicBrushPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &GpuDevice,
        depth_format: wgpu::TextureFormat,
        camera_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        sh_volume_bgl: &wgpu::BindGroupLayout,
        cube_array_supported: bool,
    ) -> Self {
        let source = shader_source(cube_array_supported);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Brush Shader"),
            source: wgpu::ShaderSource::Wgsl(source.as_ref().into()),
        });

        let light_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Kinematic Brush Light BGL (group 2)"),
                entries: &light_bind_group_layout_entries(cube_array_supported),
            });
        let instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Kinematic Brush Instance BGL"),
                entries: &[instance_bind_group_layout_entry()],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Kinematic Brush Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),
                Some(material_bgl),
                Some(&light_bind_group_layout),
                Some(&instance_bind_group_layout),
                Some(sh_volume_bgl),
            ],
            immediate_size: 0,
        });

        let highlight_free_format = super::glossy_floor::highlight_free_format(device.features());
        let beauty_pipelines = MoverBeautyPipelines::new(|style, outputs| {
            beauty_pipeline(
                device,
                &pipeline_layout,
                &shader,
                depth_format,
                style,
                outputs,
                highlight_free_format,
            )
        });
        // Vertex-only, from the colour shader's own module so the two clip
        // paths cannot drift: camera and instance transforms only.
        let depth_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Kinematic Brush Depth Pipeline Layout"),
                bind_group_layouts: &[
                    Some(camera_bgl),
                    None,
                    None,
                    Some(&instance_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let depth_pipeline = device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Kinematic Brush Depth Pipeline"),
            layout: Some(&depth_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_depth"),
                buffers: &[Some(mover_vertex_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: mover_primitive_state(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Kinematic Brush Instance Buffer"),
            size: INSTANCE_ENTRY_SIZE as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instance_bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Kinematic Brush Instance Bind Group"),
            layout: &instance_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: instance_buffer.as_entire_binding(),
            }],
        });
        let light_params_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Kinematic Brush Light Params"),
            size: KINEMATIC_LIGHT_PARAMS_SIZE as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let see_through = std::sync::Arc::new(SeeThroughMoverPipelines::new(
            device,
            &pipeline_layout,
            [camera_bgl, material_bgl, &instance_bind_group_layout],
            &shader,
            depth_format,
            cube_array_supported,
        ));

        Self {
            beauty_pipelines,
            depth_pipeline,
            see_through,
            clip_module: shader,
            clip_layout: depth_pipeline_layout,
            instance_buffer,
            instance_capacity: 1,
            instance_bind_group_layout,
            instance_bind_group,
            light_bind_group_layout,
            mirror_light_records: false,
            light_params_buffer,
            cube_array_supported,
            active_draws: Vec::new(),
            active_draw_lookup: HashMap::new(),
            beauty_draws: Vec::new(),
            instance_bytes: Vec::new(),
            #[cfg(test)]
            bound_styles: std::sync::Mutex::new(Vec::new()),
            #[cfg(test)]
            bound_outputs: std::sync::Mutex::new(Vec::new()),
            #[cfg(test)]
            beauty_layout: pipeline_layout,
            #[cfg(test)]
            depth_format,
        }
    }

    /// Drop the per-frame draw lists, which index the previous level's
    /// movers. Every level install and release starts here; allocates nothing.
    pub(crate) fn clear_frame_draws(&mut self) {
        self.active_draws.clear();
        self.active_draw_lookup.clear();
        self.beauty_draws.clear();
        self.instance_bytes.clear();
    }
}

impl KinematicLevelState {
    /// Upload one level's mover geometry beside the light groups built over
    /// its light buffers. `surfaces` is the level's texture table.
    pub(crate) fn install(
        device: &GpuDevice,
        geometry: Option<&postretro_level_loader::KinematicGeometry>,
        material_count: usize,
        surfaces: &[TextureSurface],
        light_groups: LevelLightGroups,
    ) -> Self {
        let level_movers = geometry.map_or(&[][..], |geometry| geometry.movers.as_slice());
        let mut movers = Vec::new();
        let mut mover_lookup = HashMap::new();
        let mut panes = Vec::new();
        let mut mover_bounds = Vec::new();
        let mut mover_triangles = Vec::new();
        mover_triangles.reserve_exact(
            level_movers
                .iter()
                .filter(|mover| !mover.vertices.is_empty())
                .map(|mover| mover.indices.len() / 3)
                .sum(),
        );
        let mut mover_triangle_spans = Vec::new();

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for mover in level_movers {
            if mover.vertices.is_empty() || mover.indices.is_empty() {
                continue;
            }

            let vertex_base = vertices.len() as u32;
            let index_base = indices.len() as u32;
            vertices.extend(mover.vertices.iter().map(pack_vertex));
            indices.extend(mover.indices.iter().map(|index| vertex_base + *index));

            let faces = ClassedFaces::new(
                &mover.indices,
                &mover.face_meta,
                surfaces,
                material_count,
                index_base,
            );
            let draw_index = movers.len();
            mover_lookup.insert(mover.mover_id, draw_index);
            panes::collect(
                &mut panes,
                draw_index,
                &mover.vertices,
                &mover.indices,
                &faces,
                index_base,
            );
            movers.push(UploadedMoverDraw {
                mover_id: mover.mover_id,
                opaque_ranges: faces.material_ranges(SurfaceClass::Opaque),
                cutout_ranges: faces.material_ranges(SurfaceClass::Cutout),
                glass_ranges: faces.material_ranges(SurfaceClass::Translucent),
                opaque_runs: faces.opaque_runs(),
                solid_runs: faces.solid_runs(),
                shadow_runs: faces.shadow_runs(),
            });
            let (min, max) = mover.vertices.iter().fold(
                (glam::Vec3::INFINITY, glam::Vec3::NEG_INFINITY),
                |(min, max), vertex| {
                    let position = glam::Vec3::from_array(vertex.position);
                    (min.min(position), max.max(position))
                },
            );
            mover_bounds.push(Aabb { min, max });
            let first = mover_triangles.len();
            for corners in mover.indices.as_chunks::<3>().0 {
                if let Some(triangle) = triangle_positions(&mover.vertices, corners) {
                    mover_triangles.push(triangle);
                }
            }
            mover_triangle_spans.push(first..mover_triangles.len());
        }

        // The buffers come last, from the packed arrays: a level that
        // uploaded no mover binds the one-element placeholders instead.
        let (vertex_buffer, index_buffer, index_count) =
            if vertices.is_empty() || indices.is_empty() {
                let (vertex_buffer, index_buffer) = empty_geometry_buffers(device);
                (vertex_buffer, index_buffer, 0)
            } else {
                let vertex_bytes = cast_world_vertices_to_bytes(&vertices);
                let index_bytes = bytemuck_cast_slice_u32(&indices);
                let vertex_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Kinematic Brush Vertex Buffer"),
                    contents: &vertex_bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let index_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Kinematic Brush Index Buffer"),
                    contents: &index_bytes,
                    usage: wgpu::BufferUsages::INDEX,
                });
                (vertex_buffer, index_buffer, indices.len() as u32)
            };
        Self {
            vertex_buffer,
            index_buffer,
            index_count,
            movers,
            mover_lookup,
            panes,
            mover_bounds,
            mover_triangles,
            mover_triangle_spans,
            light_groups,
        }
    }

    /// Replace this level's mover geometry, every texture opaque, keeping its
    /// light groups: a test seam for fixtures that add movers to an installed
    /// level.
    #[cfg(test)]
    pub(crate) fn replace_geometry(
        &mut self,
        device: &GpuDevice,
        geometry: &postretro_level_loader::KinematicGeometry,
        material_count: usize,
    ) {
        self.replace_geometry_wearing(device, geometry, material_count, &[]);
    }

    /// [`Self::replace_geometry`] with the level's texture table `surfaces`.
    /// The caller prepares the pipelines its classes need, as a level build
    /// does ([`SeeThroughMoverPipelines::prepare`]).
    #[cfg(test)]
    pub(crate) fn replace_geometry_wearing(
        &mut self,
        device: &GpuDevice,
        geometry: &postretro_level_loader::KinematicGeometry,
        material_count: usize,
        surfaces: &[TextureSurface],
    ) {
        let light_groups = LevelLightGroups {
            light: self.light_groups.light.clone(),
            mirror: self.light_groups.mirror.clone(),
        };
        *self = Self::install(
            device,
            Some(geometry),
            material_count,
            surfaces,
            light_groups,
        );
    }

    /// Shared position-bearing vertex buffer. The rigid depth path consumes
    /// only location 0 while retaining this buffer's world-vertex stride.
    pub(crate) fn shared_vertex_buffer(&self) -> &GpuBuffer {
        &self.vertex_buffer
    }

    /// Shared geometry index buffer used by both mover beauty and depth draws.
    pub(crate) fn shared_index_buffer(&self) -> &GpuBuffer {
        &self.index_buffer
    }

    /// One uploaded mover's geometry bounds, in the space its model matrix
    /// maps from. `None` for a mover id this level did not upload.
    pub(super) fn mover_bounds(&self, mover_id: u32) -> Option<Aabb> {
        Some(self.mover_bounds[*self.mover_lookup.get(&mover_id)?])
    }

    /// One uploaded mover's triangles, in the space its model matrix maps
    /// from; empty for a mover id this level did not upload.
    pub(super) fn mover_triangles(&self, mover_id: u32) -> &[[glam::Vec3; 3]] {
        let span = self
            .mover_lookup
            .get(&mover_id)
            .and_then(|&draw_index| self.mover_triangle_spans.get(draw_index));
        match span {
            Some(span) => self.mover_triangles.get(span.clone()).unwrap_or(&[]),
            None => &[],
        }
    }

    /// Resolve a game-side mover id through this level's uploaded mover list
    /// to the draw index that keys active instances and shadow runs.
    pub(crate) fn mover_draw_index_for_mover_id(&self, mover_id: u32) -> Option<usize> {
        self.mover_lookup.get(&mover_id).copied()
    }

    /// One uploaded mover's per-material index spans in the shared index
    /// buffer, every class of texture: what a draw path that binds world
    /// materials itself (the ghost pass) records per instance. Cutouts come
    /// after the opaque spans and glass last. `None` for a mover id this level
    /// did not upload.
    pub(super) fn material_spans(
        &self,
        mover_id: u32,
    ) -> Option<impl Iterator<Item = MoverMaterialSpan> + '_> {
        fn spans(
            ranges: &[MaterialRange],
            cutout: bool,
        ) -> impl Iterator<Item = MoverMaterialSpan> + '_ {
            ranges.iter().map(move |range| MoverMaterialSpan {
                material_index: range.material_index,
                indices: range.indices(),
                cutout,
            })
        }
        let mover = &self.movers[*self.mover_lookup.get(&mover_id)?];
        Some(
            spans(&mover.opaque_ranges, false)
                .chain(spans(&mover.cutout_ranges, true))
                .chain(spans(&mover.glass_ranges, false)),
        )
    }
}

/// The one-vertex, one-index placeholder buffers a level without movers
/// binds, so the mover vertex and index slots are never empty.
fn empty_geometry_buffers(device: &GpuDevice) -> (GpuBuffer, GpuBuffer) {
    let vertex_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Kinematic Brush Vertex Buffer"),
        contents: &[0u8; postretro_render_data::geometry::WorldVertex::STRIDE],
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Kinematic Brush Index Buffer"),
        contents: &[0u8; 4],
        usage: wgpu::BufferUsages::INDEX,
    });
    (vertex_buffer, index_buffer)
}

impl KinematicBrushPass {
    /// Layout for the uploaded per-instance model transforms. The rigid depth
    /// pipeline keeps it at group 1, separate from the beauty path's group 3.
    pub(crate) fn instance_transform_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.instance_bind_group_layout
    }

    /// Existing per-instance model-transform binding populated by
    /// [`Self::upload_instances`] before shadow recording.
    pub(crate) fn instance_transform_bind_group(&self) -> &wgpu::BindGroup {
        &self.instance_bind_group
    }

    /// Dense all-present mover instances, keyed by `mover_draw_index` rather
    /// than the game-side mover id. Shadow depth reads this list; beauty draws
    /// use the camera-visible subset held separately.
    pub(crate) fn active_draws(&self) -> &[ActiveMoverDraw] {
        &self.active_draws
    }

    /// Resolve an active transform-buffer record by its geometry draw index.
    /// External mover ids must first pass through [`Self::mover_draw_index_for_mover_id`].
    pub(crate) fn active_draw_for_mover_draw_index(
        &self,
        mover_draw_index: usize,
    ) -> Option<ActiveMoverDraw> {
        self.active_draw_lookup.get(&mover_draw_index).copied()
    }

    /// The group-2 layout and params buffer a level's mover light groups
    /// build over (`LightGroupLayout::light_bind_groups`), cloned so a level
    /// build on any thread builds them.
    pub(crate) fn light_group_layout(&self) -> crate::render::mesh_pass::LightGroupLayout {
        crate::render::mesh_pass::LightGroupLayout {
            pass: "Kinematic Brush",
            layout: self.light_bind_group_layout.clone(),
            light_params_buffer: self.light_params_buffer.clone(),
            cube_array_supported: self.cube_array_supported,
        }
    }

    /// Whether this frame's mirror draws read the mirror's light records.
    pub(crate) fn set_mirror_light_records(&mut self, mirror: bool) {
        self.mirror_light_records = mirror;
    }

    pub fn upload_instances(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        level: &KinematicLevelState,
        beauty_instances: &[KinematicMoverInstance],
        shadow_instances: &[KinematicMoverInstance],
    ) {
        self.active_draws.clear();
        self.active_draw_lookup.clear();
        self.beauty_draws.clear();
        self.instance_bytes.clear();

        for instance in shadow_instances {
            let Some(&mover_draw_index) = level.mover_lookup.get(&instance.mover_id) else {
                continue;
            };
            let instance_index = (self.instance_bytes.len() / INSTANCE_ENTRY_SIZE) as u32;
            self.instance_bytes
                .extend_from_slice(&build_instance_entry(instance.transform));
            let active_draw = ActiveMoverDraw {
                mover_draw_index,
                instance_index,
            };
            self.active_draws.push(active_draw);
            // A mover id has one external AABB. Keep its first packed instance
            // so the depth recorder preserves the former `iter().find()` behavior
            // if malformed input ever duplicates that id.
            self.active_draw_lookup
                .entry(mover_draw_index)
                .or_insert(active_draw);
        }

        for instance in beauty_instances {
            let Some(&mover_draw_index) = level.mover_lookup.get(&instance.mover_id) else {
                continue;
            };
            let Some(active_draw) = self.active_draw_lookup.get(&mover_draw_index) else {
                continue;
            };
            self.beauty_draws.push(*active_draw);
        }

        if self.instance_bytes.is_empty() {
            return;
        }
        let instance_count = self.instance_bytes.len() / INSTANCE_ENTRY_SIZE;
        if instance_count > self.instance_capacity {
            self.instance_capacity = instance_count.next_power_of_two();
            let _claim = postretro_memory::family(postretro_memory::Family::WorldGeometry);
            self.instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("Kinematic Brush Instance Buffer"),
                size: (self.instance_capacity * INSTANCE_ENTRY_SIZE) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Kinematic Brush Instance Bind Group"),
                layout: &self.instance_bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.instance_buffer.as_entire_binding(),
                }],
            });
        }
        queue.write_buffer(&self.instance_buffer, 0, &self.instance_bytes);
    }

    #[cfg(test)]
    pub(super) fn light_params_buffer_for_test(&self) -> &GpuBuffer {
        &self.light_params_buffer
    }

    /// `indirect_scale` is the snapshot captured with forward group 0, so a
    /// diagnostics change reaches all SH surface consumers on the same frame.
    #[allow(clippy::too_many_arguments)] // Mirrors the fixed group-2 light uniform fields.
    pub fn write_light_params(
        &self,
        queue: &crate::render::uploads::UploadQueue,
        light_count: u32,
        dynamic_light_count: u32,
        scripted_light_count: u32,
        time: f32,
        light_term_mask: u32,
        ambient_floor: f32,
        indirect_scale: f32,
    ) {
        queue.write_buffer(
            &self.light_params_buffer,
            0,
            &build_light_params_bytes(KinematicLightParams {
                light_count,
                dynamic_light_count,
                scripted_light_count,
                time,
                light_term_mask,
                ambient_floor,
                indirect_scale,
            }),
        );
    }

    /// Whether the camera sees a mover that writes depth, so the passes that
    /// write or test it open only when they record something. A mover all of
    /// glass draws in the sorted stage alone.
    pub(crate) fn has_draws(&self, level: &KinematicLevelState) -> bool {
        self.view_draws(level, MoverView::Main).next().is_some()
    }

    /// Whether the camera sees any mover, glass ones included: the frame then
    /// reads the light params.
    pub(crate) fn has_movers_in_view(&self, level: &KinematicLevelState) -> bool {
        level.index_count > 0 && !self.beauty_draws.is_empty()
    }

    /// This frame's movers for `view` that write depth: the one list both
    /// [`Self::record_depth`] and [`Self::record_draws`] walk. Movers the
    /// mirror cannot show (bounds off its cull frustum or wholly below its
    /// clip plane) cost it no vertex work.
    fn view_draws<'a>(
        &'a self,
        level: &'a KinematicLevelState,
        view: MoverView,
    ) -> impl Iterator<Item = &'a ActiveMoverDraw> + 'a {
        let solid = move |active: &&ActiveMoverDraw| {
            level
                .movers
                .get(active.mover_draw_index)
                .is_some_and(|mover| !mover.solid_runs.is_empty())
        };
        self.beauty_draws
            .iter()
            .filter(solid)
            .filter(move |active| match view {
                MoverView::Main => true,
                MoverView::Mirror {
                    cull_planes,
                    clip_plane,
                } => {
                    let local = level.mover_bounds[active.mover_draw_index];
                    self.instance_model(active.instance_index)
                        .is_none_or(|model| {
                            mover_reaches_mirror(local, model, &cull_planes, clip_plane)
                        })
                }
            })
    }

    /// Whether `view` has a mover to draw, so a view's mover passes open
    /// only when they record something.
    pub(crate) fn has_view_draws(&self, level: &KinematicLevelState, view: MoverView) -> bool {
        self.view_draws(level, view).next().is_some()
    }

    /// Append `view`'s mover depth to its open depth pre-pass, after the
    /// static world: every opaque face, then the cutouts, whose holes are cut
    /// here. Glass writes none. The caller binds group 0 (that view's camera).
    pub(crate) fn record_depth(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        level: &KinematicLevelState,
        materials: &[GpuMaterial],
        view: MoverView,
    ) {
        self.record_clip(pass, level, view, &self.depth_pipeline, |mover| {
            &mover.opaque_runs
        });
        self.record_cutout_depth(pass, level, materials, view);
    }

    /// `view`'s mover colour draws, `Equal` against the depth
    /// [`Self::record_depth`] wrote for the same view, through `style`'s
    /// beauty pipeline in the `outputs` form the caller's pass attaches. A
    /// flat cutout shades as an opaque face does, the depth having cut it; one
    /// with relief takes its own copy ([`Self::record_carved_cutouts`]). Glass
    /// waits for the sorted stage ([`Self::record_panes`]).
    /// `style` is the frame's snapshot, taken with group 0, so the main view
    /// and the mirror draw one style. The mirror reads its
    /// own light records (group 2) on a frame a mirror-only light holds a
    /// shadow slot. The caller binds groups 0 and 4, and opens a mirror pass
    /// only when [`Self::has_view_draws`] holds, so a bound-style report is a
    /// view that drew movers.
    pub(crate) fn record_draws(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        level: &KinematicLevelState,
        materials: &[GpuMaterial],
        view: MoverView,
        outputs: ColourOutputs,
        style: SpecularStyle,
    ) {
        if !self.has_draws(level) {
            return;
        }
        let mirror_light_records =
            matches!(view, MoverView::Mirror { .. }) && self.mirror_light_records;
        pass.set_pipeline(self.beauty_pipelines.for_style(style, outputs));
        #[cfg(test)]
        self.bound_styles
            .lock()
            .expect("bound_styles")
            .push((view.kind(), style));
        #[cfg(test)]
        self.bound_outputs
            .lock()
            .expect("bound_outputs")
            .push(outputs);
        pass.set_bind_group(2, level.light_groups.select(mirror_light_records), &[]);
        pass.set_bind_group(3, &self.instance_bind_group, &[]);
        pass.set_vertex_buffer(0, level.vertex_buffer.slice(..));
        pass.set_index_buffer(level.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        for active in self.view_draws(level, view) {
            let mover = &level.movers[active.mover_draw_index];
            let flat_cutouts = mover
                .cutout_ranges
                .iter()
                .filter(|range| !range.material(materials).can_march);
            for range in mover.opaque_ranges.iter().chain(flat_cutouts) {
                range.record_range(pass, materials, active.instance_index);
            }
        }
        self.record_carved_cutouts(pass, level, materials, view, outputs, style);
    }

    /// The model transform `upload_instances` packed at `instance_index`.
    fn instance_model(&self, instance_index: u32) -> Option<glam::Mat4> {
        let start = instance_index as usize * INSTANCE_ENTRY_SIZE;
        let bytes = self
            .instance_bytes
            .get(start..start + INSTANCE_ENTRY_SIZE)?;
        let mut cols = [0.0f32; 16];
        for (value, word) in cols.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *value = f32::from_ne_bytes(*word);
        }
        Some(glam::Mat4::from_cols_array(&cols))
    }
}

#[cfg(test)]
impl MoverView {
    fn kind(self) -> MoverViewKind {
        match self {
            MoverView::Main => MoverViewKind::Main,
            MoverView::Mirror { .. } => MoverViewKind::Mirror,
        }
    }
}

#[cfg(test)]
impl KinematicBrushPass {
    /// Every `(view, style)` the beauty records bound since the last take,
    /// in record order.
    pub(crate) fn take_bound_styles(&self) -> Vec<(MoverViewKind, SpecularStyle)> {
        std::mem::take(&mut *self.bound_styles.lock().expect("bound_styles"))
    }

    /// The beauty pipelines, every style and form, rebuilt over the same
    /// layout from `source`, already composed for the adapter's cube-array
    /// support: the test-only variants.
    pub(crate) fn beauty_variant(&self, device: &GpuDevice, source: &str) -> MoverBeautyPipelines {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Kinematic Brush Shader (test variant)"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        MoverBeautyPipelines::new(|style, outputs| {
            self.beauty_pipeline_from(device, &shader, style, outputs)
        })
    }

    /// One beauty pipeline, `style` in form `outputs`, over the production
    /// layout and targets from `shader`: a variant, or an older source the
    /// register screen compiles.
    pub(crate) fn beauty_pipeline_from(
        &self,
        device: &GpuDevice,
        shader: &wgpu::ShaderModule,
        style: SpecularStyle,
        outputs: ColourOutputs,
    ) -> wgpu::RenderPipeline {
        beauty_pipeline(
            device,
            &self.beauty_layout,
            shader,
            self.depth_format,
            style,
            outputs,
            super::glossy_floor::highlight_free_format(device.features()),
        )
    }

    /// Put `pipelines` in the beauty pipelines' place, returning them.
    pub(crate) fn swap_beauty_pipelines(
        &mut self,
        pipelines: MoverBeautyPipelines,
    ) -> MoverBeautyPipelines {
        std::mem::replace(&mut self.beauty_pipelines, pipelines)
    }

    /// The mover shader as the pass composes it for the adapter.
    pub(crate) fn composed_source(&self) -> String {
        shader_source(self.cube_array_supported).into_owned()
    }

    /// The mover shader with its own file, `kinematic_brush.wgsl`, replaced
    /// by `main` and the shared snippets kept, as the pass composes it.
    pub(crate) fn composed_with_main(&self, main: &str) -> String {
        let own = include_str!("../shaders/kinematic_brush.wgsl");
        let composed = self.composed_source();
        assert_eq!(
            composed.matches(own).count(),
            1,
            "the pass composes its own file once"
        );
        composed.replace(own, main)
    }

    /// Every output form the beauty records bound since the last take, in
    /// record order.
    pub(crate) fn take_bound_outputs(&self) -> Vec<ColourOutputs> {
        std::mem::take(&mut *self.bound_outputs.lock().expect("bound_outputs"))
    }
}

/// Whether a mover with local bounds `local` under `model` can show in the
/// mirror: its world bounds reach inside `cull_planes` and above
/// `clip_plane`, both as `dot(plane, vec4(p, 1)) >= 0`.
fn mover_reaches_mirror(
    local: Aabb,
    model: glam::Mat4,
    cull_planes: &[glam::Vec4; 6],
    clip_plane: glam::Vec4,
) -> bool {
    let world = local.transformed(&model);
    let normal = clip_plane.truncate();
    // The corner farthest along the clip normal: below the plane there,
    // the whole box is.
    let top = glam::Vec3::select(normal.cmpge(glam::Vec3::ZERO), world.max, world.min);
    aabb_in_planes(world.min, world.max, cull_planes) && normal.dot(top) + clip_plane.w >= 0.0
}

mod beauty;
mod coverage;
mod cutouts;
mod panes;
mod see_through;
mod surface_runs;

#[cfg(test)]
#[path = "kinematic_brush_backface_tests.rs"]
mod backface_tests;

#[cfg(test)]
#[path = "kinematic_brush_tests.rs"]
mod tests;
