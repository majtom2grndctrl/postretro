// One load's renderer resources: everything a level install builds, held as
// one set the renderer publishes as active and drops whole at release.
// See: context/plans/done/level-load-pipeline/index.md · context/lib/rendering_pipeline.md §4

#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod first_draw_tests;
mod lookup;

use super::dynamic_depth_cache::DynamicCacheTextures;
use super::glossy_overlay::GlossyOverlayForm;
use super::promoted_depth_cache::PromotedDepthTextures;
use super::renderer_types::{PromotedBakedLightRecord, PromotedBakedLightState};
use super::shadow_tier::ShadowTier;
use super::*;
use crate::render::{GpuBuffer, GpuDevice};
pub use lookup::LevelSetMiss;
pub(in crate::render) use lookup::StreamingLevelSet;
use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};
use postretro_render_cpu::render_extent::Extent;
use postretro_render_cpu::surface_depth::SurfaceDepthTier;

/// One build's key, minted by the renderer per [`Renderer::build_level_set`]
/// and never a catalog id, so two loads of one map are two sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LevelSetId(u64);

impl LevelSetId {
    pub(in crate::render) fn mint(next: &mut u64) -> Self {
        *next += 1;
        Self(*next)
    }

    /// The key the next [`Self::mint`] from `next` returns, unminted.
    pub(in crate::render) fn peek(next: u64) -> Self {
        Self(next + 1)
    }

    /// A key no renderer minted, for a consumer's tests that tag work with a
    /// load without building one.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn for_test(key: u64) -> Self {
        Self(key)
    }

    /// The memory lifetime the set's resources read in: `level_set(<key>)`.
    pub fn lifetime(self) -> postretro_memory::Lifetime {
        postretro_memory::Lifetime::LevelSet(self.0)
    }
}

/// What [`Renderer::publish_level_set`] does with the set it replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviousLevelSet {
    /// Drop it (the main-thread oracle install does this).
    Retire,
    /// Keep it built and resident, unpublished, until released or published
    /// again.
    KeepResident,
}

/// One set's shadow textures: its tier (the spot pool, shared by every set
/// at that resolution) and the tier's promoted and dynamic world-depth cache
/// textures this level uses.
pub(in crate::render) struct LevelShadowTier {
    pub(in crate::render) tier: std::sync::Arc<ShadowTier>,
    pub(in crate::render) promoted: Option<std::sync::Arc<PromotedDepthTextures>>,
    pub(in crate::render) dynamic: DynamicCacheTextures,
}

/// Every bind group and target one set holds that a scene-extent change
/// invalidates, with the extent it was built at: the spot pool's group 5
/// (over the SDF shadow factor and scene depth) and the fog scatter target
/// with its groups. The set's SDF shadow group 1 and fluid reflection targets
/// rebuild with these.
pub(in crate::render) struct LevelExtentGroups {
    pub(in crate::render) extent: Extent,
    /// The scene-target generation the groups bind
    /// (`FullRenderer::scene_targets_generation`).
    pub(in crate::render) generation: u64,
    pub(in crate::render) spot_shadow: wgpu::BindGroup,
    pub(in crate::render) fog: fog_pass::FogLevelTarget,
    /// The scene targets these groups, the SDF shadow group 1 and the fluid
    /// reflection groups bind. A resize replaces the renderer's while a
    /// resident set still binds the old ones, so the set holds their ledger
    /// rows until it rebuilds or drops.
    pub(in crate::render) _scene_textures: super::level_build::SceneTargetTextures,
}

/// The renderer's add-only sampler maps, or one set's missing entries: one
/// sampler per distinct mip count, world (anisotropic) and character-model.
#[derive(Default, Clone)]
pub(in crate::render) struct SamplerMaps {
    pub(in crate::render) aniso: HashMap<u32, wgpu::Sampler>,
    pub(in crate::render) character: HashMap<u32, wgpu::Sampler>,
}

impl SamplerMaps {
    /// The world sampler for `mip_count`: the renderer's, else this map's,
    /// created into this map when neither has one. Never writes `renderer`.
    pub(in crate::render) fn aniso(
        &mut self,
        renderer: &SamplerMaps,
        device: &GpuDevice,
        mip_count: u32,
    ) -> wgpu::Sampler {
        if let Some(sampler) = renderer.aniso.get(&mip_count) {
            return sampler.clone();
        }
        self.aniso
            .entry(mip_count)
            .or_insert_with(|| create_mip_aniso_sampler(device, mip_count))
            .clone()
    }

