//! Level install's streaming step: the level's streaming sessions, before
//! Settling drains the presented pose's set.
//! See: context/lib/boot_sequence.md §3 · context/lib/rendering_pipeline.md §4

use crate::App;
use crate::session::level_streaming::CommitStreaming;
use crate::streaming::load::LoadRank;

impl App {
    /// Creates the level's streaming sessions at install. Nothing is read
    /// here; Settling's drains make the presented pose's set resident. A
    /// failure is fatal, as it is for the frame's streaming step.
    ///
    /// The level-data checks run first, through the same
    /// `decode_streaming_level_data` load prep runs off the main thread; the
    /// sessions are then built from what it decoded.
    // The main-thread oracle's, compiled for tests only; a load's commit
    // installs the sessions it prepared at its checks instead.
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

    /// A level load's commit's streaming step: install the sessions its
    /// checks built against the level's set before the commit mutated
    /// anything (`prepare_level_streaming`), or promote the load that streams
    /// into that set already. Fails on nothing. `None` for a
    /// renderer-less commit, which, like the main-thread install without a
    /// renderer, creates no session.
    pub(super) fn install_prepared_level_streaming_sessions(
        &mut self,
        streaming: Option<CommitStreaming>,
    ) {
        let (Some(streaming), Some(world), Some(session)) =
            (streaming, self.level.as_ref(), self.session.as_mut())
        else {
            return;
        };
        match streaming {
            CommitStreaming::Install(prepared) => {
                session.install_prepared_level_streaming(LoadRank::Running, world, *prepared);
            }
            CommitStreaming::Promote(set) => session.streaming.promote(set),
        }
        self.level_timings.record("streaming_sessions");
    }
}
