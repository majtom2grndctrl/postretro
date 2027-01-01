// Renderer model + mesh-pass resource methods: skinned model loading, mesh
// draw submission, and UV normalization.
// See: context/lib/resource_management.md

use super::material_plan::build_material_bind_group_with_plan;
use super::mesh_pass::{MeshPass, ModelAnimationData};
use super::*;
use crate::render::GpuDevice;
use postretro_render_cpu::material_plan::model_material_uniform_plan;
use postretro_render_cpu::texture_prep::{PreparedModelMaterials, prepare_model_materials};

impl Renderer {
    /// Load one skinned model into the active level set's models (or, with
    /// none, stage it for the next build): parse the glTF,
    /// resolve each submesh's material key (blake3 content-hash of the base-color
    /// PNG, the same recipe the level compiler uses to name `.prm` sidecars) to a
    /// `LoadedTexture`, build one bind group per distinct key, and upload to the
    /// mesh pass.
    ///
    /// Called once per distinct mesh model by the level-load model sweep (after
    /// classname dispatch). Returns `Some(tags)` on success (the model's glTF
    /// `extras` tags — currently unused by callers, a residual of the old spawn
    /// seam) or `None` on a load error, which logs a `warn!` naming the path and
    /// leaves the entry uncached (that model renders nothing).
    ///
    /// The renderer owns the GPU upload, cached skeleton, and all animation clips
    /// (inside the mesh pass's model cache); the per-frame draw list
    /// (`mesh_draws`) is supplied each frame by the render-frame mesh collector
    /// via [`set_mesh_draws`], not seeded here.
    ///
    /// Open path vs. cache key are deliberately decoupled. The glTF file is
    /// opened from `content_root.join(model_rel)` (every other asset joins the
    /// content root), but the model is cached under the VERBATIM `model_rel`
    /// string — that is the `MeshComponent.model` handle the spawn attaches and
    /// the per-frame planner groups by, so the key must match it exactly (a
    /// joined key would miss the planner's `models.get(&group.model)` lookup and
    /// silently drop every draw). Re-loading the same handle replaces the cache
    /// entry (idempotent upload).
    ///
    /// [`set_mesh_draws`]: Self::set_mesh_draws
    pub fn load_skinned_model(
        &mut self,
        model_rel: &str,
        content_root: &Path,
        prm_cache_root: &Path,
    ) -> Option<Vec<String>> {
        let (model_path, _) = resolve_model_open_path_and_handle(model_rel, content_root);
        let parsed = postretro_model::gltf_loader::load_model(&model_path);
        self.upload_parsed_skinned_model(model_rel, &model_path, &parsed, prm_cache_root)
    }

    /// [`load_skinned_model`](Self::load_skinned_model) for a glTF the caller
    /// already parsed. The level-load model sweep parses each file once and
    /// hands the same result to this upload and to the game-side hit-zone store,
    /// so neither re-reads the file nor re-hashes its source PNGs. `parsed` is
    /// borrowed: the sweep's other consumer still needs it, so the skeleton,
    /// clips and pose stack the mesh pass keeps are cloned here.
    ///
    /// `model_path` is the path the caller opened (`content_root.join(model_rel)`);
    /// it names the file in the failure warning. A parse error warns here, and
    /// the model stays uncached, exactly as when this method parsed it itself.
    pub fn upload_parsed_skinned_model(
        &mut self,
        model_rel: &str,
        model_path: &Path,
        parsed: &Result<
            postretro_model::gltf_loader::LoadedModel,
            postretro_model::gltf_loader::ModelLoadError,
        >,
        prm_cache_root: &Path,
    ) -> Option<Vec<String>> {
        // The verbatim cache key, the same value `resolve_model_open_path_and_handle`
        // pairs with the open path (see `load_skinned_model`'s doc).
        let handle = postretro_model::ModelHandle::from(model_rel.to_string());
        let model = match parsed {
            Ok(m) => m,
            Err(err) => {
                log::warn!(
                    "[Model] model load failed for {} : {err} — mesh pass idle",
                    model_path.display(),
                );
                return None;
            }
        };

        let prepared = prepare_model_materials(&model.submeshes, prm_cache_root);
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
        let mut samplers = SamplerMaps::default();
        let claim = postretro_memory::scope(
            postretro_memory::Family::Models,
            full.install_lifetime(true),
        );
        let entry = build_model_entry(
            device,
            queue.raw(),
            &full.material_bind(surface_depth),
            &mut samplers,
            model,
            prepared,
        );
        drop(claim);
        match full.level.as_mut() {
            // The active set is already published: its new samplers join the
            // renderer's maps now, as its publish would have merged them.
            Some(level) => {
                level.models.insert(handle, std::sync::Arc::new(entry));
                full.samplers.merge(samplers);
            }
            None => {
                full.pending_models
                    .insert(handle, std::sync::Arc::new(entry));
                full.pending_samplers.merge(samplers);
            }
        }

        log::info!(
            "[Model] skinned model uploaded: {} clip(s) parsed, {} tag(s)",
            model.clips.len(),
            model.tags.len(),
        );
        Some(model.tags.clone())
    }

