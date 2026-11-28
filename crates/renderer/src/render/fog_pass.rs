// Volumetric fog / beam pass GPU resources.
// See: context/lib/rendering_pipeline.md §7.5
//
// Owns the low-resolution RGBA16F scatter target, the fog-volume AABB
// storage buffer, the fog-params uniform, and the group-6 bind group that
// both the raymarch compute pipeline and the composite blit pipeline read.
//
// The raymarch pipeline reuses group 3 (SH volume) and group 5 (spot shadow
// maps) from the forward pass — the bind-group *objects* are shared, not
// re-uploaded. Group 6 layout is owned here.

use crate::render::gpu_create::GpuCreate;
use glam::{Mat4, Vec3};

use super::SCENE_COLOR_FORMAT;

use postretro_render_cpu::fog_volume::{
    self, FOG_PARAMS_SIZE, FOG_PLANES_BUFFER_CAPACITY, FOG_POINT_LIGHT_SIZE, FOG_SPOT_LIGHT_SIZE,
    FOG_VOLUME_SIZE, FogPointLight, FogSpotLight, FogVolume, MAX_FOG_POINT_LIGHTS, MAX_FOG_VOLUMES,
    clamp_fog_pixel_scale,
};

/// Format of the low-resolution scatter target.
pub const SCATTER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

// `sh_sample.wgsl` reads `sh_total_atlas`, `sh_depth_moments`, and `sh_grid`,
// declared in `fog_volume.wgsl`; WGSL resolves module-scope names regardless of
// textual order, so appending after is safe. The helper owns the SH
// reconstruction + 8-corner blend symbols (`sh_irradiance`,
// `sample_sh_indirect_corners_depth_aware`,
// `sample_sh_indirect_corners_without_depth`) — fog must not redeclare them. See
// rendering_pipeline.md §8.
const FOG_SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/fog_volume.wgsl"),
    "\n",
    include_str!("../shaders/sh_indirection.wgsl"),
    "\n",
    include_str!("../shaders/sh_sample.wgsl"),
);

/// Group 6 binding indices. Mirrored in fog_volume.wgsl and fog_composite.wgsl.
pub const BIND_DEPTH_TEX: u32 = 0;
pub const BIND_VOLUMES: u32 = 1;
pub const BIND_SCATTER_OUT: u32 = 2;
pub const BIND_FOG_PARAMS: u32 = 3;
pub const BIND_FOG_SPOTS: u32 = 4;
pub const BIND_FOG_POINTS: u32 = 5;
pub const BIND_FOG_PLANES: u32 = 6;

/// Size in bytes of one `vec4<f32>` plane record in the `fog_planes` storage
/// buffer. Each plane is `(nx, ny, nz, d)` packed as four `f32`s.
pub const FOG_PLANE_SIZE: usize = 16;

/// AABB inflation applied per axis on `set_canonical_volumes` upload. 1 mm in
/// world-space meters — large enough to swamp the float rounding that drives
/// boundary-cell flicker as the camera grazes a face, small enough to be a
/// sub-texel visual no-op. Plane-bounded volumes are unaffected: their clip
/// planes live in a separate buffer and bound the volume tightly regardless.
const AABB_EPSILON: f32 = 1.0e-3;

/// Sticky-frame hysteresis window for fog-volume activation. A volume that
/// drops out of the visible cell set stays active for this long (wall-clock
/// seconds) before the repack stops uploading it. Hides single-frame
/// deactivations caused by transient portal narrowing as the camera grazes a
/// portal edge — the slab-clip prologue in the WGSL raymarch early-outs
/// cheaply for volumes the ray doesn't intersect, so a stale-but-sticky
/// activation costs only the repacked-buffer bytes.
const FOG_HYSTERESIS_SECONDS: f64 = 0.3;

pub struct FogPass {
    pub step_size: f32,

    // --- Raymarch (compute) pipeline ---
    pub raymarch_pipeline: wgpu::ComputePipeline,
    pub raymarch_bind_group_layout: wgpu::BindGroupLayout,

    // --- Composite (fullscreen blit) pipeline ---
    pub composite_pipeline: wgpu::RenderPipeline,
    composite_bgl: wgpu::BindGroupLayout,
    composite_sampler: wgpu::Sampler,

    // --- Buffers ---
    /// Packed fog-volume AABB + params storage buffer. Sized for
    /// `MAX_FOG_VOLUMES` records so the buffer never has to be reallocated.
    pub volumes_buffer: wgpu::Buffer,
    /// Fog-params uniform. Rewritten per frame. See `FogParams` for layout.
    pub params_buffer: wgpu::Buffer,
    /// Per-frame spot-light subset marched by the fog shader.
    pub spots_buffer: wgpu::Buffer,
    /// Per-frame point-light subset marched by the fog shader.
    pub fog_points_buffer: wgpu::Buffer,
    /// Per-frame `fog_planes` storage buffer — flat array of `vec4<f32>` planes
    /// indexed by `(plane_offset, plane_count)` on each `FogVolume`. Sized for
    /// the worst case (`MAX_FOG_VOLUMES * 16` planes) so it never reallocates.
    pub fog_planes_buffer: wgpu::Buffer,

    /// Number of dense-packed `FogVolume` records the shader iterates this
    /// frame. Updated per-frame by `repack_active`. Shader loops against this
    /// count; trailing buffer slots are stale-but-safe.
    pub active_count: u32,
    /// Reusable scratch buffer for the per-frame dense repack — capacity
    /// retained between frames to avoid per-frame allocation.
    repack_scratch: Vec<FogVolume>,
    /// Reusable scratch buffer for per-frame `fog_planes` upload bytes —
    /// fixed capacity (`FOG_PLANES_BUFFER_CAPACITY` planes × 16 bytes), no
    /// dynamic growth.
    planes_scratch: Vec<[f32; 4]>,
    /// Most recent spot light count for dynamic beams.
    pub spot_count: u32,
    /// Most recent point-light count. Packed into `FogParams.point_count` so
    /// the shader bounds its inner loop against the live count rather than
    /// `arrayLength(&fog_points)` (which would replay stale records when a
    /// frame uploads zero point lights).
    pub point_count: u32,
}

/// One level set's fog scatter target at its pixel scale and the scene
/// extent it was built at, with the two bind groups over it: the raymarch's
/// group 6 (which also binds scene depth) and the composite's. Extent-bound:
/// a window resize rebuilds only the active set's, and publishing a set
/// built at another extent rebuilds it once.
pub(crate) struct FogLevelTarget {
    /// The level's worldspawn `fog_pixel_scale`, clamped.
    pixel_scale: u32,
    #[allow(dead_code)]
    scatter_texture: wgpu::Texture,
    scatter_view: wgpu::TextureView,
    /// Low-res dimensions currently allocated for the scatter target. Used
    /// to skip reallocation when the scene extent changes without changing the
    /// pixel scale.
    scatter_dims: (u32, u32),
    /// Group 6 bind group. Rebuilt on every `resize_target` — the depth view
    /// is always re-bound even when scatter dims are unchanged, because the
    /// scene depth texture is recreated on every resize.
    pub bind_group: wgpu::BindGroup,
    pub composite_bind_group: wgpu::BindGroup,
}

impl FogLevelTarget {
    pub fn pixel_scale(&self) -> u32 {
        self.pixel_scale
    }

    /// Current low-res scatter target dimensions.
    pub fn scatter_dims(&self) -> (u32, u32) {
        self.scatter_dims
    }
}

/// One level's canonical fog volumes, their bounding planes, live mask and
/// hysteresis timestamps. Lives in the level's resource set beside its
/// scatter target (`FogLevelTarget`); the pass keeps its fixed-size buffers
/// and per-frame repack scratch.
#[derive(Default)]
pub(crate) struct FogLevelState {
    /// Canonical fog-volume list in source order (one entry per
    /// `fog_volume` brush / `fog_lamp` / `fog_tube` entity in the PRL).
    /// Re-packed per-frame by `repack_active`. Empty when no level is loaded
    /// or the level has no fog volumes.
    ///
    /// Each volume's `min`/`max_v` is inflated by `AABB_EPSILON` (1 mm in
    /// world-space meters) per axis on upload in `set_canonical_volumes`. This
    /// hides sub-millimeter ambiguity at AABB faces that otherwise causes a
    /// frame-coherent boundary-cell to flicker in/out of the visible set as
    /// the camera grazes a face. Plane-bounded clip planes live in their own
    /// buffer and clip independently, so the inflation does not bleed fog past
    /// a primitive brush's actual extent.
    canonical_volumes: Vec<FogVolume>,
    /// Bit `i` set ⇒ canonical slot `i` has density > 0 and is eligible for
    /// upload. ANDed with the visible-cell-derived mask to produce the
    /// per-frame `active_mask`.
    live_mask: u32,
    /// Canonical bounding planes parallel to `canonical_volumes` (one entry per
    /// canonical slot; empty inner vec for semantic / zero-plane volumes). The
    /// dense repack patches `plane_offset` per `FogVolume` and accumulates
    /// these into `planes_scratch` for upload.
    canonical_planes: Vec<Vec<[f32; 4]>>,
    /// Wall-clock time (seconds) at which each canonical slot was last seen
    /// in `cell_mask & live_mask`. Parallel to `canonical_volumes`; slots
    /// never observed sit at `f64::NEG_INFINITY` so the hysteresis comparison
    /// can never bring a stale volume back. New slots added by
    /// `set_canonical_volumes` initialize to `NEG_INFINITY`; entries are reset
    /// on level load via `clear_for_level_load` so volumes from the previous
    /// level don't leak forward.
    last_active_time: Vec<f64>,
}

