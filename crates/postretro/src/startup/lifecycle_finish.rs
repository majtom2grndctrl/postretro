//! The tail a level load ends with, shared by the commit and the main-thread
//! test oracle (`finish_level_payload`): host pawn registration, the load's
//! end, then the commit edge.
//! See: context/lib/boot_sequence.md §1 (Commit edge) · §3

use super::*;
use crate::startup::settle_hold::SettleHold;

impl App {
    /// The oracle: install a parsed level payload on the main thread and enter
    /// Running, having settled nothing. Production loads finish through the
    /// commit instead.
    #[cfg(test)]
    pub(super) fn finish_level_payload(
        &mut self,
        payload: crate::startup::worker::LevelPayload,
        event_loop: &impl LoopExit,
    ) {
        match payload.level {
            Some(world) => {
                if let Err(err) = self.install_level_payload(world, payload.prm_cache_root) {
                    self.finish_level_failure(err.to_string(), event_loop);
                    return;
                }
                // A level tree drawing a loading-only image keeps it loaded.
                self.promote_level_tree_images();
                // The level's streaming sessions exist before anything asks
                // them, so a missing session means "not streamed".
                if let Err(err) = self.install_level_streaming_sessions() {
                    log::error!("[Loader] level streaming install failed: {err:#}");
                    self.exit_result = Err(err);
                    event_loop.exit();
                    return;
                }
                self.finish_level_entry(SettleHold::new(std::time::Instant::now()));
            }
            None => {
                self.finish_level_failure(
                    "worker delivered no level payload".to_string(),
                    event_loop,
                );
            }
        }
    }

    /// The tail every level installed behind its loading screen ends with, on
    /// the main-thread install and a level load's commit alike, once its
    /// streaming sessions run: the host's own pawn, the load's end, and the
    /// commit edge.
    pub(super) fn finish_level_entry(&mut self, hold: SettleHold) {
        self.end_committed_load();
        self.enter_running(hold, std::time::Instant::now());
        self.request_redraw();
    }

    /// The tail of a swap's commit: its level has run since the swap frame.
    pub(super) fn finish_swapped_level(&mut self) {
        self.end_committed_load();
        self.finish_seam_entry(std::time::Instant::now());
    }

    fn end_committed_load(&mut self) {
        // Register the listen host's own boot pawn for outbound replication
        // once the install has spawned and marked it the local player.
        // Reload-safe and a no-op off the host / on a map without a
        // player_spawn. The host pawn stays driven locally by `simulate_tick`.
        self.host_register_own_pawn_after_install();
        self.level_load = None;
        self.boot_load = false;
    }
}