    /// The character-model sampler for `mip_count`, as [`Self::aniso`].
    pub(in crate::render) fn character(
        &mut self,
        renderer: &SamplerMaps,
        device: &GpuDevice,
        mip_count: u32,
    ) -> wgpu::Sampler {
        if let Some(sampler) = renderer.character.get(&mip_count) {
            return sampler.clone();
        }
        self.character
            .entry(mip_count)
            .or_insert_with(|| create_mip_character_model_sampler(device, mip_count))
            .clone()
    }

    /// Fold `local` in, keeping an entry this map already holds.
    pub(in crate::render) fn merge(&mut self, local: SamplerMaps) {
        for (mip_count, sampler) in local.aniso {
            self.aniso.entry(mip_count).or_insert(sampler);
        }
        for (mip_count, sampler) in local.character {
            self.character.entry(mip_count).or_insert(sampler);
        }
    }

    /// Move every entry of `other` into this map, keeping its own.
    pub(in crate::render) fn absorb(&mut self, other: &mut SamplerMaps) {
        self.merge(std::mem::take(other));
    }
}

/// One load's world materials: the uploaded textures, their material bind
/// groups, and the per-texture materials they were built from.
pub(in crate::render) struct LevelTextures {
    /// Owners of the textures and views the bind groups reference; dropping
    /// them with the set frees the level's materials.
    pub(in crate::render) loaded_textures: Vec<LoadedTexture>,
    /// GPU textures indexed by texture index; never empty (a level with no
    /// textures holds one placeholder slot).
    pub(in crate::render) gpu_textures: Vec<GpuMaterial>,
    /// The Surface Depth tier `gpu_textures`' uniforms hold.
    pub(in crate::render) surface_depth: SurfaceDepthTier,
    pub(in crate::render) stored_texture_materials: Vec<TextureMaterial>,
    /// Samplers the materials' bind groups needed that the renderer's
    /// add-only maps lacked; merged into those maps when the set publishes.
    pub(in crate::render) samplers: SamplerMaps,
}

/// A dynamic-object pass's group 2 over one load's light buffers: the main
/// view's records and the planar mirror's, which differ only in binding 0.
pub(in crate::render) struct LevelLightGroups {
    pub(in crate::render) light: wgpu::BindGroup,
    pub(in crate::render) mirror: wgpu::BindGroup,
}

impl LevelLightGroups {
    pub(in crate::render) fn select(&self, mirror_light_records: bool) -> &wgpu::BindGroup {
        if mirror_light_records {
            &self.mirror
        } else {
            &self.light
        }
    }
}

/// Every renderer resource one level load creates. The renderer holds at
/// most one active set (`FullRenderer::level`), the only one frames read,
/// plus any built, unpublished sets (`FullRenderer::resident_levels`).
/// Frames that need level data skip when there is no active set, and
/// releasing a set drops it and creates nothing.
pub(in crate::render) struct LevelResourceSet {
    /// This build's key.
    pub(in crate::render) id: LevelSetId,
    /// Every lane its streamed resources open on the stream thread: the
    /// running level's while the set is published.
    pub(in crate::render) lane_rank: super::stream_thread::LaneRank,
    /// The build's geometry install, frozen at its log line.
    pub(in crate::render) geometry_install: super::GeometryInstallTiming,
    /// The set's shadow tier and the cache textures it uses.
    pub(in crate::render) shadow: LevelShadowTier,
    /// Extent-bound groups and targets, with the extent they were built at.
    pub(in crate::render) extent: LevelExtentGroups,
    /// Samplers this set created that the renderer's maps lacked, merged
    /// into them at publish.
    pub(in crate::render) samplers: SamplerMaps,
    /// The skinned models this level draws, resolved by handle.
    pub(in crate::render) models: mesh_pass::LevelModels,
    /// The smoke pass's sprite collections this level registered.
    pub(in crate::render) smoke: smoke::SmokeLevelCollections,
    /// The fluid reflection target and planar layer, with their groups 5,
    /// while another set is active; lent to the fluid pass while this one is.
    pub(in crate::render) fluid_targets: fluid_surface::FluidLevelTargets,
    /// The planar mirror targets, held as `fluid_targets` is.
    pub(in crate::render) mirror_targets: planar_reflection::LentMirrorTargets,
    /// The app's planar-candidate verdict an off-main build keyed the planar
    /// targets by; its publish hands it to the fluid pass. `None` leaves the
    /// pass's verdict as the app last set it.
    pub(in crate::render) planar_app_candidate: Option<bool>,