impl FogLevelState {
    /// Replace the canonical fog-volume list. The list is the per-frame
    /// `FogVolume` records emitted in original PRL record order — `live_mask`
    /// indicates which slots have density > 0 and are eligible for upload.
    /// The buffer is *not* written here; `repack_active` does the dense
    /// repack-and-upload once the per-frame visible-cell mask is known.
    /// Truncates at `MAX_FOG_VOLUMES` with a warning.
    pub fn set_canonical_volumes(
        &mut self,
        volumes: &[FogVolume],
        planes: &[Vec<[f32; 4]>],
        live_mask: u32,
    ) {
        let count = volumes.len().min(MAX_FOG_VOLUMES);
        if volumes.len() > MAX_FOG_VOLUMES {
            log::warn!(
                "[FogPass] {} volumes exceeded MAX_FOG_VOLUMES={} — extras dropped",
                volumes.len(),
                MAX_FOG_VOLUMES
            );
        }
        self.canonical_volumes.clear();
        // Inflate each volume's AABB by AABB_EPSILON per axis on the way in.
        // See the `canonical_volumes` field comment for why. `center`,
        // `half_diag`, and `inv_half_ext` are derived offline by the bridge
        // and intentionally left untouched — the radial / ellipsoid fade math
        // uses the un-inflated extents, while the AABB-membership test the
        // visibility pass keys off of sees the inflated bounds.
        self.canonical_volumes.reserve(count);
        for v in &volumes[..count] {
            let mut inflated = *v;
            inflated.min[0] -= AABB_EPSILON;
            inflated.min[1] -= AABB_EPSILON;
            inflated.min[2] -= AABB_EPSILON;
            inflated.max_v[0] += AABB_EPSILON;
            inflated.max_v[1] += AABB_EPSILON;
            inflated.max_v[2] += AABB_EPSILON;
            self.canonical_volumes.push(inflated);
        }
        self.canonical_planes.clear();
        // The bridge guarantees `planes.len() == volumes.len()`, but defend
        // against truncation by zipping over the kept canonical slots.
        self.canonical_planes
            .extend(planes.iter().take(count).cloned());
        // Pad with empty plane lists if the caller passed fewer planes than
        // volumes — keeps `canonical_planes` and `canonical_volumes` indexed
        // in lockstep so a malformed input degrades to AABB-only volumes.
        // The bridge contracts that `planes.len() == volumes.len()`; if we hit
        // this path, a primitive (plane-bounded) brush volume is silently
        // demoted to AABB-only. Surface that loudly so the upstream desync is
        // diagnosable rather than hidden as visual fog drift.
        if self.canonical_planes.len() < count {
            log::error!(
                "[FogPass] canonical plane list shorter than volume list ({} planes for {} volumes) — primitive volumes will degrade to AABB-only; check FogVolumeBridge",
                self.canonical_planes.len(),
                count,
            );
            while self.canonical_planes.len() < count {
                self.canonical_planes.push(Vec::new());
            }
        }
        // Mask off any bits past `count` so a truncated canonical list cannot
        // leave a dangling live bit. This is belt-and-suspenders against
        // `compute_fog_cell_mask`'s `all_slots_mask`: the two operate on
        // different inputs (this caps `live_mask` at upload time;
        // `all_slots_mask` caps the per-frame visibility-derived `cell_mask`),
        // and we want reserved bits (16..=31) of a forward-compatible PRL
        // stripped regardless of which call site sees them first.
        //
        // `count` is bounded by `MAX_FOG_VOLUMES = 16` via the `.min` above,
        // so the shift is always well-defined; the assert documents and
        // enforces that invariant.
        debug_assert!(
            count <= MAX_FOG_VOLUMES,
            "count {count} exceeds MAX_FOG_VOLUMES ({MAX_FOG_VOLUMES}); .min cap broken"
        );
        let count_mask = (1u32 << count).wrapping_sub(1);
        self.live_mask = live_mask & count_mask;
        // Preserve hysteresis timestamps across frames — `set_canonical_volumes`
        // is called every frame from `upload_fog_volumes`, so wiping the vec
        // here would defeat the sticky window. Grow with NEG_INFINITY for newly
        // added slots; shrink without clearing existing entries. Full reset on
        // level load is the caller's responsibility via `clear_for_level_load`.
        let new_len = self.canonical_volumes.len();
        if self.last_active_time.len() < new_len {
            self.last_active_time.resize(new_len, f64::NEG_INFINITY);
        } else {
            self.last_active_time.truncate(new_len);
        }
    }

    /// Reset hysteresis state for a fresh level. Drops all stored last-active
    /// timestamps to `NEG_INFINITY` so the first frame after load cannot
    /// activate a stale volume via the sticky window.
    pub fn clear_for_level_load(&mut self) {
        self.last_active_time.fill(f64::NEG_INFINITY);
    }

    /// Number of canonical fog-volume slots currently loaded. Used by callers
    /// to derive the `DrawAll` cell-mask (`(1 << canonical_count) - 1`).
    pub fn canonical_volume_count(&self) -> u32 {
        self.canonical_volumes.len() as u32
    }
}

