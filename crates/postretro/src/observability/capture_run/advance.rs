// The per-tick step of a capture run: presentation moves on by the tick just
// simulated, whether or not a capture draws it.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md

use super::CaptureRun;
use crate::scene_presentation::{FrameStep, PresentationState, PresentationWorld, advance};

/// A tick presents its end state, never a blend with the one before it.
pub(super) const TICK_END: f32 = 1.0;

impl CaptureRun {
    /// Moves presentation on by `elapsed` seconds over the clocks the driver
    /// has set. Reads no wall clock.
    pub(super) fn advance_presentation(
        &mut self,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) {
        presentation.ghost_links.step_elapsed(elapsed);
        let sources = presentation.ghost_links.single_player_sources();
        presentation
            .ghost_links
            .present_frame(world.script_ctx, sources, TICK_END);
        let step = FrameStep {
            frame_dt: elapsed,
            script_delta: elapsed,
            alpha: TICK_END,
        };
        advance(presentation, &mut self.renderer, world, step, &self.cpu);
    }
}
