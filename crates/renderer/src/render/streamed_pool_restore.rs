// The active level's streamed pools, put back as its load created them.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency, Bounded SH pool), §7.8

use super::{LevelResourceSet, Renderer, ShResidencyDrainError};

impl Renderer {
    /// Put the active level's lightmap, mask and SH pools back at the sizes
    /// its load created them with, and nothing in them the next session can
    /// see: SH at its first size keeps its old contents until that session's
    /// opening clear. That session places what one over a fresh load would:
    /// a change of size outlives the session it was made in, and where a block
    /// or a node sits depends on the pool's size. Every planned resize asked
    /// for, under way or not, is forgotten with every permit and hold; where
    /// two levels are guarded, the next weighing sets those again.
    ///
    /// Costs nothing where no session has used the pools. Call between
    /// sessions, before the next one's first drain, with no frame between: a
    /// frame would sample through words that name the pools that left.
    pub fn restore_streamed_pools(&mut self) -> Result<(), ShResidencyDrainError> {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let Some(level) = full.level.as_mut() else {
            return Ok(());
        };
        let claim =
            postretro_memory::scope(postretro_memory::Family::Lightmap, level.id.lifetime());
        let restored = level
            .lightmap_resources
            .restore_first_generation(device, queue);
        drop(claim);
        if restored {
            level.lightmap_residency_report = level.lightmap_residency_report.with_static_rows(
                level.lightmap_resources.residency.clone(),
                level.lightmap_resources.retiring_bytes(),
            );
        }
        let LevelResourceSet {
            sh_streaming,
            sh_volume_resources,
            promoted_static_weight_buffer,
            ..
        } = level;
        match sh_streaming.as_mut() {
            Some(sh) => sh.restore_first_generation(
                device,
                sh_volume_resources,
                promoted_static_weight_buffer,
            ),
            None => Ok(()),
        }
    }
}
