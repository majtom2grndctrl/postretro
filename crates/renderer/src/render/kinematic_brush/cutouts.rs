// A view's cutout mover faces: the depth draws that cut their holes, and the
// colour draws of those with relief.
// See: context/lib/rendering_pipeline.md §7.2, §7.3

use postretro_render_cpu::frame_uniforms::SpecularStyle;

use super::see_through::{SeeThroughMoverPipelines, SeeThroughNeeds};
use super::{KinematicBrushPass, KinematicLevelState, MoverView};
use crate::render::GpuMaterial;
use crate::render::glossy_floor::ColourOutputs;

impl KinematicLevelState {
    /// Whether any mover has a cutout face.
    pub(in crate::render) fn has_cutouts(&self) -> bool {
        self.has_cutouts
    }

    /// What this level's movers wear over `materials`.
    pub(super) fn see_through_needs(&self, materials: &[GpuMaterial]) -> SeeThroughNeeds {
        SeeThroughNeeds {
            cutout: self.has_cutouts,
            carved_cutout: self
                .movers
                .iter()
                .flat_map(|mover| &mover.cutout_ranges)
                .any(|range| range.material(materials).can_march),
            glass: !self.panes.is_empty(),
        }
    }
}

impl KinematicBrushPass {
    /// The pipelines a level build readies for its see-through movers.
    pub(in crate::render) fn see_through_pipelines(
        &self,
    ) -> &std::sync::Arc<SeeThroughMoverPipelines> {
        &self.see_through
    }

    /// Append `view`'s cutout mover faces to its open depth pre-pass, dropping
    /// their holes, after every opaque mover face: this pipeline's layout holds
    /// a group the opaque one leaves out, and no opaque mover draw may follow
    /// it in the pass (`see_through.rs`).
    pub(super) fn record_cutout_depth(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        level: &KinematicLevelState,
        materials: &[GpuMaterial],
        view: MoverView,
    ) {
        if !level.has_cutouts {
            return;
        }
        let mut bound = false;
        for active in self.view_draws(level, view) {
            for range in &level.movers[active.mover_draw_index].cutout_ranges {
                if !bound {
                    let Some(pipeline) = self.see_through.cutout_depth() else {
                        debug_assert!(false, "a level build prepares its movers' cutouts");
                        return;
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(3, &self.instance_bind_group, &[]);
                    bound = true;
                }
                range.record_range(pass, materials, active.instance_index);
            }
        }
    }

    /// `view`'s cutout faces with relief, through the copy that marches and
    /// fills as [`Self::record_cutout_depth`] cut them. [`Self::record_draws`]
    /// has bound the rest of the pass's groups, which the copy shares.
    pub(super) fn record_carved_cutouts(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        level: &KinematicLevelState,
        materials: &[GpuMaterial],
        view: MoverView,
        outputs: ColourOutputs,
        style: SpecularStyle,
    ) {
        if !level.has_cutouts {
            return;
        }
        let mut bound = false;
        for active in self.view_draws(level, view) {
            for range in &level.movers[active.mover_draw_index].cutout_ranges {
                if !range.material(materials).can_march {
                    continue;
                }
                if !bound {
                    let Some(pipeline) = self.see_through.carved_cutout(style, outputs) else {
                        debug_assert!(false, "a level build prepares its movers' cutouts");
                        return;
                    };
                    pass.set_pipeline(pipeline);
                    bound = true;
                }
                range.record_range(pass, materials, active.instance_index);
            }
        }
    }
}
