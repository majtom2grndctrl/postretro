// Skinned-mesh per-frame uploads: instance SSBO, bone palette and viewmodel camera.
// See: context/lib/rendering_pipeline.md §9

use postretro_model::BonePaletteEntry;
use postretro_model::anim::PosedModel;
use postretro_model::fade_store::FadePoseStore;
use postretro_render_cpu::ghost_instance::GhostInstanceLook;
use postretro_render_cpu::mesh_instances::{MAX_PALETTE_ENTRIES, MeshFramePlan};
use postretro_render_cpu::model_glow::PresentedGlow;

use super::pose::sample_instance;
use super::{BONE_PALETTE_ENTRY_SIZE, INSTANCE_ENTRY_SIZE, LevelModels, MeshPass};
use crate::render::UNIFORM_SIZE;

/// Pack one instance's SSBO bytes (model matrix column-major + base index +
/// receiver-bias scale). The scale occupies `Instance.base_and_pad.y` as f32
/// bits, preserving the WGSL record's 80-byte stride. The `zw` lanes belong to
/// the pass that draws the instance: a ghost's packed look
/// (`skinned_ghost.wgsl`), else `z` bit 0 set where the near-camera dissolve
/// skips it (`skinned_mesh.wgsl`), with the presented glow in the rest of both
/// lanes ([`PresentedGlow::pack`]). An instance that declares no glow leaves
/// those bits 0.
pub(super) fn build_instance_entry(
    model: glam::Mat4,
    base_index: u32,
    shadow_bias_scale: f32,
    ghost_look: Option<GhostInstanceLook>,
    skips_near_dissolve: bool,
    glow: Option<PresentedGlow>,
) -> [u8; INSTANCE_ENTRY_SIZE] {
    let mut bytes = [0u8; INSTANCE_ENTRY_SIZE];
    let cols = model.to_cols_array();
    for (i, v) in cols.iter().enumerate() {
        let off = i * 4;
        bytes[off..off + 4].copy_from_slice(&v.to_ne_bytes());
    }
    // Base index at offset 64 (x) and bias scale bits at 68 (y).
    bytes[64..68].copy_from_slice(&base_index.to_ne_bytes());
    bytes[68..72].copy_from_slice(&shadow_bias_scale.to_bits().to_ne_bytes());
    if let Some(look) = ghost_look {
        let [z, w] = look.pack();
        bytes[72..76].copy_from_slice(&z.to_ne_bytes());
        bytes[76..80].copy_from_slice(&w.to_ne_bytes());
    } else {
        let [glow_color, glow_strength] = glow.map_or([0; 2], PresentedGlow::pack);
        let z = u32::from(skips_near_dissolve) | glow_color;
        bytes[72..76].copy_from_slice(&z.to_ne_bytes());
        bytes[76..80].copy_from_slice(&glow_strength.to_ne_bytes());
    }
    bytes
}

impl MeshPass {
    /// Initialize the shared bone palette to identity (bind pose) before the
    /// first sampled frame, so any un-sampled run renders in bind pose rather
    /// than reading uninitialized buffer memory.
    pub fn upload_identity_palette(&self, queue: &wgpu::Queue) {
        let identity = BonePaletteEntry {
            matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
        };
        let entries = vec![identity; MAX_PALETTE_ENTRIES];
        queue.write_buffer(&self.palette_buffer, 0, bytemuck::cast_slice(&entries));
    }