    /// The clip metadata (name + duration) for a cached skinned model, in glTF
    /// (authored) index order, keyed by the same `model_handle` string
    /// `load_skinned_model` cached it under. Returns an empty `Vec` when the model
    /// is not cached or has no animation — no error, no panic.
    ///
    /// `pub` forwarder over the private `mesh_pass` clip-metadata seam. Consumed
    /// by the level-load model sweep (`main.rs`) to build the game-side clip
    /// tables.
    pub fn skinned_model_clip_metadata(
        &self,
        model_handle: &str,
    ) -> Vec<postretro_render_cpu::mesh_pass::ClipMetadata> {
        self.active_models()
            .clip_metadata(&postretro_model::ModelHandle::from(model_handle))
    }

    /// The local-space bound for a cached skinned model, keyed by the same
    /// `model_handle` string as [`Self::skinned_model_clip_metadata`].
    pub fn skinned_model_local_bounds(
        &self,
        model_handle: &str,
    ) -> postretro_render_data::cone_frustum::Aabb {
        self.active_models()
            .local_bounds(&postretro_model::ModelHandle::from(model_handle))
    }

    /// What the photosensitivity limiter judges a loaded skinned model's glow
    /// by, for `ModelGlowClamp::present`; `None` when the model is not cached.
    /// A dark source belongs to a model none of whose materials glows.
    pub fn skinned_model_glow_source(
        &self,
        model: &postretro_model::ModelHandle,
    ) -> Option<postretro_render_cpu::emissive_flash::EmissiveFlashSource> {
        self.active_models()
            .entry(model)
            .map(|entry| entry.glow_source)
    }

    /// Replace this frame's skinned-mesh instance list with the inputs emitted by
    /// the render-frame mesh collector (forward visibility and selected-static
    /// shadow relevance already classified, at interpolated transforms). Called
    /// once per frame in the collection sub-stage, before `render_frame_indirect`.
    /// The renderer plans these into per-model draw groups + palette runs and
    /// records the draws; it needs no world reference because classification
    /// already happened game-side.
    pub fn set_mesh_draws(
        &mut self,
        instances: &[postretro_render_cpu::mesh_instances::MeshInstanceInput],
    ) {
        self.full_mut().mesh_draws.clear();
        self.full_mut().mesh_draws.extend_from_slice(instances);
    }

    /// Replace this frame's ghost instances (`rendering_pipeline.md` §7.9):
    /// each a [`MeshPresentation::Ghost`] input at its mapped transform, culled
    /// at its mapped position and carrying its presented look. They share the
    /// skinned palette/instance budget, plan after every real drawable mesh,
    /// and draw unlit through the mod's `render.ghosts` mode, never into
    /// shadow depth.
    ///
    /// [`MeshPresentation::Ghost`]: postretro_render_cpu::mesh_instances::MeshPresentation::Ghost
    pub fn set_ghost_mesh_draws(
        &mut self,
        instances: &[postretro_render_cpu::mesh_instances::MeshInstanceInput],
    ) {
        self.full_mut().ghost_mesh_draws.clear();
        self.full_mut()
            .ghost_mesh_draws
            .extend_from_slice(instances);
    }

