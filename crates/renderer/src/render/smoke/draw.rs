// Billboard draw recording: one draw per collection from its own region of the
// shared instance buffer.
// See: context/lib/rendering_pipeline.md §7.4

use super::{SmokeLevelCollections, SmokePass};
use crate::render::GpuDevice;

impl SmokePass {
    /// Upload every collection's packed sprite instances into the single shared
    /// buffer and record one draw call per collection from its own region.
    ///
    /// Each `(collection, packed_bytes)` slice carries
    /// `live_count * SPRITE_INSTANCE_SIZE` bytes (packed by
    /// `scripting::systems::particle_render::pack_particle_instance`). The caller
    /// batches all emitters sharing a collection into one slice — that batching
    /// happens upstream in `ParticleRenderCollector::collect`
    /// (`scripting/systems/particle_render.rs`), which buckets particles by
    /// `SpriteVisual.collection`; `record_draws` itself is unaware of emitter
    /// boundaries — so a collection still issues exactly one draw — N collections
    /// produce N draws.
    ///
    /// **Buffer sizing / growth.** The frame's regions are laid out back-to-back,
    /// each padded up to the 256-byte storage dynamic-offset alignment so its
    /// start offset is a legal dynamic offset (the 32-byte per-instance stride is
    /// unchanged *within* a region). The group-6 bind group binds an explicit
    /// `window` (a monotonic high-water mark of the largest single collection's
    /// padded region), so wgpu's `maximum_dynamic_offset = capacity - window`
    /// stays `>= last_offset`. The buffer is recreated larger when
    /// `last_offset + window` exceeds capacity, and the bind group is rebuilt
    /// when the buffer object or the window changes — there is **no
    /// per-collection cap**, so a single collection may exceed the old fixed
    /// 4096-sprite buffer without silent truncation.
    ///
    /// Each collection is uploaded once at its own offset (no redundant offset-0
    /// re-upload per collection) and drawn via the dynamic-offset bind group,
    /// which rebases `sprites[0]` in the shader to that region's first instance.
    pub fn record_draws<'a>(
        &'a mut self,
        level: &SmokeLevelCollections,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        pass: &mut wgpu::RenderPass<'a>,
        collections: &[(&str, &[u8])],
    ) {
        let Some(placements) = self.upload_instances(device, queue, collections) else {
            return;
        };

        pass.set_pipeline(&self.pipeline);
        for placement in &placements {
            let Some(sheet) = level.sheets.get(placement.collection) else {
                continue;
            };
            pass.set_bind_group(1, &sheet.bind_group, &[]);
            pass.set_bind_group(6, &self.instance_bind_group, &[placement.offset]);
            // Non-indexed draw of 6 vertices per sprite, rebased to this
            // collection's region by the group-6 dynamic offset.
            pass.draw(0..(placement.live_count * 6), 0..1);
        }
    }
}
