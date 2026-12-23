//! Level install's streaming step: the level's streaming sessions become the
//! running level's, before Settling drains the presented pose's set.
//! See: context/lib/boot_sequence.md §3 · context/lib/rendering_pipeline.md §4

use crate::App;
use crate::render::LevelSetId;

impl App {
    /// Creates the level's streaming sessions at install. Nothing is read
    /// here; Settling's drains make the presented pose's set resident. A
    /// failure is fatal, as it is for the frame's streaming step.
    ///
    /// The level-data checks run first, through the same
    /// `decode_streaming_level_data` load prep runs off the main thread; the
    /// sessions are then built from what it decoded.
    // The main-thread oracle's, compiled for tests only; a load installs its
    // sessions when its bundle is ready.
    #[cfg(test)]
    pub(super) fn install_level_streaming_sessions(&mut self) -> anyhow::Result<()> {
        let (Some(world), Some(renderer), Some(session)) = (
            self.level.as_ref(),
            self.renderer.as_ref(),
            self.session.as_mut(),
        ) else {
            return Ok(());
        };
        let data = crate::session::level_streaming::decode_streaming_level_data(
            crate::session::level_streaming::StreamingLevelParts::of(world),
            || Ok(postretro_level_loader::requested_streaming_mode()?),
        )?;
        session.install_level_streaming(world, renderer, data)?;
        self.level_timings.record("streaming_sessions");
        Ok(())
    }

    /// The commit's streaming step: the sessions that fill its set since its
    /// bundle was ready become the running level's, residency and reads and all.
    /// Without a set (a renderer-less commit, the main-thread oracle) no session
    /// waits.
    pub(super) fn promote_committed_streaming(&mut self, set: Option<LevelSetId>) {
        if let (Some(set), Some(session)) = (set, self.session.as_mut()) {
            session.streaming.promote(set);
        }
    }
}