    /// Replace this frame's mover ghosts (`rendering_pipeline.md` §7.9): each a
    /// mover's geometry at a link's mapped model with its presented look,
    /// already culled at its mapped bounds. A mover in two links arrives twice
    /// and draws twice. Drawn unlit through the mod's `render.ghosts` mode, after
    /// the skinned ghosts; never into shadow depth or occluder bounds.
    pub fn set_kinematic_ghost_draws(
        &mut self,
        instances: &[postretro_render_cpu::ghost_instance::KinematicGhostInstance],
    ) {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        // Ghost bounds resolve through the active level's mover geometry.
        let Some(level) = full.level.as_ref() else {
            full.kinematic_ghost.clear();
            return;
        };
        full.kinematic_ghost
            .upload(device, queue, instances, &level.kinematic);
    }

    /// Replace this frame's projectile billboard ghosts, as `(collection,
    /// packed ghost sprites)` per sprite collection
    /// (`ghost_instance::pack_ghost_sprite_instance`), already culled at their
    /// mapped positions. Drawn unlit and additively after the billboards, in
    /// both `render.ghosts` modes.
    pub fn set_billboard_ghost_draws<'a>(
        &mut self,
        collections: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        full.billboard_ghost.upload(device, queue, collections);
    }

    /// Upload this frame's cull-split kinematic mover instances. The visible
    /// subset feeds beauty draws; every present mover stays in the transform
    /// buffer so shadow depth can cone-cull independently of camera PVS.
    pub fn set_kinematic_mover_draws(
        &mut self,
        visible_instances: &[kinematic_brush::KinematicMoverInstance],
        shadow_instances: &[kinematic_brush::KinematicMoverInstance],
    ) {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        full.kinematic_mover_draws.clear();
        full.kinematic_mover_draws
            .extend_from_slice(visible_instances);
        full.kinematic_mover_shadow_draws.clear();
        full.kinematic_mover_shadow_draws
            .extend_from_slice(shadow_instances);
        // Mover ids resolve through the active level's geometry; with none
        // installed no mover draws.
        let Some(level) = full.level.as_ref() else {
            full.kinematic_brush.clear_frame_draws();
            return;
        };
        full.kinematic_brush.upload_instances(
            device,
            queue,
            &level.kinematic,
            &full.kinematic_mover_draws,
            &full.kinematic_mover_shadow_draws,
        );
    }

    /// Replace this frame's kinematic mover bounds with `aabbs`, one per
    /// present mover. Every one of them receives light, so each can promote a
    /// static light; the shadow passes take only those that cast. A mover whose
    /// every brush is see-through is lit and shadowed like any other, and casts
    /// nothing. With no level installed both lists stay empty.
    ///
    /// The render collector must call this before `render_frame_indirect`; an
    /// empty slice clears stale movers so static-only maps retain their existing
    /// promotion behavior.
    pub fn set_mover_aabbs(&mut self, aabbs: &[rigid_occluder_depth::MoverOccluderAabb]) {
        let full = self.full_mut();
        full.mover_receiver_aabbs.clear();
        full.mover_occluder_aabbs.clear();
        let Some(level) = full.level.as_ref() else {
            return;
        };
        full.mover_receiver_aabbs.extend_from_slice(aabbs);
        full.mover_occluder_aabbs
            .extend(aabbs.iter().filter(|mover| {
                level.kinematic.casts_shadow(mover.mover_id)
                    || full.cutout_shadow_spike.casts()
                        && level.kinematic.casts_holed_shadow(mover.mover_id)
            }));
    }

    /// Replace this frame's mover travel states: one per present mover, its
    /// travel fraction after the author ramp. The renderer stores them for
    /// mover state lighting; a mover with no state composes ungated. With no
    /// level installed the states are dropped, so none is read as the next
    /// level's; level install and release empty them too.
    pub fn set_mover_travel(&mut self, states: &[MoverTravel]) {
        let Some(full) = self.full.as_mut() else {
            return;
        };
        if full.level.is_none() {
            full.mover_travel.clear();
            return;
        }
        full.mover_travel.replace(states);
    }

    /// Reset per-level transient mesh-pass state at level load. `pub` forwarder
    /// over the private `mesh_pass`; the app's parse-and-upload model sweep
    /// calls it before its first upload. Publishing a level set resets the
    /// same state on its own (`reset_level_frame_state`). Empties the
    /// per-entity palette cache: entity seeds are not stable across levels, so
    /// stale state must not survive.
    pub fn clear_mesh_pass_for_level_load(&mut self) {
        self.queue.assert_empty("level mesh install");
        self.full_mut().mesh_pass.clear_for_level_load();
    }

    /// The active set's models, else those staged for the next build.
    fn active_models(&self) -> &super::mesh_pass::LevelModels {
        let full = self.full();
        full.level
            .as_ref()
            .map_or(&full.pending_models, |level| &level.models)
    }

    /// Normalize texel-space UVs on static world and kinematic mover vertices
    /// to `[0,1]` using the diffuse-texture dimensions just installed by
    /// `install_textures`. Runs on the main thread between `install_textures`
    /// and `install_level_geometry`. Reads `texture.width()`/`height()` off
    /// the wgpu textures `install_textures` staged (else the active level's)
    /// so the dimensions always match the actual upload.
    pub fn normalize_world_uvs(&self, world: &mut postretro_level_loader::LevelWorld) {
        let full = self.full();
        let loaded: &[LoadedTexture] = match (&full.pending_textures, &full.level) {
            (Some(pending), _) => &pending.loaded_textures,
            (None, Some(level)) => &level.loaded_textures,
            (None, None) => &[],
        };
        let texture_dimensions: Vec<(u32, u32)> = loaded_texture_dimensions(loaded)
            .into_iter()
            .map(|[width, height]| (width, height))
            .collect();
        postretro_render_cpu::uv_normalize::normalize_world_uvs_with_dims(
            world,
            &texture_dimensions,
        );
    }
}