    // --- World materials ---
    pub(in crate::render) loaded_textures: Vec<LoadedTexture>,
    pub(in crate::render) gpu_textures: Vec<GpuMaterial>,
    /// The Surface Depth tier their uniforms hold.
    pub(in crate::render) surface_depth: SurfaceDepthTier,
    /// Per-texture material properties derived from texture names.
    pub(in crate::render) stored_texture_materials: Vec<TextureMaterial>,
    /// Per-texture see-through class and rules (id 64), by material bucket.
    pub(in crate::render) texture_surfaces: Vec<TextureSurface>,
    /// Whether any of them is a cutout: false spares the pre-pass its look
    /// for one.
    pub(in crate::render) has_cutout_texture: bool,
    /// Whether any of them is translucent: false spares the opaque sweeps
    /// their look for glass.
    pub(in crate::render) has_translucent_texture: bool,
    /// The level's skies, drawn by forward's own sweep of them. `None` spares
    /// every sweep its look for a sky face.
    pub(in crate::render) sky: Option<super::sky::SkyLevel>,
    /// The faces those textures are on. Only the sorted stage draws them.
    pub(in crate::render) panes: sorted_stage::LevelPanes,

    // --- World geometry and cull ---
    pub(in crate::render) vertex_buffer: GpuBuffer,
    /// One `Uint16x4` owner entry per world vertex, written once at install.
    pub(in crate::render) spec_owner_buffer: GpuBuffer,
    /// The forward pass's slot-2 volume-id stream and group-4 volume table.
    pub(in crate::render) emissive_volumes: super::emissive_volumes::EmissiveVolumeBuffers,
    pub(in crate::render) index_buffer: GpuBuffer,
    pub(in crate::render) index_count: u32,
    pub(in crate::render) wireframe_index_buffer: GpuBuffer,
    pub(in crate::render) wireframe_index_count: u32,
    pub(in crate::render) has_geometry: bool,
    pub(in crate::render) bvh_leaves: Vec<postretro_render_data::geometry::BvhLeaf>,
    /// Per-cell BVH-leaf draw index (PRL section 37). `None` when the level has
    /// an empty BVH.
    pub(in crate::render) cell_draw_index: Option<postretro_level_loader::CellDrawIndex>,
    /// `None` for maps with no BVH.
    pub(in crate::render) compute_cull: Option<ComputeCullPipeline>,
    /// Built in lockstep with `compute_cull`; `None` for maps with no BVH.
    pub(in crate::render) candidate_cull: Option<crate::candidate_cull::CandidateCullPipeline>,
    /// One-shot guard so the candidate-cull out-of-range-cell warning logs
    /// once per level.
    pub(in crate::render) candidate_cull_oor_logged: bool,
    /// CPU reach for shadow world depth over this level's BVH.
    pub(in crate::render) shadow_world: super::shadow_world_draws::ShadowWorldDraws,

