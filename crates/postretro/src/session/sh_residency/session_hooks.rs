//! `Session` entry point for SH streaming outcomes.
//! See: context/lib/rendering_pipeline.md §4

use anyhow::{Result, bail};
use postretro_level_loader::ShDrainOutcome;
use postretro_renderer::Renderer;

impl super::super::Session {
    /// Applies an outcome before the app propagates a later renderer frame
    /// error. Legacy frames pass a default empty outcome safely.
    pub(crate) fn apply_sh_streaming_outcome(
        &mut self,
        outcome: ShDrainOutcome,
        renderer: &Renderer,
    ) -> Result<()> {
        let Some(streaming) = self.sh_streaming.as_mut() else {
            if outcome.names_no_cluster() {
                return Ok(());
            }
            bail!(
                "[SH streaming] renderer returned a non-empty drain outcome without a session controller"
            );
        };
        streaming.apply_outcome(outcome, renderer)
    }
}
