// Billboard draw recording: one draw per collection and blend from its own
// region of the shared instance buffer.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;

use super::upload::CollectionPlacement;
use super::{SmokeLevelCollections, SmokePass};
use crate::render::glossy_floor::ColourOutputs;

impl SmokePass {
    /// Record the uploaded additive sprites, one draw per collection.
    pub(in crate::render) fn record_additive(
        &self,
        level: &SmokeLevelCollections,
        pass: &mut wgpu::RenderPass<'_>,
        placements: &[CollectionPlacement<'_>],
    ) {
        pass.set_pipeline(&self.pipeline);
        self.record_blend(level, pass, placements, ParticleBlend::Additive);
    }

    /// Record the uploaded cutout sprites, one draw per collection.
    pub(in crate::render) fn record_cutout(
        &self,
        level: &SmokeLevelCollections,
        pass: &mut wgpu::RenderPass<'_>,
        placements: &[CollectionPlacement<'_>],
        outputs: ColourOutputs,
    ) {
        pass.set_pipeline(&self.cutout_pipelines[outputs as usize]);
        self.record_blend(level, pass, placements, ParticleBlend::Cutout);
    }

    /// Each draw binds its region by dynamic offset, which rebases `sprites[0]`
    /// in the shader to that region's first instance.
    fn record_blend(
        &self,
        level: &SmokeLevelCollections,
        pass: &mut wgpu::RenderPass<'_>,
        placements: &[CollectionPlacement<'_>],
        blend: ParticleBlend,
    ) {
        for placement in placements
            .iter()
            .filter(|placement| placement.blend == blend)
        {
            let Some(sheet) = level.sheets.get(placement.collection) else {
                continue;
            };
            pass.set_bind_group(1, &sheet.bind_group, &[]);
            pass.set_bind_group(6, &self.instance_bind_group, &[placement.offset]);
            // Non-indexed draw of 6 vertices per sprite.
            pass.draw(0..(placement.live_count * 6), 0..1);
        }
    }
}