    // --- Lights ---
    pub(in crate::render) lights_buffer: GpuBuffer,
    pub(in crate::render) influence_buffer: GpuBuffer,
    /// Forward group 2 over this level's light, influence, spec-light and
    /// chunk-grid buffers.
    pub(in crate::render) lighting_bind_group: wgpu::BindGroup,
    /// The planar mirror's light records and their bind group, the frame's
    /// mirror light reach and its admission tags (`rendering_pipeline.md`
    /// §7.3a, Pool rank).
    pub(in crate::render) mirror_lighting: renderer_mirror_lights::MirrorLighting,
    /// The spec-light and chunk-grid buffers the lighting, mirror and SDF
    /// shadow groups bind, held as long as those groups.
    pub(in crate::render) _light_buffers: super::renderer_resources::LevelLightBuffers,
    /// Maximum dynamic-direct prefix accepted from the scripting bridge.
    pub(in crate::render) dynamic_light_capacity: usize,
    pub(in crate::render) light_count: u32,
    /// Raw `AnimatedBakedLights` roster length.
    pub(in crate::render) animated_baked_light_count: usize,
    /// Dynamic tier, raw animated-baked tail, then promoted static records.
    pub(in crate::render) total_light_count: u32,
    pub(in crate::render) level_lights: Vec<MapLight>,
    pub(in crate::render) level_light_source_indices: Vec<usize>,
    pub(in crate::render) level_light_influences: Vec<LightInfluence>,
    pub(in crate::render) entity_shadow_lights: Vec<MapLight>,
    pub(in crate::render) entity_shadow_light_influences: Vec<LightInfluence>,
    pub(in crate::render) entity_shadow_light_source_indices: Vec<usize>,
    pub(in crate::render) entity_shadow_spec_light_indices: Vec<u32>,
    pub(in crate::render) shadow_candidate_lights: Vec<MapLight>,
    pub(in crate::render) shadow_candidate_source_indices: Vec<usize>,
    pub(in crate::render) shadow_candidate_selection_indices: Vec<Option<usize>>,
    pub(in crate::render) shadow_candidate_animated_baked_indices: Vec<Option<usize>>,
    pub(in crate::render) shadow_candidate_influences: Vec<LightInfluence>,
    pub(in crate::render) light_effective_brightness: Vec<f32>,
    pub(in crate::render) animated_light_window_brightness: Vec<f32>,
    pub(in crate::render) last_lights_upload: Vec<u8>,
    pub(in crate::render) authored_animated_tail: Vec<u8>,
    pub(in crate::render) last_influence_upload: Vec<u8>,
    pub(in crate::render) lights_pack_scratch: Vec<u8>,
    pub(in crate::render) influence_pack_scratch: Vec<u8>,
    /// Load-fixed: the level's id-42 mask pool is bound.
    pub(in crate::render) shadowmask_present: bool,
    pub(in crate::render) forward_shadowmask_metadata_scratch: Vec<u8>,

    // --- Promoted baked lights ---
    // The depth caches are tier-owned (shared per resolution via
    // `LevelShadowTier`), not held here.
    pub(in crate::render) promoted_static_states: Vec<PromotedBakedLightState>,
    pub(in crate::render) promoted_animated_states: Vec<PromotedBakedLightState>,
    pub(in crate::render) promoted_baked_records: Vec<PromotedBakedLightRecord>,
    pub(in crate::render) promoted_baked_cache_layers: Vec<i32>,
    pub(in crate::render) promoted_static_weights: Vec<f32>,
    pub(in crate::render) promoted_static_weight_buffer: GpuBuffer,
    pub(in crate::render) promoted_static_weight_scratch: Vec<u8>,
    pub(in crate::render) promoted_baked_last_update_time: Option<f64>,
    /// The next light-slot update is this level's first drawn frame.
    pub(in crate::render) promotions_start_whole: bool,

    // --- SH, lightmap and SDF families ---
    pub(in crate::render) sh_volume_resources: ShVolumeResources,
    pub(in crate::render) sh_residency_report: ShResidencyReport,
    pub(in crate::render) lightmap_residency_report: LightmapResidencyReport,
    /// Streaming-only residency ownership, its GPU pools included.
    pub(in crate::render) sh_streaming: Option<sh_streaming::ShResidencyState>,
    /// What its SH composes from while it is held; `None` once published, and
    /// on a set nothing asked to compose.
    pub(in crate::render) held_light: Option<super::renderer_held_compose::HeldLight>,
    pub(in crate::render) sdf_atlas_resources: SdfAtlasResources,
    pub(in crate::render) lightmap_mode: postretro_level_loader::LightmapMode,
    #[cfg(feature = "dev-tools")]
    pub(in crate::render) sh_delta_volumes_meta: Vec<sh_volume::DeltaVolumeMeta>,
    #[cfg(feature = "dev-tools")]
    pub(in crate::render) sh_probe_readback: sh_diagnostics::ShProbeReadback,
    pub(in crate::render) sh_compose: ShComposeResources,
    pub(in crate::render) direct_sh_compose: DirectShComposeResources,
    pub(in crate::render) billboard_direct_scatter_compose: BillboardDirectScatterComposeResources,
    pub(in crate::render) lightmap_resources: LightmapResources,
    pub(in crate::render) animated_lightmap: animated_lightmap::AnimatedLightmapResources,