impl FogPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        camera_bgl: &wgpu::BindGroupLayout,
        sh_bgl: &wgpu::BindGroupLayout,
        spot_shadow_bgl: &wgpu::BindGroupLayout,
        cube_array_supported: bool,
    ) -> Self {
        // --- Group 6 layout ---
        let raymarch_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Fog Raymarch BGL (group 6)"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_DEPTH_TEX,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_VOLUMES,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_SCATTER_OUT,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: SCATTER_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_FOG_PARAMS,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_FOG_SPOTS,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_FOG_POINTS,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: BIND_FOG_PLANES,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        // --- Buffers ---
        //
        // Initial fog-volumes buffer: zero-count dummy record. wgpu rejects
        // zero-sized storage buffers, so we always size for MAX_FOG_VOLUMES
        // and track the real count in `fog.active_count`.
        let volumes_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Fog Volume AABB Buffer"),
            size: (MAX_FOG_VOLUMES * FOG_VOLUME_SIZE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let params_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Fog Params Uniform"),
            size: FOG_PARAMS_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Spots buffer: fixed at SHADOW_POOL_SIZE capacity; never reallocated.
        let spots_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Fog Spot Lights Buffer"),
            size: (crate::lighting::spot_shadow::SHADOW_POOL_SIZE * FOG_SPOT_LIGHT_SIZE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Point-light storage buffer. Sized for MAX_FOG_POINT_LIGHTS so the
        // buffer is never reallocated; per-frame uploads go through
        // `upload_points`.
        let fog_points_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Fog Point Lights Buffer"),
            size: (MAX_FOG_POINT_LIGHTS * FOG_POINT_LIGHT_SIZE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Plane payload buffer: every canonical fog volume's bounding planes
        // packed contiguously, indexed via per-volume `plane_offset / plane_count`.
        let fog_planes_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Fog Planes Buffer"),
            size: (FOG_PLANES_BUFFER_CAPACITY * FOG_PLANE_SIZE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // The scatter target and its groups 6 and composite are each level
        // set's (`FogLevelTarget`), built at the set's extent.

        // --- Raymarch compute pipeline ---
        // Without CUBE_ARRAY_TEXTURES the shared group-5 BGL omits binding 5, so
        // the fog shader must not declare `point_shadow_cube`. Derive the no-cube
        // variant from the SAME transform the forward shader uses (fog never
        // samples the cube, so only the binding declaration is stripped).
        let fog_source: std::borrow::Cow<str> = if cube_array_supported {
            FOG_SHADER_SOURCE.into()
        } else {
            super::strip_point_shadow_cube(FOG_SHADER_SOURCE).into()
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Fog Raymarch Shader"),
            source: wgpu::ShaderSource::Wgsl(fog_source),
        });
        let raymarch_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Fog Raymarch Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),      // group 0
                None,                  // group 1
                None,                  // group 2
                Some(sh_bgl),          // group 3
                None,                  // group 4
                Some(spot_shadow_bgl), // group 5
                Some(&raymarch_bgl),   // group 6
            ],
            immediate_size: 0,
        });
        let raymarch_pipeline = device.new_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Fog Raymarch Pipeline"),
            layout: Some(&raymarch_layout),
            module: &shader,
            entry_point: Some("cs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        // --- Composite pipeline (fullscreen blit, additive) ---
        let composite_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Fog Composite Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Fog Composite BGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });
        let composite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Fog Composite Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/fog_composite.wgsl").into()),
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Fog Composite Pipeline Layout"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });
        let composite_pipeline = device.new_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Fog Composite Pipeline"),
            layout: Some(&composite_layout),
            vertex: wgpu::VertexState {
                module: &composite_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &composite_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    // Additive: final = scene + fog_scatter. Alpha path is
                    // unused but kept consistent.
                    format: SCENE_COLOR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            step_size: fog_volume::DEFAULT_FOG_STEP_SIZE,
            raymarch_pipeline,
            raymarch_bind_group_layout: raymarch_bgl,
            composite_pipeline,
            composite_bgl,
            composite_sampler,
            volumes_buffer,
            params_buffer,
            spots_buffer,
            fog_points_buffer,
            fog_planes_buffer,
            active_count: 0,
            repack_scratch: Vec::new(),
            planes_scratch: Vec::with_capacity(FOG_PLANES_BUFFER_CAPACITY),
            spot_count: 0,
            point_count: 0,
        }
    }

    /// What a level set's scatter target binds from the pass, cloned so a
    /// level build on any thread builds the same groups
    /// ([`FogTargetLayout::build_target`]).
    pub(crate) fn target_layout(&self) -> FogTargetLayout {
        FogTargetLayout {
            raymarch_bind_group_layout: self.raymarch_bind_group_layout.clone(),
            composite_bgl: self.composite_bgl.clone(),
            composite_sampler: self.composite_sampler.clone(),
            volumes_buffer: self.volumes_buffer.clone(),
            params_buffer: self.params_buffer.clone(),
            spots_buffer: self.spots_buffer.clone(),
            fog_points_buffer: self.fog_points_buffer.clone(),
            fog_planes_buffer: self.fog_planes_buffer.clone(),
        }
    }

    /// Resize `target`'s scatter texture for a new scene extent and rebuild
    /// its group 6. Call on a scene-extent change or a pixel-scale change.
    pub fn resize_target(
        &self,
        device: &wgpu::Device,
        target: &mut FogLevelTarget,
        scene_width: u32,
        scene_height: u32,
        depth_view: &wgpu::TextureView,
    ) {
        let dims = scatter_dims_for(scene_width, scene_height, target.pixel_scale);
        if dims != target.scatter_dims {
            let (tex, view) = create_scatter_target(device, dims.0, dims.1);
            target.scatter_texture = tex;
            target.scatter_view = view;
            target.scatter_dims = dims;
            target.composite_bind_group = self.composite_group(device, &target.scatter_view);
        }
        // Depth view may have been recreated even if scatter dims are
        // unchanged (e.g., a scene-extent change that happens to match the scale).
        target.bind_group = self.group6(device, depth_view, &target.scatter_view);
    }

    /// Set `target`'s `fog_pixel_scale` from worldspawn. Rebuilds the scatter
    /// target if the value changed.
    pub fn set_target_pixel_scale(
        &self,
        device: &wgpu::Device,
        target: &mut FogLevelTarget,
        scale: u32,
        scene_width: u32,
        scene_height: u32,
        depth_view: &wgpu::TextureView,
    ) {
        let clamped = clamp_fog_pixel_scale(scale);
        if clamped == target.pixel_scale {
            return;
        }
        target.pixel_scale = clamped;
        self.resize_target(device, target, scene_width, scene_height, depth_view);
    }

    fn composite_group(
        &self,
        device: &wgpu::Device,
        scatter_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.target_layout().composite_group(device, scatter_view)
    }

    fn group6(
        &self,
        device: &wgpu::Device,
        depth_view: &wgpu::TextureView,
        scatter_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.target_layout()
            .group6(device, depth_view, scatter_view)
    }

    /// Compute the per-frame `active_mask` as `(cell_mask & live_mask) |
    /// sticky`, where `sticky` is the set of live slots last seen within
    /// `FOG_HYSTERESIS_SECONDS`, dense-pack the surviving canonical slots into
    /// the GPU buffer, and update `active_count`. The hysteresis window hides
    /// single-frame deactivations caused by transient portal narrowing.
    /// The repack scratch buffers retain their capacity across frames, so no
    /// allocation occurs on the steady-state per-frame path.
    pub fn repack_active(
        &mut self,
        level: &mut FogLevelState,
        queue: &crate::render::uploads::UploadQueue,
        cell_mask: u32,
        now_seconds: f64,
    ) {
        let active_mask = compute_active_mask_with_hysteresis(
            &mut level.last_active_time,
            level.live_mask,
            cell_mask,
            now_seconds,
            FOG_HYSTERESIS_SECONDS,
        );
        self.repack_scratch.clear();
        self.planes_scratch.clear();
        // Iterate by bit so we naturally produce dense, source-order output.
        // Each surviving canonical slot's `plane_offset` is patched to point
        // at the current cursor in `planes_scratch`; planes are appended in
        // dense order so the GPU layout matches.
        let mut bits = active_mask;
        while bits != 0 {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if let Some(v) = level.canonical_volumes.get(i) {
                let mut packed = *v;
                let plane_offset = self.planes_scratch.len() as u32;
                packed.plane_offset = plane_offset;
                if let Some(planes) = level.canonical_planes.get(i) {
                    // Trust the bridge's plane_count but clamp against the
                    // canonical plane list to defend against drift; on truncation
                    // we must also correct the GPU-bound count so the shader
                    // doesn't read past the planes we actually copied.
                    let n = (packed.plane_count as usize).min(planes.len());
                    packed.plane_count = n as u32;
                    self.planes_scratch.extend_from_slice(&planes[..n]);
                }
                self.repack_scratch.push(packed);
            }
        }
        self.active_count = self.repack_scratch.len() as u32;
        if self.active_count > 0 {
            // Upload unconditionally when active_count > 0 — the dense layout
            // changes each frame based on the per-frame visible set, so we
            // cannot skip the write even when the count happens to match.
            let bytes = fog_volume::pack_fog_volumes(&self.repack_scratch);
            queue.write_buffer(&self.volumes_buffer, 0, bytes);
            // Conditional upload — asymmetric with the unconditional volumes
            // write above. Semantic-only levels (e.g. fog_lamp / fog_tube
            // with no bounding planes) produce no plane records, leaving
            // `planes_scratch` empty. In that case we skip the write and let
            // the buffer retain stale contents from a previous level; this is
            // safe because the shader guards on `plane_count > 0u` before
            // indexing `fog_planes`, so stale buffer data is never read.
            if !self.planes_scratch.is_empty() {
                let plane_bytes: &[u8] = bytemuck::cast_slice(&self.planes_scratch);
                queue.write_buffer(&self.fog_planes_buffer, 0, plane_bytes);
            }
        }
        // Both the volumes buffer tail past `active_count` and the planes
        // buffer (when no upload happens this frame — e.g. active_count == 0
        // or planes_scratch is empty) may hold stale records from a previous
        // frame. Safe: the shader loops `0..active_count` and gates plane reads
        // on `plane_count > 0u`, so stale slots / stale plane bytes are never
        // observed.
    }

    /// Upload the per-frame fog params (inv view-proj, camera pos, step size).
    pub fn upload_params(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        inv_view_proj: Mat4,
        camera_position: Vec3,
        near_clip: f32,
        far_clip: f32,
    ) {
        let params = fog_volume::pack_fog_params(fog_volume::FogParamsInput {
            inv_view_proj,
            camera_position,
            step_size: self.step_size,
            active_count: self.active_count,
            near_clip,
            far_clip,
            point_count: self.point_count,
            spot_count: self.spot_count,
        });
        queue.write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(&params));
    }

    /// Upload the per-frame point-light list for the fog raymarch. Truncates
    /// at `MAX_FOG_POINT_LIGHTS` with a warning. Updates `point_count` so the
    /// next `upload_params` packs the live bound into `FogParams.point_count`.
    pub fn upload_points(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        points: &[FogPointLight],
    ) {
        let count = points.len().min(MAX_FOG_POINT_LIGHTS);
        if points.len() > MAX_FOG_POINT_LIGHTS {
            log::warn!(
                "[FogPass] {} point lights exceeded MAX_FOG_POINT_LIGHTS={} — extras dropped",
                points.len(),
                MAX_FOG_POINT_LIGHTS
            );
        }
        let bytes = fog_volume::pack_fog_point_lights(&points[..count]);
        if !bytes.is_empty() {
            queue.write_buffer(&self.fog_points_buffer, 0, bytes);
        }
        self.point_count = count as u32;
    }

    /// Upload the per-frame spot-light list for the fog raymarch beams.
    pub fn upload_spots(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        spots: &[FogSpotLight],
    ) {
        let capped = spots
            .len()
            .min(crate::lighting::spot_shadow::SHADOW_POOL_SIZE);
        let bytes = fog_volume::pack_fog_spot_lights(&spots[..capped]);
        if !bytes.is_empty() {
            queue.write_buffer(&self.spots_buffer, 0, bytes);
        }
        self.spot_count = capped as u32;
    }

    /// Zero the per-frame volume, spot and point counts a released level
    /// left, so no frame reads its records. CPU-only.
    pub fn clear_frame_counts(&mut self) {
        self.active_count = 0;
        self.spot_count = 0;
        self.point_count = 0;
    }

    /// Whether the pass should execute this frame. Skips the compute
    /// dispatch and composite blit entirely when there are no fog volumes —
    /// the scatter target does not have to be cleared because the composite
    /// isn't issued.
    pub fn active(&self) -> bool {
        self.active_count > 0
    }
}

