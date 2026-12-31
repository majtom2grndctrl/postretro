// Publishing and releasing level sets: publish makes a built set the one
// frames read and runs every level-boundary reset there (never at build);
// release drops exactly one set and creates nothing; both share the
// extent-bound group build and rebuild.
// See: context/plans/done/level-load-pipeline/index.md (Per-load renderer resources, Settings and scene extent)

use super::super::level_build::{LevelBuildContext, SceneTargetTextures};
use super::super::level_resource_set::{
    LevelExtentGroups, LevelSetId, LevelShadowTier, PreviousLevelSet,
};
use super::super::renderer_types::FullRenderer;
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::in_family;
use postretro_memory::Family;
use postretro_render_cpu::render_extent::Extent;

/// Build one set's extent-bound groups at the build's snapshot extent: the
/// spot pool's group 5 over its tier's textures, the SDF shadow factor target
/// and scene depth, and the fog scatter target at `fog_pixel_scale` with its
/// groups. Reads the scene targets the context captured; writes nothing
/// renderer-wide.
pub(super) fn build_level_extent_groups(
    device: &GpuDevice,
    ctx: &LevelBuildContext,
    shadow: &LevelShadowTier,
    fog_pixel_scale: u32,
) -> LevelExtentGroups {
    let scene = &ctx.scene;
    LevelExtentGroups {
        extent: scene.extent,
        generation: scene.generation,
        spot_shadow: shadow.tier.spot.bind_group(
            device,
            &ctx.spot_shadow_bgl,
            &scene.sdf_shadow_view,
            &scene.depth_view,
            scene.cube_sampling_view.as_ref(),
        ),
        fog: in_family(Family::Fog, || {
            ctx.fog.build_target(
                device,
                scene.extent.width,
                scene.extent.height,
                fog_pixel_scale,
                &scene.depth_view,
            )
        }),
        _scene_textures: scene.textures.clone(),
    }
}

/// Rebuild every extent-bound group `level` holds over the renderer's
/// current scene targets at `extent`: the spot pool's group 5, the fog
/// scatter target and its groups, the SDF shadow group 1 and the fluid
/// reflection targets with their groups 5. Call after the renderer's scene
/// targets exist at `extent`.
pub(in crate::render) fn rebuild_level_extent_groups(
    device: &GpuDevice,
    full: &FullRenderer,
    level: &mut LevelResourceSet,
    extent: Extent,
) {
    let _set_lifetime = postretro_memory::lifetime(level.id.lifetime());
    let cube_sampling_view = full.cube_shadow_pool.as_ref().map(|p| &p.sampling_view);
    level.extent.spot_shadow = level.shadow.tier.spot.bind_group(
        device,
        &full.spot_shadow_bgl,
        &full.sdf_shadow_pass.shadow_view,
        &full.depth_view,
        cube_sampling_view,
    );
    in_family(Family::Fog, || {
        full.fog.resize_target(
            device,
            &mut level.extent.fog,
            extent.width,
            extent.height,
            &full.depth_view,
        )
    });
    in_family(Family::Shadows, || {
        full.sdf_shadow_pass
            .rebind_level_extent(device, &mut level.sdf_shadow, &full.depth_view)
    });
    level.extent.extent = extent;
    level.extent.generation = full.scene_targets_generation;
    level.extent._scene_textures = SceneTargetTextures::current(full);
}