    // --- Pass level states ---
    /// The SDF shadow pass's group 1 and 2 over this level's SH depth moments
    /// and static-light buffers.
    pub(in crate::render) sdf_shadow: sdf_shadow::SdfShadowLevelState,
    /// The skinned-mesh pass's group 2 over this level's light buffers.
    pub(in crate::render) mesh_lights: LevelLightGroups,
    /// Kinematic-brush mover geometry and its group 2.
    pub(in crate::render) kinematic: kinematic_brush::KinematicLevelState,
    /// This level's reflection probe records (arrays, share table, sums) and
    /// the sums pass's group over them: `None` unless its id 54 binds a face,
    /// fluid or world. Probe-term passes borrow them; they drop with the set.
    pub(in crate::render) reflection_probes:
        Option<reflection_probe_resources::ReflectionProbeResources>,
    /// The glossy overlay's state: the world probe stream, its probe group
    /// and, while this set is published, its D_static and floor-layer
    /// targets. `None` unless id 54 binds a world face.
    pub(in crate::render) glossy: Option<glossy_overlay::GlossyLevelState>,
    /// This level's fluid surfaces; `None` until `install_fluid_surfaces`
    /// finds a drawable face.
    pub(in crate::render) fluid_surfaces: Option<fluid_surface::InstalledFluidSurfaces>,
    /// Canonical fog volumes and their hysteresis.
    pub(in crate::render) fog: fog_pass::FogLevelState,
    /// Per-cell bitmask of overlapping fog volumes (PRL section 31).
    pub(in crate::render) fog_cell_masks: Option<Vec<u32>>,
    /// AABBs of fog volumes active this frame, for fog-spot culling.
    pub(in crate::render) active_fog_aabbs: Vec<(Vec3, Vec3)>,
}

impl LevelResourceSet {
    /// Stream mode swaps only the level-owned group-3 resources. Pipeline
    /// layouts remain structurally identical, including billboard scatter's
    /// whole-resident binding, so every consumer selects through this one seam.
    pub(in crate::render) fn sh_bind_group(&self) -> &wgpu::BindGroup {
        self.sh_streaming
            .as_ref()
            .and_then(sh_streaming::ShResidencyState::bind_group)
            .unwrap_or(&self.sh_volume_resources.bind_group)
    }

    pub(in crate::render) fn sh_mesh_bind_group(&self) -> &wgpu::BindGroup {
        self.sh_streaming
            .as_ref()
            .and_then(sh_streaming::ShResidencyState::mesh_bind_group)
            .unwrap_or(&self.sh_volume_resources.mesh_bind_group)
    }

    /// The lattice group 3's SH sampler reads, for the fluid grid: the
    /// streamed manifest base, else an installed section's. `None` while the
    /// placeholder is bound (no section, or one the device refused) or the
    /// lattice is unusable.
    pub(in crate::render) fn sh_sampler_lattice(
        &self,
    ) -> Option<postretro_render_cpu::fluid_surface::FluidGridLattice> {
        super::renderer_types::sh_sampler_lattice(
            self.sh_streaming
                .as_ref()
                .map(sh_streaming::ShResidencyState::base_lattice),
            self.sh_volume_resources.present.then_some((
                self.sh_volume_resources.grid_origin,
                self.sh_volume_resources.cell_size,
            )),
        )
    }

    /// Bind `textures` as this set's world materials, folding their new
    /// samplers into the set's own map. The per-texture materials stay the
    /// geometry's, as the build stored them.
    pub(in crate::render) fn install_textures(&mut self, mut textures: LevelTextures) {
        // Materials staged ahead of the build or carried from the set this
        // one replaces are this set's from here, and leave with it.
        let lifetime = self.id.lifetime();
        for texture in &textures.loaded_textures {
            for slot in [
                &texture.diffuse_texture,
                &texture.specular_texture,
                &texture.normal_texture,
                &texture.emissive_texture,
            ] {
                slot.set_lifetime(lifetime);
            }
        }
        for material in &textures.gpu_textures {
            material.uniform_buffer.set_lifetime(lifetime);
        }
        self.loaded_textures = textures.loaded_textures;
        self.gpu_textures = textures.gpu_textures;
        self.surface_depth = textures.surface_depth;
        self.samplers.absorb(&mut textures.samplers);
    }

