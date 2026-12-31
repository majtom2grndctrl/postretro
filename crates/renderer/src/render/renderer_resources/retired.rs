// A level's renderer resources once the renderer let go of them: whole, owned,
// and free to drop on any thread.
// See: context/lib/boot_sequence.md §3 (Freeing the level left behind) · context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "dev-tools")]
use super::super::gpu_calls::{CallLog, CallMark};
use super::super::level_resource_set::LevelResourceSet;
use super::*;

/// The active set a level change replaced. The renderer draws nothing of it
/// and creates nothing for it. Its rows stay in the memory ledger until it
/// drops, so [`Renderer::level_set_has_left`] answers for it as for any set.
pub struct RetiredLevelSet {
    /// Held to drop.
    set: Box<LevelResourceSet>,
    /// The GPU finished every frame that drew the set.
    drawn_out: Arc<AtomicBool>,
    #[cfg(feature = "dev-tools")]
    calls: CallLog,
}

impl std::fmt::Debug for RetiredLevelSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RetiredLevelSet")
            .field("id", &self.set.id)
            .field("drawn_out", &self.is_drawn_out())
            .finish()
    }
}

impl RetiredLevelSet {
    /// Whether the GPU finished every frame that drew the set, as a later
    /// submit or poll of the device noticed. Until then those frames hold its
    /// resources too, and whichever thread next submits would free them.
    pub fn is_drawn_out(&self) -> bool {
        self.drawn_out.load(Ordering::Acquire)
    }

    /// Tells a windowed run's frame record that the level is being freed, from
    /// now until the mark drops.
    #[cfg(feature = "dev-tools")]
    pub fn mark_freeing(&self) -> Option<CallMark> {
        self.calls.mark("free_left_level")
    }
}

// Compile-time guard: another thread may free the set.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<RetiredLevelSet>();
};

impl Renderer {
    /// Take the active set out of the renderer, as a level change that goes on
    /// drawing does: no active set is left, the per-frame inputs that indexed
    /// it clear, and every other set stays bound and drawable. The caller drops
    /// what comes back, on any thread. Its models go now, so the next sweep of
    /// the model cache finds the ones only it drew. What its streaming and its
    /// growths have queued is never built, so the level entered waits for none
    /// of it. Creates nothing.
    pub fn retire_active_level_set(&mut self) -> Option<RetiredLevelSet> {
        self.queue.assert_empty("level unload");
        let full = self.full_mut();
        let mut set = Box::new(full.level.take()?);
        set.lane_rank.leave();
        set.lightmap_resources.leave_stream_growths();
        if let Some(sh) = set.sh_streaming.as_ref() {
            sh.leave_growths();
        }
        full.keep_lightmap_generations(&set);
        reset_level_frame_state(full);
        full.mesh_pass.release_level_resources();
        full.fluid_surface.release_level_targets();
        drop(std::mem::take(&mut set.models));
        let drawn_out = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&drawn_out);
        self.queue
            .raw()
            .on_submitted_work_done(move || done.store(true, Ordering::Release));
        Some(RetiredLevelSet {
            set,
            drawn_out,
            #[cfg(feature = "dev-tools")]
            calls: self.device.calls().clone(),
        })
    }
}