/// One skinned model's GPU entry: its prepared materials uploaded and bound
/// (one texture bundle per distinct key, one bind group per distinct (key,
/// glow strength) material, shared by the submeshes that reuse it) and its
/// mesh uploaded with the skeleton, clips and pose stack cloned in.
/// The character-model samplers it needs that `bind`'s renderer maps lack are
/// created into `samplers`. Shared by `upload_parsed_skinned_model` and the
/// upload thread's model part.
///
/// Dedup: the dedup + range bookkeeping and each key's sidecar read, parse
/// and plan are the GPU-free [`prepare_model_materials`], which a level load
/// runs on its pool; this is the thin GPU layer. A key whose sidecar is
/// absent or garbled already degraded to a placeholder there. A model binds
/// every slot of its bundle; the shader never reads the surface map.
pub(in crate::render) fn build_model_entry(
    device: &GpuDevice,
    queue: &dyn crate::render::queue_writes::QueueWrites,
    bind: &super::renderer_textures::MaterialBindContext<'_>,
    samplers: &mut SamplerMaps,
    model: &postretro_model::gltf_loader::LoadedModel,
    materials: PreparedModelMaterials,
) -> super::mesh_pass::ModelEntry {
    let PreparedModelMaterials {
        plan,
        textures,
        glow_source,
    } = materials;
    // One texture bundle per distinct key, parallel to `plan.distinct_keys`.
    // Each stays on the entry, beside the bind groups that keep it alive on
    // the GPU, so its ledger rows live as long.
    let material_textures: Vec<LoadedTexture> = textures
        .iter()
        .map(|prepared| upload_prepared_texture(device, queue, prepared))
        .collect();
    // One bind group per distinct (key, glow strength) material, parallel to
    // `plan.materials`, so each submesh draw indexes into it.
    let mut material_uniforms = Vec::with_capacity(plan.materials.len());
    let material_bind_groups: Vec<wgpu::BindGroup> = plan
        .materials
        .iter()
        .map(|material| {
            let tex = &material_textures[material.texture];
            let key_hex = &plan.distinct_keys[material.texture];
            let character_model_sampler =
                samplers.character(bind.renderer_samplers, device, tex.mip_count);
            // Skinned models are outside Surface Depth's scope: they never
            // read the bundle's surface map, so their uniform is flat
            // whatever the player's setting says, and nothing rewrites it. Its buffer
            // is held beside the textures only so its ledger row lives as
            // long as the group.
            let binding = build_material_bind_group_with_plan(
                device,
                bind.texture_bgl,
                tex,
                &character_model_sampler,
                model_material_uniform_plan(material.emissive_strength),
                bind.surface_depth,
                &format!(
                    "Skinned Model Material {key_hex} glow {}",
                    material.emissive_strength
                ),
            );
            material_uniforms.push(binding.uniform_buffer);
            binding.bind_group
        })
        .collect();
    // The resulting Vec is moved into the mesh pass (ownership transfer), so
    // each slot must hold its own handle. Clone the shared handle (cheap Arc
    // clone inside wgpu) for submeshes that reuse a distinct material.
    let submesh_materials = plan
        .draws
        .into_iter()
        .map(|draw| (material_bind_groups[draw.material].clone(), draw.indices))
        .collect();

    let postretro_model::gltf_loader::LoadedModel {
        mesh,
        skeleton,
        clips,
        pose_masks,
        pose_stack,
        ..
    } = model;
    // Name every parsed clip so a multi-clip asset surfaces its full set in
    // the load log. Per-instance sample parameters select cached clips.
    // Joined as "name (1.23s)" in glTF order.
    if !clips.is_empty() {
        let clip_summary = clips
            .iter()
            .map(|clip| format!("'{}' ({:.2}s)", clip.name, clip.duration))
            .collect::<Vec<_>>()
            .join(", ");
        log::info!(
            "[Model] skinned model animation: {} clip(s) [{}], {} joints",
            clips.len(),
            clip_summary,
            skeleton.joints.len(),
        );
    }
    // The full clip set is handed to the entry; per-instance sample
    // parameters select clips during palette sampling.
    let mut entry = MeshPass::upload_model(
        device,
        mesh,
        submesh_materials,
        ModelAnimationData {
            skeleton: skeleton.clone(),
            clips: clips.clone(),
            pose_stack: pose_stack.clone(),
            action_mask: postretro_model::anim::ActionLayerMask::from_upper_body(
                pose_masks.upper_body,
            ),
        },
        glow_source,
    );
    entry.uploaded.material_textures = material_textures;
    entry.uploaded.material_uniforms = material_uniforms;
    entry
}