    /// Material bucket `bucket`'s world material bind group, or the first
    /// material's for a bucket past the set's materials: what forward and
    /// the glossy overlay bind per bucket.
    pub(in crate::render) fn material_bind_group(&self, bucket: u32) -> &wgpu::BindGroup {
        &self
            .gpu_textures
            .get(bucket as usize)
            .unwrap_or(&self.gpu_textures[0])
            .bind_group
    }

    /// Whether material bucket `bucket` is glossy: its material passes the
    /// glossy opt-in over its uploaded specular slot. A translucent texture
    /// never is: it writes no depth for the overlay to redraw at.
    pub(in crate::render) fn bucket_is_glossy(&self, bucket: u32) -> bool {
        self.loaded_textures
            .get(bucket as usize)
            .is_some_and(|texture| texture.reflects)
            && !self.bucket_is_translucent(bucket)
            && !self.bucket_is_sky(bucket)
    }

    /// Whether material bucket `bucket`'s texture is a window onto a sky. Its
    /// faces keep the pre-pass, like any wall's, and take no light, highlight
    /// or reflection.
    pub(in crate::render) fn bucket_is_sky(&self, bucket: u32) -> bool {
        self.sky
            .as_ref()
            .is_some_and(|sky| sky.sky_of(bucket).is_some())
    }

    /// Whether material bucket `bucket`'s texture is a cutout, whose faces the
    /// pre-pass alpha-tests.
    pub(in crate::render) fn bucket_is_cutout(&self, bucket: u32) -> bool {
        self.bucket_class(bucket) == SurfaceClass::Cutout
    }

    /// Whether material bucket `bucket` is a cutout with relief, so its faces
    /// take the cutout copies of forward, the glossy overlay and the floor march
    /// ([`super::cutout_fill::CutoutFillPipelines`]). They fade its march as the
    /// pre-pass does, whether or not its walls can close a hole; the shared
    /// forms fade it as a solid's.
    pub(in crate::render) fn bucket_is_carved_cutout(&self, bucket: u32) -> bool {
        self.bucket_is_cutout(bucket)
            && self
                .gpu_textures
                .get(bucket as usize)
                .is_some_and(|material| material.can_march)
    }

    /// Whether material bucket `bucket`'s texture is translucent. Its faces
    /// are the level's `panes`: no pass that draws or reads the opaque world
    /// holds them.
    pub(in crate::render) fn bucket_is_translucent(&self, bucket: u32) -> bool {
        self.bucket_class(bucket) == SurfaceClass::Translucent
    }

    fn bucket_class(&self, bucket: u32) -> SurfaceClass {
        self.texture_surfaces
            .get(bucket as usize)
            .map_or(SurfaceClass::Opaque, |surface| surface.class())
    }

    /// The glossy overlay form of material bucket `bucket`'s world
    /// material, the one [`Self::material_bind_group`] binds: whether it can
    /// march at any Surface Depth state, and whether it binds its own normal
    /// map.
    pub(in crate::render) fn glossy_overlay_form(&self, bucket: u32) -> GlossyOverlayForm {
        let index = bucket as usize;
        let material = self
            .gpu_textures
            .get(index)
            .unwrap_or(&self.gpu_textures[0]);
        let texture = self
            .loaded_textures
            .get(index)
            .unwrap_or(&self.loaded_textures[0]);
        GlossyOverlayForm::of(material.can_march, texture.normal_mapped)
    }

    /// The world materials this set holds, taken out for a geometry
    /// reinstall that keeps them.
    pub(in crate::render) fn take_textures(&mut self) -> LevelTextures {
        LevelTextures {
            loaded_textures: std::mem::take(&mut self.loaded_textures),
            gpu_textures: std::mem::take(&mut self.gpu_textures),
            surface_depth: self.surface_depth,
            stored_texture_materials: std::mem::take(&mut self.stored_texture_materials),
            samplers: std::mem::take(&mut self.samplers),
        }
    }
}