impl Renderer {
    /// Make the built set `id` the active set, the only one frames read, and
    /// run the level-boundary work there: when the set was built at another
    /// scene extent, or over scene targets recreated since, its extent-bound
    /// groups and fog target rebuild once (counted by
    /// [`Renderer::extent_rebuilds`]); its own reflection targets are lent to
    /// the fluid and planar passes, and re-keyed only if the kept reflection
    /// tier moved since its build (counted by
    /// [`Renderer::reflection_tier_rebuilds`]); its glossy targets, which no
    /// set's build makes, are built at the kept tier and the current scene
    /// once the replaced set has given its own up (counted by
    /// [`Renderer::glossy_target_builds`]), so a level change never holds
    /// two sets of them; its sampler map merges into the renderer's add-only
    /// maps; its materials' uniforms are rewritten in place if the Surface
    /// Depth tier moved since they were written; the active spot pool and
    /// depth caches point at its shadow tier, every slot unoccupied and every
    /// cache layer cold; and per-frame draw inputs the previous level's ids
    /// index clear. `previous` says what
    /// becomes of the set it replaces: retired, or kept resident (its key
    /// returned) without its glossy targets. Publishing the active set, or
    /// an unknown key, changes nothing and returns `None`.
    pub fn publish_level_set(
        &mut self,
        id: LevelSetId,
        previous: PreviousLevelSet,
    ) -> Option<LevelSetId> {
        let scene = self.scene_extent();
        let surface_depth = self.surface_depth;
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let Some(index) = full.resident_levels.iter().position(|level| level.id == id) else {
            if full.level.as_ref().is_none_or(|level| level.id != id) {
                log::warn!("[Renderer] publish of unknown level set {id:?} ignored");
            }
            return None;
        };
        let mut level = full.resident_levels.remove(index);
        // The replaced set's reflection targets go back to it, building nothing.
        let replaced_fluid = full.fluid_surface.take_level_targets();
        let replaced_mirror = full.planar_reflection.take_level_targets();
        let extent_changed = level.extent.extent != scene
            || level.extent.generation != full.scene_targets_generation;
        if extent_changed {
            rebuild_level_extent_groups(device, full, &mut level, scene);
            full.extent_rebuilds += 1;
        }
        if level.surface_depth != surface_depth {
            rewrite_level_surface_depth(queue, &level.gpu_textures, surface_depth);
            level.surface_depth = surface_depth;
            log::info!(
                "[Renderer] Surface Depth: {:?} at {}x range as the level publishes ({} materials)",
                surface_depth.quality,
                surface_depth.range,
                level.gpu_textures.len(),
            );
        }
        full.samplers.absorb(&mut level.samplers);
        shadow_pools::publish_shadow_tier(full, &level.shadow);
        reset_level_frame_state(full);
        full.fluid_surface
            .lend_level_targets(std::mem::take(&mut level.fluid_targets));
        full.planar_reflection
            .lend_level_targets(std::mem::take(&mut level.mirror_targets));
        // The verdict an off-main build keyed its planar targets by is the
        // app's for this level; the oracle's sets carry none and keep the
        // verdict the app set before them.
        if let Some(candidate) = level.planar_app_candidate {
            full.fluid_surface.set_planar_app_candidate(candidate);
        }
        level.lane_rank.set_running(true);
        // Its rows go on as the held frames left them.
        level.held_light = None;
        if let Some(streaming) = level.sh_streaming.as_mut() {
            streaming.enter_play();
        }
        let kept = match (full.level.replace(level), previous) {
            (Some(mut replaced), PreviousLevelSet::KeepResident) => {
                replaced.lane_rank.set_running(false);
                if let Some(streaming) = replaced.sh_streaming.as_mut() {
                    streaming.hold_compose();
                }
                replaced.fluid_targets = replaced_fluid;
                replaced.mirror_targets = replaced_mirror;
                // Only the published set holds glossy targets; this one
                // builds them again at its own publish.
                if let Some(glossy) = replaced.glossy.as_mut() {
                    glossy.release_targets();
                }
                let kept = replaced.id;
                full.resident_levels.push(replaced);
                Some(kept)
            }
            (Some(replaced), PreviousLevelSet::Retire) => {
                drop((replaced_fluid, replaced_mirror));
                full.retire_level_set(replaced);
                None
            }
            (None, _) => None,
        };
        // What publish builds belongs to the published set.
        let _set_lifetime = postretro_memory::lifetime(id.lifetime());
        let before = gpu_creation_counts();
        in_family(Family::Fluid, || {
            self.reconcile_published_fluid_targets(extent_changed)
        });
        // A set built at the kept tier and the current scene targets lends
        // its own and builds nothing here; anything built means the tier
        // moved since its build (an extent rebuild already counted above).
        if !extent_changed && gpu_creation_counts().since(before).total() > 0 {
            self.full_mut().reflection_tier_rebuilds += 1;
        }
        // The glossy targets, after the replaced set gave its own up: built
        // once, at the kept tier and the current scene extent.
        let before = gpu_creation_counts();
        self.sync_glossy_target();
        if gpu_creation_counts().since(before).total() > 0 {
            self.full_mut().glossy_target_builds += 1;
        }
        kept
    }

    /// The geometry install the set `id` logged when it was built, active or
    /// resident; `None` for no such set.
    pub fn level_set_geometry_install(&self, id: LevelSetId) -> Option<GeometryInstallTiming> {
        let level = self.level_set(id).ok()?;
        Some(level.geometry_install.clone())
    }

    /// Drop exactly the set `id`, active or resident, and create nothing.
    /// Releasing the active set leaves no active set (frames record the
    /// empty scene) and clears the per-frame inputs that indexed it; every
    /// other set stays bound and drawable. Returns whether a set was dropped.
    pub fn release_level_set(&mut self, id: LevelSetId) -> bool {
        if self.active_level_set() == Some(id) {
            drop(self.retire_active_level_set());
            return true;
        }
        self.queue.assert_empty("level unload");
        let full = self.full_mut();
        let Some(index) = full.resident_levels.iter().position(|level| level.id == id) else {
            return false;
        };
        let level = full.resident_levels.remove(index);
        full.retire_level_set(level);
        true
    }
}