// --- Helpers ---

/// Pure data-logic helper extracted from `repack_active`: compose the per-frame
/// active mask as `(cell_mask & live_mask) | sticky`, where `sticky` is the set
/// of live slots last seen within `hysteresis_seconds`. Refreshes
/// `last_active_time` entries for slots in the current visible set as a side
/// effect — the sticky window is a wall-clock measurement, so the timestamp
/// update has to happen here. Only iterates set bits of `live_mask` so
/// NEG_INFINITY entries for dead slots stay untouched and reserved bits past
/// the canonical count are never observed.
fn compute_active_mask_with_hysteresis(
    last_active_time: &mut [f64],
    live_mask: u32,
    cell_mask: u32,
    now_seconds: f64,
    hysteresis_seconds: f64,
) -> u32 {
    let in_cell_mask = cell_mask & live_mask;
    let mut refresh = in_cell_mask;
    while refresh != 0 {
        let i = refresh.trailing_zeros() as usize;
        refresh &= refresh - 1;
        if let Some(t) = last_active_time.get_mut(i) {
            *t = now_seconds;
        }
    }
    let mut sticky = 0u32;
    let mut live = live_mask;
    while live != 0 {
        let i = live.trailing_zeros() as usize;
        live &= live - 1;
        let last = last_active_time
            .get(i)
            .copied()
            .unwrap_or(f64::NEG_INFINITY);
        if now_seconds - last < hysteresis_seconds {
            sticky |= 1u32 << i;
        }
    }
    in_cell_mask | sticky
}

pub(super) fn scatter_dims_for(width: u32, height: u32, pixel_scale: u32) -> (u32, u32) {
    let scale = pixel_scale.max(1);
    let w = (width / scale).max(1);
    let h = (height / scale).max(1);
    (w, h)
}

/// The fog pass's raymarch and composite layouts, composite sampler and
/// per-frame buffers a level set's scatter-target groups bind, cloned for a
/// level build on any thread.
#[derive(Clone)]
pub(crate) struct FogTargetLayout {
    raymarch_bind_group_layout: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,
    composite_sampler: wgpu::Sampler,
    volumes_buffer: wgpu::Buffer,
    params_buffer: wgpu::Buffer,
    spots_buffer: wgpu::Buffer,
    fog_points_buffer: wgpu::Buffer,
    fog_planes_buffer: wgpu::Buffer,
}

impl FogTargetLayout {
    /// Build one level set's scatter target at `pixel_scale` (clamped) for a
    /// `scene_width × scene_height` scene, with its group 6 over `depth_view`
    /// and its composite group.
    pub(crate) fn build_target(
        &self,
        device: &wgpu::Device,
        scene_width: u32,
        scene_height: u32,
        pixel_scale: u32,
        depth_view: &wgpu::TextureView,
    ) -> FogLevelTarget {
        let pixel_scale = clamp_fog_pixel_scale(pixel_scale);
        let scatter_dims = scatter_dims_for(scene_width, scene_height, pixel_scale);
        let (scatter_texture, scatter_view) =
            create_scatter_target(device, scatter_dims.0, scatter_dims.1);
        let composite_bind_group = self.composite_group(device, &scatter_view);
        let bind_group = self.group6(device, depth_view, &scatter_view);
        FogLevelTarget {
            pixel_scale,
            scatter_texture,
            scatter_view,
            scatter_dims,
            bind_group,
            composite_bind_group,
        }
    }

    fn composite_group(
        &self,
        device: &wgpu::Device,
        scatter_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Fog Composite Bind Group"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(scatter_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.composite_sampler),
                },
            ],
        })
    }

    fn group6(
        &self,
        device: &wgpu::Device,
        depth_view: &wgpu::TextureView,
        scatter_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        build_group6(
            device,
            &self.raymarch_bind_group_layout,
            depth_view,
            &self.volumes_buffer,
            scatter_view,
            &self.params_buffer,
            &self.spots_buffer,
            &self.fog_points_buffer,
            &self.fog_planes_buffer,
        )
    }
}