impl Renderer {
    /// The active level set. Only paths a level gates call this; world-less
    /// paths read `full().level` and skip on `None`.
    pub(in crate::render) fn level(&self) -> &LevelResourceSet {
        self.full()
            .level
            .as_ref()
            .expect("a level-gated renderer path requires an active level set")
    }

    pub(in crate::render) fn level_mut(&mut self) -> &mut LevelResourceSet {
        self.full_mut()
            .level
            .as_mut()
            .expect("a level-gated renderer path requires an active level set")
    }

    /// The active level's fluid surfaces, `None` with no level or none
    /// installed.
    pub(in crate::render) fn fluid_surfaces(
        &self,
    ) -> Option<&fluid_surface::InstalledFluidSurfaces> {
        self.full()
            .level
            .as_ref()
            .and_then(|level| level.fluid_surfaces.as_ref())
    }

    /// The active level's reflection probes, `None` with no level or none
    /// installed.
    pub(in crate::render) fn reflection_probes(
        &self,
    ) -> Option<&reflection_probe_resources::ReflectionProbeResources> {
        self.full()
            .level
            .as_ref()
            .and_then(|level| level.reflection_probes.as_ref())
    }

    /// Evict then install probes of `class` in the active level's pool from
    /// `section`'s records and tiles, the writes issued through the queue at
    /// once in landing order, installs fading from `mode`'s start.
    /// Tests drive the pools through it; production drains through
    /// [`Renderer::drain_reflection_probe_residency`].
    #[cfg(test)]
    pub(in crate::render) fn reside_reflection_probes(
        &mut self,
        section: &postretro_level_format::reflection_probes::ReflectionProbesSection,
        class: postretro_level_format::reflection_probes::ReflectionProbeClass,
        evict: &[u32],
        install: &[u32],
        mode: postretro_render_cpu::reflection_probe_pool::ProbeInstallMode,
    ) -> postretro_render_cpu::reflection_probe_pool::ProbePoolBatch {
        let queue = self.queue.raw().clone();
        self.full_mut()
            .level
            .as_mut()
            .and_then(|level| level.reflection_probes.as_mut())
            .expect("the level's probes installed")
            .reside(&queue, section, class, evict, install, mode)
    }

    /// Test view over the fluid pass and the active level's surfaces.
    #[cfg(test)]
    pub(in crate::render) fn fluid_test(&self) -> fluid_surface::FluidTestView<'_> {
        let full = self.full();
        fluid_surface::FluidTestView {
            pass: &full.fluid_surface,
            installed: full
                .level
                .as_ref()
                .and_then(|level| level.fluid_surfaces.as_ref()),
            probes: self.reflection_probes(),
        }
    }

    /// Install a level with no geometry, lights, textures or lighting
    /// sections: the empty level the renderer drew before per-load sets,
    /// for tests that exercise level passes without a fixture map.
    #[cfg(test)]
    pub(in crate::render) fn install_empty_level_for_test(&mut self) {
        let empty_bvh = BvhTree {
            nodes: Vec::new(),
            leaves: Vec::new(),
            root_node_index: 0,
        };
        let geometry = LevelGeometry {
            vertices: &[],
            vertex_spec_owners: &[],
            vertex_emissive_volumes: &[],
            reflection_probes: None,
            emissive_volumes: &[],
            area_glow_lights: &[],
            indices: &[],
            bvh: &empty_bvh,
            lights: &[],
            light_influences: &[],
            sh_volume: None,
            sh_storage: LevelGeometryShStorage::Legacy,
            probe_depth_tiles: None,
            lightmap: None,
            lightmap_streaming: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            mover_probe_channel: None,
            entity_shadow_lights: &[],
            shadowmask_atlas: None,
            sdf_atlas: None,
            lightmap_mode: postretro_level_loader::LightmapMode::default(),
            cell_draw_index: None,
            kinematic_geometry: None,
            cells: &[],
            texture_materials: &[],
            texture_surfaces: &[],
            sky: None,
        };
        self.install_level_geometry(&geometry, Default::default())
            .expect("level resources install");
    }

    /// How many publishes found their set built at another scene extent and
    /// rebuilt its extent-bound groups and fog target (the counted fallback).
    pub fn extent_rebuilds(&self) -> u64 {
        self.full.as_ref().map_or(0, |full| full.extent_rebuilds)
    }
}