    /// Plan-sample-upload step: write this frame's per-instance SSBO entries and
    /// sample every instance's clip into its bone-palette run. NO draws recorded.
    ///
    /// This is the pose/upload HOIST: the renderer runs it AFTER
    /// `update_dynamic_light_slots` and BEFORE the spot-shadow depth loop, so the
    /// skinned-depth pass (shadow occluders) and the forward mesh draw both read
    /// the SAME already-posed `palette_buffer`/`instance_buffer`. Nothing rewrites
    /// these buffers between the shadow loop and the forward draw, so there is no
    /// one-frame pose lag between an entity and its shadow.
    ///
    /// For each planned instance: pack its SSBO entry (model matrix + palette
    /// base), then sample its pose into the palette at that base per the
    /// instance's resolved [`MeshSampleParams`] — a single clip
    /// ([`postretro_model::anim::sample_clip_looped`]), a clip→clip blend, or a
    /// snapshot→clip blend, under any action layer. All sample times arrive in the
    /// params (the collector computed them from the animation clock), so the pass
    /// holds no render-clock of its own. The optional pose-sampling measurement uses
    /// an `Instant`, not the render clock.
    ///
    /// `fades` holds the poses the draw collectors captured, read here only. An
    /// interrupted fade it holds nothing for draws its fallback.
    ///
    /// Cull is the caller's job — see [`postretro_render_cpu::mesh_pass::mesh_visible_in_views`];
    /// the plan already holds only surviving, in-budget instances.
    pub fn plan_and_upload(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        models: &LevelModels,
        plans: &[&MeshFramePlan],
        fades: &FadePoseStore,
        scratch: &mut Vec<BonePaletteEntry>,
        cpu: &postretro_stage_timing::StageFrame<crate::render::cpu_stages::RenderStage>,
    ) {
        if plans.iter().all(|plan| plan.groups.is_empty()) {
            self.palette_cache.end_frame();
            return;
        }

        let Self {
            palette_cache,
            instance_buffer,
            palette_buffer,
            ..
        } = self;

        for plan in plans {
            for group in &plan.groups {
                let Some(entry) = models.entry(&group.model) else {
                    // Planner only emits groups for cached models, but guard anyway.
                    continue;
                };
                let model = &entry.uploaded;
                let posed = PosedModel {
                    skeleton: &model.skeleton,
                    clips: &entry.clips,
                    pose_stack: &model.pose_stack,
                    action_mask: &model.action_mask,
                };

                for (i, inst) in group.instances.iter().enumerate() {
                    let instance_index = group.instance_offset as usize + i;
                    let entry = build_instance_entry(
                        inst.transform,
                        inst.palette_base,
                        inst.shadow_bias_scale,
                        inst.ghost_look,
                        inst.skips_near_dissolve,
                        inst.glow,
                    );
                    queue.write_buffer(
                        instance_buffer,
                        (instance_index * INSTANCE_ENTRY_SIZE) as u64,
                        &entry,
                    );

                    // Time-slicing decision. Sample when the collector asked
                    // for a resample OR the cache misses (a re-entering instance with
                    // no cached run must sample, never show a stale pose). Otherwise
                    // re-upload the cached run with no sampling.
                    if palette_cache.must_sample(inst.palette_cache_key, inst.resample) {
                        // RESAMPLE: sample this instance's pose, upload it, and refresh
                        // the cache with the freshly sampled run.
                        let sample_scope =
                            cpu.scope(crate::render::cpu_stages::RenderStage::MeshPoseSampling);
                        sample_instance(
                            posed,
                            &inst.sample,
                            inst.pose_inputs.as_ref(),
                            inst.fade_owner,
                            fades,
                            scratch,
                        );
                        drop(sample_scope);
                        cpu.add_count(crate::render::cpu_stages::RenderStage::MeshPoseSamples, 1);
                        if !scratch.is_empty() {
                            queue.write_buffer(
                                palette_buffer,
                                inst.palette_base as u64 * BONE_PALETTE_ENTRY_SIZE as u64,
                                bytemuck::cast_slice(scratch),
                            );
                            // Refresh the cache so a future skipped frame re-uploads
                            // THIS pose. Reuses the entry's `Vec` storage in place.
                            palette_cache.store(inst.palette_cache_key, scratch);
                        }
                    } else if let Some(cached) = palette_cache.touch_cached(inst.palette_cache_key)
                    {
                        // SKIP: re-upload the cached run at this frame's palette base
                        // (the base can move frame to frame as the dense plan repacks).
                        // No sampling, no allocation.
                        if !cached.is_empty() {
                            queue.write_buffer(
                                palette_buffer,
                                inst.palette_base as u64 * BONE_PALETTE_ENTRY_SIZE as u64,
                                bytemuck::cast_slice(cached),
                            );
                        }
                    }
                }
            }
        }

        // Evict cache entries not touched this frame, so the cache holds exactly
        // this frame's planned instances (bounded by MAX_INSTANCES / the palette
        // budget) and a culled-out entity's stale run does not linger.
        palette_cache.end_frame();
    }

    /// Upload the tight view-projection used exclusively by the viewmodel pass.
    /// The viewmodel's group 0 is the main frame's bytes with only this
    /// view-projection replaced, so the weapon shades with the main eye,
    /// specular style and clock ([`viewmodel_uniform_bytes`]).
    pub(in crate::render) fn write_viewmodel_view_projection(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        view_projection: glam::Mat4,
    ) {
        self.viewmodel_view_projection = view_projection;
        self.write_viewmodel_uniform(queue);
    }

    /// Take this frame's main group-0 bytes for the viewmodel buffer. Either
    /// write may come first in a frame; each rewrites the buffer from both
    /// halves, so the later one leaves this frame's bytes.
    pub(in crate::render) fn write_viewmodel_main_uniform(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        main: &[u8; UNIFORM_SIZE],
    ) {
        self.viewmodel_main_uniform = *main;
        self.write_viewmodel_uniform(queue);
    }

    fn write_viewmodel_uniform(&self, queue: &crate::render::uploads::UploadQueue) {
        let data =
            viewmodel_uniform_bytes(&self.viewmodel_main_uniform, self.viewmodel_view_projection);
        queue.write_buffer(&self.viewmodel_uniform_buffer, 0, &data);
    }

    pub(in crate::render) fn viewmodel_uniform_bind_group(&self) -> &wgpu::BindGroup {
        &self.viewmodel_uniform_bind_group
    }
}

/// The viewmodel's group-0 bytes: `main` with only the leading view-projection
/// replaced by the viewmodel's tight one.
pub(in crate::render) fn viewmodel_uniform_bytes(
    main: &[u8; UNIFORM_SIZE],
    view_projection: glam::Mat4,
) -> [u8; UNIFORM_SIZE] {
    let mut data = *main;
    for (index, value) in view_projection.to_cols_array().iter().enumerate() {
        let offset = index * std::mem::size_of::<f32>();
        data[offset..offset + std::mem::size_of::<f32>()].copy_from_slice(&value.to_ne_bytes());
    }
    data
}