fn create_scatter_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.new_texture(&wgpu::TextureDescriptor {
        label: Some("Fog Scatter Target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SCATTER_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

#[allow(clippy::too_many_arguments)]
fn build_group6(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    depth_view: &wgpu::TextureView,
    volumes_buffer: &wgpu::Buffer,
    scatter_view: &wgpu::TextureView,
    params_buffer: &wgpu::Buffer,
    spots_buffer: &wgpu::Buffer,
    points_buffer: &wgpu::Buffer,
    planes_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Fog Group 6"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: BIND_DEPTH_TEX,
                resource: wgpu::BindingResource::TextureView(depth_view),
            },
            wgpu::BindGroupEntry {
                binding: BIND_VOLUMES,
                resource: volumes_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_SCATTER_OUT,
                resource: wgpu::BindingResource::TextureView(scatter_view),
            },
            wgpu::BindGroupEntry {
                binding: BIND_FOG_PARAMS,
                resource: params_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_FOG_SPOTS,
                resource: spots_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_FOG_POINTS,
                resource: points_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: BIND_FOG_PLANES,
                resource: planes_buffer.as_entire_binding(),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::{FOG_HYSTERESIS_SECONDS, FOG_SHADER_SOURCE, compute_active_mask_with_hysteresis};
    use glam::Vec3;
    use proptest::prelude::*;

    const TEST_EPSILON: f32 = 1.0e-5;
    const HG_MAX_G: f32 = 0.9;

    fn hg_phase_reference(cos_theta: f32, g: f32) -> f32 {
        let clamped_g = g.clamp(0.0, HG_MAX_G);
        let g2 = clamped_g * clamped_g;
        let denom = 1.0 + g2 - 2.0 * clamped_g * cos_theta.clamp(-1.0, 1.0);
        (1.0 - g2) / (4.0 * std::f32::consts::PI * denom.max(1.0e-4).powf(1.5))
    }

    fn directional_sh_weight_reference(cos_theta: f32, g: f32) -> f32 {
        let clamped_g = g.clamp(0.0, HG_MAX_G);
        if clamped_g <= 0.0 {
            return 0.0;
        }

        let uniform_phase = hg_phase_reference(cos_theta, 0.0);
        let phase = hg_phase_reference(cos_theta, clamped_g);
        let peak = hg_phase_reference(1.0, clamped_g);
        let phase_weight =
            ((phase - uniform_phase) / (peak - uniform_phase).max(1.0e-6)).clamp(0.0, 1.0);
        (clamped_g * phase_weight).clamp(0.0, 1.0)
    }

    fn blend_sh_reference(iso: Vec3, dir: Vec3, g: f32) -> Vec3 {
        // cos_theta is hardcoded to 1.0 here, matching the shader's constant
        // value: `sh_view_direction = -ray.direction`, so
        // `dot(sh_view_direction, -ray.direction) = 1.0` always. Tests pass
        // at this fixed angle; if the shader's angle computation ever changes,
        // this reference function will need to accept a variable cos_theta.
        let weight = directional_sh_weight_reference(1.0, g);
        iso + (dir - iso) * weight
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= TEST_EPSILON,
            "expected {actual} to be within {TEST_EPSILON} of {expected}",
        );
    }

    fn assert_vec3_close(actual: Vec3, expected: Vec3) {
        for (actual, expected) in actual.to_array().into_iter().zip(expected.to_array()) {
            assert_close(actual, expected);
        }
    }

    #[test]
    fn hg_phase_peaks_toward_lobe_direction() {
        let g = 0.65;
        let forward = hg_phase_reference(1.0, g);
        let side = hg_phase_reference(0.0, g);
        let backward = hg_phase_reference(-1.0, g);

        assert!(forward > side, "HG phase should peak along the lobe");
        assert!(
            side > backward,
            "HG phase should fall off away from the lobe"
        );
    }

    #[test]
    fn hg_phase_falloff_is_symmetric_around_lobe_axis() {
        let g = 0.55;
        let cos_theta = 0.35_f32;
        let sin_theta = (1.0 - cos_theta * cos_theta).sqrt();
        let lobe = Vec3::Y;
        let sample_a = Vec3::new(sin_theta, cos_theta, 0.0);
        let sample_b = Vec3::new(0.0, cos_theta, sin_theta);

        assert_close(lobe.dot(sample_a), lobe.dot(sample_b));
        assert_close(
            hg_phase_reference(lobe.dot(sample_a), g),
            hg_phase_reference(lobe.dot(sample_b), g),
        );
    }

    #[test]
    fn hg_phase_g_zero_is_uniform() {
        let expected = 1.0 / (4.0 * std::f32::consts::PI);
        for cos_theta in [-1.0, -0.25, 0.0, 0.5, 1.0] {
            assert_close(hg_phase_reference(cos_theta, 0.0), expected);
        }
    }

    #[test]
    fn hg_phase_is_finite_at_clamp_endpoints() {
        for g in [0.0, HG_MAX_G] {
            for cos_theta in [-1.0, 0.0, 1.0] {
                let phase = hg_phase_reference(cos_theta, g);
                assert!(
                    phase.is_finite(),
                    "phase must be finite for g={g}, cos={cos_theta}"
                );
                assert!(phase >= 0.0, "phase must stay non-negative");
            }
        }
    }

    #[test]
    fn directional_sh_blend_g_zero_returns_isotropic_read() {
        let iso = Vec3::new(1.25, -0.5, 3.0);
        let dir = Vec3::new(-4.0, 2.5, 0.75);
        assert_vec3_close(blend_sh_reference(iso, dir, 0.0), iso);
    }

    #[test]
    fn directional_sh_blend_is_finite_and_bounded_at_endpoints() {
        let iso = Vec3::new(-8.0, 0.25, 10.0);
        let dir = Vec3::new(4.0, -2.0, 3.0);

        for g in [0.0, HG_MAX_G] {
            let blended = blend_sh_reference(iso, dir, g);
            for ((actual, iso), dir) in blended
                .to_array()
                .into_iter()
                .zip(iso.to_array())
                .zip(dir.to_array())
            {
                assert!(actual.is_finite(), "blend component must be finite");
                let lo = iso.min(dir) - TEST_EPSILON;
                let hi = iso.max(dir) + TEST_EPSILON;
                assert!(
                    actual >= lo && actual <= hi,
                    "component {actual} must stay within [{lo}, {hi}] for g={g}",
                );
            }
        }
    }

    proptest! {
        #[test]
        fn directional_sh_blend_is_finite_and_componentwise_bounded_for_arbitrary_coefficients(
            iso_x in -10_000.0f32..10_000.0,
            iso_y in -10_000.0f32..10_000.0,
            iso_z in -10_000.0f32..10_000.0,
            dir_x in -10_000.0f32..10_000.0,
            dir_y in -10_000.0f32..10_000.0,
            dir_z in -10_000.0f32..10_000.0,
            g in 0.0f32..HG_MAX_G,
        ) {
            let iso = Vec3::new(iso_x, iso_y, iso_z);
            let dir = Vec3::new(dir_x, dir_y, dir_z);
            let blended = blend_sh_reference(iso, dir, g);

            for ((actual, iso), dir) in blended
                .to_array()
                .into_iter()
                .zip(iso.to_array())
                .zip(dir.to_array())
            {
                prop_assert!(actual.is_finite(), "blend component must be finite");
                let lo = iso.min(dir) - TEST_EPSILON;
                let hi = iso.max(dir) + TEST_EPSILON;
                prop_assert!(
                    actual >= lo && actual <= hi,
                    "component {actual} must stay within [{lo}, {hi}] for g={g}",
                );
            }
        }
    }

    // --- SH anchor lattice ---
    //
    // The lattice helpers in fog_volume.wgsl are evaluated here from the shader
    // source itself, through naga's IR, so these tests fail when the shader's
    // arithmetic changes. Expectations are stated independently of the helper
    // bodies: as properties, or from the named constants.

    #[derive(Clone, Debug, PartialEq)]
    enum Value {
        F32(f32),
        U32(u32),
        Bool(bool),
        Struct(Vec<Value>),
    }

    impl Value {
        fn f32(&self) -> f32 {
            match self {
                Value::F32(value) => *value,
                other => panic!("expected f32, got {other:?}"),
            }
        }

        fn bool(&self) -> bool {
            match self {
                Value::Bool(value) => *value,
                other => panic!("expected bool, got {other:?}"),
            }
        }
    }

    fn fog_module() -> &'static naga::Module {
        static MODULE: std::sync::OnceLock<naga::Module> = std::sync::OnceLock::new();
        MODULE.get_or_init(|| {
            naga::front::wgsl::parse_str(FOG_SHADER_SOURCE).expect("fog shader must parse")
        })
    }

    fn literal(literal: naga::Literal) -> Value {
        match literal {
            naga::Literal::F32(value) => Value::F32(value),
            naga::Literal::U32(value) => Value::U32(value),
            naga::Literal::Bool(value) => Value::Bool(value),
            other => panic!("unsupported literal {other:?}"),
        }
    }

    fn global_constant(name: &str) -> f32 {
        let module = fog_module();
        let (_, constant) = module
            .constants
            .iter()
            .find(|(_, constant)| constant.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("fog shader must declare `{name}`"));
        match module.global_expressions[constant.init] {
            naga::Expression::Literal(naga::Literal::F32(value)) => value,
            naga::Expression::Literal(naga::Literal::U32(value)) => value as f32,
            ref other => panic!("`{name}` must be a numeric literal, got {other:?}"),
        }
    }

    /// One call of a shader function. Supports exactly the pure scalar subset
    /// the lattice helpers are written in and panics on anything else, so a
    /// helper that grows a `var`, branch or loop fails here by name.
    struct Call<'a> {
        function: &'a naga::Function,
        arguments: Vec<Value>,
        call_results: std::collections::HashMap<naga::Handle<naga::Expression>, Value>,
    }

    impl Call<'_> {
        fn eval(&self, handle: naga::Handle<naga::Expression>) -> Value {
            use naga::{BinaryOperator as Op, Expression as E, MathFunction as M};
            let module = fog_module();
            match self.function.expressions[handle] {
                E::Literal(value) => literal(value),
                E::Constant(constant) => {
                    match module.global_expressions[module.constants[constant].init] {
                        E::Literal(value) => literal(value),
                        ref other => panic!("unsupported constant initialiser {other:?}"),
                    }
                }
                E::FunctionArgument(index) => self.arguments[index as usize].clone(),
                E::CallResult(_) => self.call_results[&handle].clone(),
                E::Compose { ref components, .. } => {
                    Value::Struct(components.iter().map(|&c| self.eval(c)).collect())
                }
                E::AccessIndex { base, index } => match self.eval(base) {
                    Value::Struct(members) => members[index as usize].clone(),
                    other => panic!("member access on {other:?}"),
                },
                E::As {
                    expr,
                    kind: naga::ScalarKind::Float,
                    convert: Some(4),
                } => match self.eval(expr) {
                    Value::U32(value) => Value::F32(value as f32),
                    Value::F32(value) => Value::F32(value),
                    other => panic!("unsupported f32 conversion from {other:?}"),
                },
                E::Select {
                    condition,
                    accept,
                    reject,
                } => {
                    if self.eval(condition).bool() {
                        self.eval(accept)
                    } else {
                        self.eval(reject)
                    }
                }
                E::Binary { op, left, right } => {
                    let (l, r) = (self.eval(left).f32(), self.eval(right).f32());
                    match op {
                        Op::Add => Value::F32(l + r),
                        Op::Subtract => Value::F32(l - r),
                        Op::Multiply => Value::F32(l * r),
                        Op::Divide => Value::F32(l / r),
                        Op::Less => Value::Bool(l < r),
                        Op::LessEqual => Value::Bool(l <= r),
                        Op::Greater => Value::Bool(l > r),
                        Op::GreaterEqual => Value::Bool(l >= r),
                        other => panic!("unsupported binary operator {other:?}"),
                    }
                }
                E::Math {
                    fun,
                    arg,
                    arg1,
                    arg2,
                    ..
                } => {
                    let a = self.eval(arg).f32();
                    let b = arg1.map(|h| self.eval(h).f32());
                    let c = arg2.map(|h| self.eval(h).f32());
                    Value::F32(match (fun, b, c) {
                        (M::Floor, None, None) => a.floor(),
                        (M::Ceil, None, None) => a.ceil(),
                        (M::Saturate, None, None) => a.clamp(0.0, 1.0),
                        (M::Min, Some(b), None) => a.min(b),
                        (M::Max, Some(b), None) => a.max(b),
                        // WGSL clamp is min(max(e, low), high).
                        (M::Clamp, Some(low), Some(high)) => a.max(low).min(high),
                        other => panic!("unsupported math call {other:?}"),
                    })
                }
                ref other => panic!("unsupported expression {other:?}"),
            }
        }
    }

    fn call_handle(function: naga::Handle<naga::Function>, arguments: Vec<Value>) -> Value {
        let function = &fog_module().functions[function];
        let mut call = Call {
            function,
            arguments,
            call_results: std::collections::HashMap::new(),
        };
        for statement in function.body.iter() {
            match *statement {
                // Every supported expression is pure, so evaluation is lazy.
                naga::Statement::Emit(_) => {}
                naga::Statement::Call {
                    function: callee,
                    ref arguments,
                    result,
                } => {
                    let arguments = arguments.iter().map(|&a| call.eval(a)).collect();
                    let value = call_handle(callee, arguments);
                    call.call_results
                        .insert(result.expect("helper calls return a value"), value);
                }
                naga::Statement::Return { value } => {
                    return call.eval(value.expect("helpers return a value"));
                }
                ref other => panic!(
                    "`{}` uses an unsupported statement: {other:?}",
                    function.name.as_deref().unwrap_or("?"),
                ),
            }
        }
        panic!("shader helper ended without returning");
    }

    fn call_shader(name: &str, arguments: Vec<Value>) -> Value {
        let (handle, _) = fog_module()
            .functions
            .iter()
            .find(|(_, function)| function.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("fog shader must define `{name}`"));
        call_handle(handle, arguments)
    }

    fn floats(values: &[f32]) -> Vec<Value> {
        values.iter().copied().map(Value::F32).collect()
    }

    fn band_stride(scale: f32, cell: f32, step: f32) -> f32 {
        call_shader("sh_band_stride", floats(&[scale, cell, step])).f32()
    }

    /// A ray's lattice, as the shader's `ShLattice` value.
    #[derive(Clone)]
    struct Lattice(Value);

    impl Lattice {
        fn new(origin: f32, cell: f32, step: f32) -> Self {
            Self(call_shader("sh_lattice", floats(&[origin, cell, step])))
        }

        fn segment(&self, t: f32) -> f32 {
            call_shader("sh_lattice_segment", vec![self.0.clone(), Value::F32(t)]).f32()
        }

        fn point(&self, index: f32) -> f32 {
            call_shader("sh_lattice_point", vec![self.0.clone(), Value::F32(index)]).f32()
        }

        /// The read positions for a step at `t` on a ray whose first surface
        /// is at `max_t`. The lattice calls are the shader's; the clamp to
        /// `max_t` is restated here and bound to the march by `MARCH_SH_LINES`.
        fn reads(&self, t: f32, max_t: f32) -> (f32, f32) {
            let segment = self.segment(t);
            (self.point(segment), self.point(segment + 1.0).min(max_t))
        }
    }

    fn fraction(t: f32, lo_t: f32, hi_t: f32) -> f32 {
        call_shader("sh_segment_fraction", floats(&[t, lo_t, hi_t])).f32()
    }

    #[test]
    fn sh_band_constants_keep_bands_ordered_and_strides_from_narrowing() {
        let mid_start = global_constant("SH_STRIDE_MID_START");
        let far_start = global_constant("SH_STRIDE_FAR_START");
        let mid_scale = global_constant("SH_STRIDE_MID_SCALE");
        let far_scale = global_constant("SH_STRIDE_FAR_SCALE");
        assert!(global_constant("SH_COVERAGE_CELLS") > 0.0);
        assert!(0.0 <= mid_start && mid_start <= far_start);
        assert!(1.0 <= mid_scale && mid_scale <= far_scale);
        assert!(global_constant("MAX_SH_RESAMPLE_STRIDE") >= 1.0);
    }

    #[test]
    fn sh_band_stride_scales_with_probe_cells_inside_the_step_floor_and_cap() {
        let cells = global_constant("SH_COVERAGE_CELLS");
        let max_steps = global_constant("MAX_SH_RESAMPLE_STRIDE");

        // No clamp in play: stride is cells × scale × cell size.
        assert_close(band_stride(1.0, 1.0, 0.5), cells);
        assert_close(band_stride(4.0, 1.0, 0.5), cells * 4.0);
        assert_close(band_stride(4.0, 0.5, 0.25), cells * 2.0);

        // Floor: cells far finer than the step still give one read per step,
        // whatever the band's scale.
        let fine_cell = 1.0 / (cells * 64.0);
        assert_close(band_stride(1.0, fine_cell, 1.0), 1.0);
        assert_close(band_stride(4.0, fine_cell, 1.0), 1.0);

        // Cap: the bound applies to the scaled stride, not to the cell.
        let step = 1.0e-2;
        let coarse_cell = step * max_steps / cells;
        assert_close(band_stride(1.0, coarse_cell, step), step * max_steps);
        assert_close(band_stride(4.0, coarse_cell, step), step * max_steps);
        assert_close(
            band_stride(4.0, coarse_cell / 8.0, step),
            step * max_steps / 2.0,
        );
    }

    #[test]
    fn sh_lattice_gives_each_band_its_own_scale() {
        let cells = global_constant("SH_COVERAGE_CELLS");
        let mid_scale = global_constant("SH_STRIDE_MID_SCALE");
        let far_scale = global_constant("SH_STRIDE_FAR_SCALE");
        let mid_start = global_constant("SH_STRIDE_MID_START");
        let far_start = global_constant("SH_STRIDE_FAR_START");
        // Default probe spacing, medium-tier step; an origin that puts no
        // anchor on a threshold.
        let lattice = Lattice::new(0.3, 1.0, 0.5);
        let length_at = |t: f32| {
            let segment = lattice.segment(t);
            lattice.point(segment + 1.0) - lattice.point(segment)
        };
        assert_close(length_at(1.0), cells);
        assert_close(length_at(mid_start + 2.0 * cells), cells * mid_scale);
        assert_close(
            length_at(far_start + 2.0 * cells * mid_scale),
            cells * far_scale,
        );
        assert_close(length_at(far_start * 10.0), cells * far_scale);
    }

    #[test]
    fn sh_lattice_band_starts_at_the_first_anchor_at_or_past_its_threshold() {
        let cells = global_constant("SH_COVERAGE_CELLS");
        let mid_start = global_constant("SH_STRIDE_MID_START");
        let far_start = global_constant("SH_STRIDE_FAR_START");
        // Index of the first anchor at or past `threshold`.
        let first_at_or_past = |lattice: &Lattice, threshold: f32| {
            let mut index = 0.0;
            while lattice.point(index) < threshold {
                index += 1.0;
            }
            index
        };
        let length =
            |lattice: &Lattice, index: f32| lattice.point(index + 1.0) - lattice.point(index);

        for origin in [0.0, 0.1, 0.35, 0.6] {
            let lattice = Lattice::new(origin, 1.0, 0.5);
            let mid = first_at_or_past(&lattice, mid_start);
            let far = first_at_or_past(&lattice, far_start);
            // The segment that opens there is the first of the wider band, and
            // the one before it the last of the narrower.
            assert_close(length(&lattice, mid - 1.0), band_stride(1.0, 1.0, 0.5));
            assert_close(
                length(&lattice, mid),
                band_stride(global_constant("SH_STRIDE_MID_SCALE"), 1.0, 0.5),
            );
            assert_close(
                length(&lattice, far - 1.0),
                band_stride(global_constant("SH_STRIDE_MID_SCALE"), 1.0, 0.5),
            );
            assert_close(
                length(&lattice, far),
                band_stride(global_constant("SH_STRIDE_FAR_SCALE"), 1.0, 0.5),
            );
            // An anchor opens its own segment, at the band changes too.
            assert_eq!(lattice.segment(lattice.point(mid)), mid);
            assert_eq!(lattice.segment(lattice.point(far)), far);
        }

        // With thresholds a whole number of strides from the origin (the
        // shipped constants at 1 m cells), anchors sit exactly on them.
        if mid_start % cells == 0.0 {
            let lattice = Lattice::new(0.0, 1.0, 0.5);
            let mid = first_at_or_past(&lattice, mid_start);
            assert_eq!(lattice.point(mid), mid_start);
            assert_eq!(lattice.segment(mid_start), mid);
            assert_eq!(lattice.segment(0.0), 0.0);
            assert_eq!(lattice.segment(cells), 1.0);
        }
    }

    #[test]
    fn sh_segment_fraction_spans_the_two_read_positions() {
        assert_close(fraction(2.0, 2.0, 6.0), 0.0);
        assert_close(fraction(4.0, 2.0, 6.0), 0.5);
        // `hi` clamped to a surface 1 m into a 4 m segment: the weight reaches
        // 1 at the surface, not a quarter.
        assert_close(fraction(3.0, 2.0, 3.0), 1.0);
        assert_close(fraction(2.5, 2.0, 3.0), 0.5);
        // Degenerate and out-of-range inputs stay finite and in [0, 1].
        assert_close(fraction(2.0, 2.0, 2.0), 0.0);
        assert_close(fraction(1.0, 2.0, 6.0), 0.0);
        assert_close(fraction(9.0, 2.0, 6.0), 1.0);
    }

    // naga cannot evaluate the march loop: it samples textures. Everything
    // below that concerns the march itself, rather than the lattice helpers,
    // therefore rests on text. `MARCH_SH_LINES` pins, as text and in source
    // order: where the lattice comes from, how a step derives its segment and
    // its two read positions (the `max_t` clamp included), the guard and the
    // carry rule, what each read is taken at and stored into, and the three
    // stores that record the held segment. The pins bind `Lattice::reads` and
    // `Carry` (Rust restatements of the clamp and the carry rule) to the
    // shader. They do not prove values: a march that kept these lines and
    // changed others around them could still blend something else.
    const MARCH_SH_LINES: [&str; 20] = [
        "let sh_anchors = sh_lattice(start_t + step * ray_jitter, cell_min, step);",
        "var sh_held_segment: f32 = ",
        "let sh_segment = sh_lattice_segment(sh_anchors, t);",
        "if sh_segment != sh_held_segment {",
        "let sh_segment_lo_t = sh_lattice_point(sh_anchors, sh_segment);",
        "let sh_segment_hi_t = min(sh_lattice_point(sh_anchors, sh_segment + 1.0), ray.max_t);",
        "if sh_segment == sh_held_segment + 1.0 {",
        "sh_iso_lo = sh_iso_hi;",
        "sh_dir_lo = sh_dir_hi;",
        "let sh_lo = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_lo_t, sh_iso_direction, sh_view_direction);",
        "sh_iso_lo = sh_lo.a;",
        "sh_dir_lo = sh_lo.b;",
        "let sh_hi = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_hi_t, sh_iso_direction, sh_view_direction);",
        "sh_iso_hi = sh_hi.a;",
        "sh_dir_hi = sh_hi.b;",
        "sh_held_segment = sh_segment;",
        "sh_lo_t = sh_segment_lo_t;",
        "sh_hi_t = sh_segment_hi_t;",
        "let sh_frac = sh_segment_fraction(t, sh_lo_t, sh_hi_t);",
        "let cached_sh_iso = mix(sh_iso_lo, sh_iso_hi, sh_frac);",
    ];

    /// The value `sh_held_segment` starts at: "nothing held".
    fn held_segment_sentinel(source: &str) -> Option<f32> {
        let (_, rest) = source.split_once("var sh_held_segment: f32 = ")?;
        rest.split_once(';')?.0.trim().parse().ok()
    }

    /// Every way `source` departs from the pinned march text.
    fn march_sh_pin_failures(source: &str) -> Vec<String> {
        let mut failures = Vec::new();
        let mut after = 0;
        for line in MARCH_SH_LINES {
            if source.matches(line).count() != 1 {
                failures.push(format!("expected exactly one `{line}`"));
            } else if let Some(at) = source.find(line) {
                if at < after {
                    failures.push(format!("`{line}` is out of order"));
                }
                after = at;
            }
        }
        // The definition plus the pinned `lo` and `hi` reads: no other SH read.
        if source.matches("sample_sh_fog_dual(").count() != 3 {
            failures.push("expected exactly two SH reads in the march".into());
        }
        match held_segment_sentinel(source) {
            Some(sentinel) if first_fogged_step(sentinel) == Reads::Both => {}
            Some(sentinel) => failures.push(format!(
                "sentinel {sentinel} lets a ray's first fogged step carry a read never taken"
            )),
            None => failures.push("`sh_held_segment` must start at a literal".into()),
        }
        failures
    }

    /// The march's carry rule, restated: which reads a fogged step in
    /// `segment` takes given the segment held. Bound to the shader by
    /// `MARCH_SH_LINES`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Reads {
        None,
        HiOnly,
        Both,
    }

    struct Carry {
        held: f32,
    }

    impl Carry {
        fn step(&mut self, segment: f32) -> Reads {
            if segment == self.held {
                return Reads::None;
            }
            let reads = if segment == self.held + 1.0 {
                Reads::HiOnly
            } else {
                Reads::Both
            };
            self.held = segment;
            reads
        }
    }

    /// What a ray's first fogged step reads when it lands in segment 0, the
    /// segment every ray starts in with the camera inside a volume.
    fn first_fogged_step(sentinel: f32) -> Reads {
        Carry { held: sentinel }.step(0.0)
    }

    #[test]
    fn fog_march_sh_reads_and_carry_bookkeeping_match_the_pinned_text() {
        let failures = march_sh_pin_failures(FOG_SHADER_SOURCE);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Each edit below keeps the shader valid and every lattice test green, so
    /// only the pins can catch it. Guards the pins themselves.
    #[test]
    fn march_sh_pins_reject_carry_bookkeeping_edits() {
        for (what, from, to) in [
            (
                "sentinel adjacent to segment 0: the first step carries a zero `hi`",
                "var sh_held_segment: f32 = -2.0;",
                "var sh_held_segment: f32 = -1.0;",
            ),
            (
                "read positions stored swapped",
                "sh_lo_t = sh_segment_lo_t;\n                    sh_hi_t = sh_segment_hi_t;",
                "sh_lo_t = sh_segment_hi_t;\n                    sh_hi_t = sh_segment_lo_t;",
            ),
            (
                "held segment never recorded: two reads on every step",
                "                    sh_held_segment = sh_segment;\n",
                "",
            ),
            (
                "carry copies after the `hi` store: `lo` takes the new `hi`",
                "                    sh_held_segment = sh_segment;\n",
                "                    sh_held_segment = sh_segment;\n                    sh_iso_lo = sh_iso_hi;\n",
            ),
        ] {
            assert_eq!(
                FOG_SHADER_SOURCE.matches(from).count(),
                1,
                "{what}: `{from}`"
            );
            let edited = FOG_SHADER_SOURCE.replacen(from, to, 1);
            assert!(
                !march_sh_pin_failures(&edited).is_empty(),
                "pins must reject: {what}",
            );
        }
    }

    proptest! {
        #[test]
        fn sh_lattice_segments_bracket_t_abut_and_never_narrow(
            jitter in 0.0f32..1.0,
            cell in 0.25f32..4.0,
            step in 0.1f32..1.0,
            distance in 0.0f32..120.0,
        ) {
            let origin = 0.1 + step * jitter;
            let lattice = Lattice::new(origin, cell, step);
            let t = origin + distance;
            let segment = lattice.segment(t);
            let (lo, hi) = (lattice.point(segment), lattice.point(segment + 1.0));
            let next = lattice.point(segment + 2.0);
            let slack = 1.0e-4 * (1.0 + t);

            prop_assert!(segment >= 0.0 && segment.fract() == 0.0);
            prop_assert!(lo <= t + slack && t < hi + slack, "[{lo}, {hi}) must bracket {t}");
            prop_assert!(hi - lo >= step - slack, "a march step crosses one anchor at most");
            prop_assert!(
                hi - lo <= step * global_constant("MAX_SH_RESAMPLE_STRIDE") + slack,
                "stride cap",
            );
            prop_assert!(next - hi >= hi - lo - slack, "strides never narrow along a ray");
            // The neighbouring segment starts where this one ends: at an anchor
            // strictly inside it, `t` maps to it.
            prop_assert_eq!(lattice.segment(hi + (next - hi) * 0.5), segment + 1.0);
        }

        /// A `hi` read is carried into the next segment as its `lo`. That is
        /// sound only if the carried read sits at the next segment's opening
        /// anchor, which a clamped `hi` does not. So a clamped `hi` must never
        /// be carried: no step before the surface may reach the next segment.
        /// The surface is placed anywhere from just past `t` to well beyond
        /// the segment, so both cases occur.
        #[test]
        fn a_hi_read_is_carried_only_when_it_sits_on_the_next_segments_anchor(
            jitter in 0.0f32..1.0,
            cell in 0.25f32..4.0,
            step in 0.1f32..1.0,
            distance in 0.0f32..80.0,
            surface in 0.05f32..2.5,
        ) {
            let origin = 0.1 + step * jitter;
            let lattice = Lattice::new(origin, cell, step);
            let t = origin + distance;
            let segment = lattice.segment(t);
            let end = lattice.point(segment + 1.0);
            // In units of the distance left in this segment: below 1 the
            // surface cuts the segment short.
            let max_t = t + (end - t).max(1.0e-2) * surface;
            let (lo, hi) = lattice.reads(t, max_t);
            prop_assert!(lo < hi && hi <= max_t, "reads are distinct and before the surface");

            let slack = 1.0e-4 * (1.0 + t);
            if max_t < end - slack {
                prop_assert_eq!(hi, max_t, "clamped to the surface");
                // The last step a march could take before the surface.
                prop_assert!(
                    lattice.segment(max_t - slack * 0.5) <= segment,
                    "a step before the surface reached the next segment",
                );
            } else if max_t > end + slack {
                prop_assert_eq!(hi, end);
                // A step in the next segment reads its `lo` where this `hi` is.
                let next_t = (end + lattice.point(segment + 2.0).min(max_t)) * 0.5;
                prop_assert_eq!(lattice.segment(next_t), segment + 1.0);
                prop_assert_eq!(lattice.reads(next_t, max_t).0, hi);
            }
        }

        /// The carry rule over a whole march, stepping `t` as the shader does,
        /// with stretches of zero density. The test tracks what was actually
        /// read on its own, so the sentinel's arithmetic is under test too.
        #[test]
        fn a_march_carries_only_a_read_it_took_and_reads_twice_per_step_at_most(
            jitter in 0.0f32..1.0,
            cell in 0.25f32..4.0,
            step in 0.1f32..1.0,
            // Half the marches start in segment 0, as every ray does with the
            // camera inside a volume.
            entry in prop_oneof![Just(0.0f32), 0.0f32..40.0],
            fogged in proptest::collection::vec(proptest::bool::weighted(0.8), 1..160),
        ) {
            let origin = 0.1 + step * jitter;
            let lattice = Lattice::new(origin, cell, step);
            let sentinel = held_segment_sentinel(FOG_SHADER_SOURCE).expect("sentinel literal");
            let mut carry = Carry { held: sentinel };
            // Segment whose two ends the march has really read, if any.
            let mut read: Option<f32> = None;
            let mut previous_step_fogged = false;
            let mut t = origin + entry + step * jitter;
            for &has_density in &fogged {
                if has_density {
                    let segment = lattice.segment(t);
                    match carry.step(segment) {
                        Reads::None => prop_assert_eq!(read, Some(segment)),
                        Reads::HiOnly => prop_assert_eq!(
                            read,
                            Some(segment - 1.0),
                            "carried a `hi` that was never read",
                        ),
                        Reads::Both => {
                            // In unbroken fog a step crosses one anchor, so one
                            // read suffices. The exception is a band floored to
                            // exactly one step, where accumulated `t` can round
                            // to either side of an anchor and skip a segment.
                            if previous_step_fogged {
                                let length = lattice.point(segment + 1.0) - lattice.point(segment);
                                prop_assert!(
                                    length <= step * 1.001,
                                    "two reads in unbroken fog on a {length} m segment",
                                );
                            }
                        }
                    }
                    read = Some(segment);
                }
                previous_step_fogged = has_density;
                t += step;
            }
        }

        /// Reads slide through a field; a linear field must come back exact at
        /// every step, including the last segment before a surface. Dividing by
        /// the stride instead of the read distance fails here.
        #[test]
        fn sh_interpolation_reconstructs_a_linear_field_up_to_the_surface(
            jitter in 0.0f32..1.0,
            cell in 0.25f32..4.0,
            step in 0.1f32..1.0,
            distance in 0.0f32..80.0,
            max_t_past in 0.01f32..10.0,
        ) {
            let origin = 0.1 + step * jitter;
            let lattice = Lattice::new(origin, cell, step);
            let t = origin + distance;
            let (lo, hi) = lattice.reads(t, t + max_t_past);
            let weight = fraction(t, lo, hi);
            let value = lo + (hi - lo) * weight;
            prop_assert!((value - t).abs() <= 1.0e-3 * (1.0 + t), "got {value} at t={t}");
        }
    }

    // Regression: `set_canonical_volumes` runs every frame and previously
    // wiped `last_active_time`, so the 300 ms sticky window never fired and a
    // volume dropped from the visible cell set deactivated immediately.
    #[test]
    fn fog_hysteresis_keeps_slot_active_within_sticky_window_then_drops_after() {
        // Four canonical slots, all live.
        let mut last_active = vec![f64::NEG_INFINITY; 4];
        let live_mask = 0b1111u32;
        let slot_i = 1usize;
        let bit_i = 1u32 << slot_i;

        // Frame 0: slot i is in the visible cell set — must be active.
        let m0 = compute_active_mask_with_hysteresis(
            &mut last_active,
            live_mask,
            bit_i,
            0.0,
            FOG_HYSTERESIS_SECONDS,
        );
        assert!(
            m0 & bit_i != 0,
            "slot must be active on first visible frame"
        );

        // Frame 1: slot i is no longer in the visible cell set, but we're
        // still inside the sticky window — slot must remain active.
        let within_window = FOG_HYSTERESIS_SECONDS * 0.5;
        let m1 = compute_active_mask_with_hysteresis(
            &mut last_active,
            live_mask,
            0,
            within_window,
            FOG_HYSTERESIS_SECONDS,
        );
        assert!(
            m1 & bit_i != 0,
            "slot must remain active within sticky window (mask=0b{:04b})",
            m1
        );

        // Frame 2: well past the sticky window — slot must drop.
        let past_window = FOG_HYSTERESIS_SECONDS * 2.0;
        let m2 = compute_active_mask_with_hysteresis(
            &mut last_active,
            live_mask,
            0,
            past_window,
            FOG_HYSTERESIS_SECONDS,
        );
        assert!(
            m2 & bit_i == 0,
            "slot must drop after sticky window expires (mask=0b{:04b})",
            m2
        );
    }

    /// The fog raymarch shader must parse cleanly and declare the expected
    /// compute entry point. Parses the full concatenated source (fog_volume +
    /// the shared `sh_sample.wgsl` helper) so the helper's compilation in this
    /// pipeline is covered. Catches WGSL regressions before pipeline creation.
    #[test]
    fn fog_volume_wgsl_parses() {
        let module = naga::front::wgsl::parse_str(FOG_SHADER_SOURCE)
            .expect("fog shader should parse as WGSL");
        let has_cs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "cs_main" && ep.stage == naga::ShaderStage::Compute);
        assert!(has_cs, "fog_volume.wgsl must export @compute cs_main");
    }

    #[test]
    fn fog_volume_frame_uniform_prefix_gates_dynamic_direct_scatter() {
        let module = naga::front::wgsl::parse_str(FOG_SHADER_SOURCE)
            .expect("fog shader should parse as WGSL");
        let uniforms = module
            .types
            .iter()
            .find_map(|(_, ty)| (ty.name.as_deref() == Some("Uniforms")).then_some(&ty.inner))
            .expect("fog shader should declare the group-0 Uniforms prefix");
        let naga::TypeInner::Struct { members, span } = uniforms else {
            panic!("fog Uniforms must be a struct");
        };
        assert_eq!(*span, 96, "fog Uniforms prefix must end after byte 92");
        assert_eq!(members.len(), 6, "fog Uniforms must remain prefix-only");
        assert_eq!(members[5].name.as_deref(), Some("light_term_mask"));
        assert_eq!(
            members[5].offset, 88,
            "light_term_mask must start at byte 88"
        );

        assert!(
            FOG_SHADER_SOURCE.contains("@group(0) @binding(0) var<uniform> uniforms: Uniforms;"),
            "fog must bind the shared frame-uniform buffer at group 0"
        );
        assert!(
            FOG_SHADER_SOURCE.contains("const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;")
                && FOG_SHADER_SOURCE.contains(
                "let use_dynamic_direct =\n        (uniforms.light_term_mask & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;"
            ) && FOG_SHADER_SOURCE
                .contains("let spot_count = select(0u, fog.spot_count, use_dynamic_direct);")
                && FOG_SHADER_SOURCE
                    .contains("let point_count = select(0u, fog.point_count, use_dynamic_direct);")
                && FOG_SHADER_SOURCE
                    .contains("for (var pi: u32 = 0u; pi < point_count; pi = pi + 1u)"),
            "dynamic-direct off must force both fog light-loop bounds to zero"
        );
    }

    /// The full fog pipeline source (fog_volume + `sh_sample.wgsl`) must pass
    /// naga's validation, including control-flow uniformity. `parse_str` alone
    /// does not enforce this; a future edit that breaks the shared helper's
    /// compilation in the fog pipeline is caught here at `cargo test` time,
    /// before GPU pipeline creation.
    #[test]
    fn fog_volume_wgsl_passes_naga_validation() {
        let module =
            naga::front::wgsl::parse_str(FOG_SHADER_SOURCE).expect("fog shader must parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("fog shader must pass naga validation");
    }

    /// The no-`CUBE_ARRAY_TEXTURES` fog variant, derived via the same
    /// `strip_point_shadow_cube` transform the forward shader uses, must drop the
    /// `point_shadow_cube` binding (fog never sampled it, so only the declaration
    /// is removed) and still parse + validate. This is what ships on an adapter
    /// without the feature so the shared group-5 BGL can omit binding 5.
    #[test]
    fn fog_volume_wgsl_no_cube_variant_strips_binding_and_validates() {
        let stripped = super::super::strip_point_shadow_cube(FOG_SHADER_SOURCE);
        // The binding DECLARATION is gone (prose mentions of the name in comments
        // are harmless; naga validation below proves no dangling reference).
        assert!(
            !stripped.contains("var point_shadow_cube:"),
            "no-cube fog variant must not declare the point_shadow_cube binding"
        );
        assert!(FOG_SHADER_SOURCE.contains("var point_shadow_cube:"));
        let module = naga::front::wgsl::parse_str(&stripped)
            .expect("no-cube fog variant must parse as WGSL");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("no-cube fog variant must pass naga validation");
    }

    /// The fog composite shader must parse and declare fullscreen vertex +
    /// fragment entry points.
    #[test]
    fn fog_composite_wgsl_parses() {
        let src = include_str!("../shaders/fog_composite.wgsl");
        let module =
            naga::front::wgsl::parse_str(src).expect("fog_composite.wgsl should parse as WGSL");
        let has_vs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "vs_main" && ep.stage == naga::ShaderStage::Vertex);
        let has_fs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "fs_main" && ep.stage == naga::ShaderStage::Fragment);
        assert!(has_vs, "fog_composite.wgsl must export @vertex vs_main");
        assert!(has_fs, "fog_composite.wgsl must export @fragment fs_main");
    }
}