pub(super) fn loaded_texture_dimensions(textures: &[LoadedTexture]) -> Vec<[u32; 2]> {
    textures
        .iter()
        .map(|tex| [tex.diffuse_texture.width(), tex.diffuse_texture.height()])
        .collect()
}

#[cfg(test)]
mod skinned_model_material_tests {
    use postretro_level_format::prm::{PrmReadError, PrmSlot};
    use postretro_render_cpu::loaded_texture::{TextureSlotPolicy, texture_slot_plan};
    use postretro_render_cpu::material_plan::model_material_uniform_plan;
    use postretro_render_cpu::surface_depth::SurfaceDepthQuality;

    // A skinned model binds its `_e` slot, and its uniform packs the
    // submesh's own glow strength at every Surface Depth tier.
    #[test]
    fn a_skinned_model_binds_its_emissive_sibling_and_packs_its_strength() {
        let absent: [Result<PrmSlot, PrmReadError>; 4] =
            std::array::from_fn(|_| Err(PrmReadError::NotPresent));
        let plan = texture_slot_plan(&absent, TextureSlotPolicy::ModelBundle);
        assert!(plan.consume[3], "a model binds its `_e` slot");
        for strength in [0.0f32, 3.0] {
            let uniform = model_material_uniform_plan(strength);
            for quality in SurfaceDepthQuality::ALL {
                assert_eq!(uniform.uniform_bytes(quality)[4..8], strength.to_le_bytes());
            }
        }
    }
}
