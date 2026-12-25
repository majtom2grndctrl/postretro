// Whether a released level is gone for good: its set, its build, its work on
// other threads, and every byte the memory ledger holds for it.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::Lifetime;

use super::{LevelSetBuilderProbe, LevelSetId};
use crate::render::Renderer;
use crate::render::renderer_types::FullRenderer;

impl FullRenderer {
    /// Follow a new build to its end, forgetting those that ended.
    pub(super) fn track_level_build(&mut self, id: LevelSetId, probe: LevelSetBuilderProbe) {
        self.level_builds.retain(|(_, build)| !build.is_released());
        self.level_builds.push((id, probe));
    }

    fn level_build_ended(&self, id: LevelSetId) -> bool {
        self.level_builds
            .iter()
            .all(|(build, probe)| *build != id || probe.is_released())
    }
}

impl Renderer {
    /// Whether the released level `id` has left: no built set holds the key,
    /// its build's builders and jobs are gone, nothing of its is queued or
    /// running on the upload or stream thread that could still create a
    /// resource, and its bytes left the ledger with the GPU work that used
    /// them. A job a release leaves to run keeps this false until its result
    /// is gone.
    ///
    /// A replaced pool generation's rows name no level, so the running
    /// level's own keeps this false too: it can answer late, never early.
    /// That costs a short wait, since one resize runs at a time and each
    /// replaced generation leaves once its GPU work is done.
    ///
    /// Three short locks, none held during a create: cheap to poll each frame.
    pub fn level_set_has_left(&self, id: LevelSetId) -> bool {
        if let Some(full) = self.full.as_ref()
            && (full.level_set(id).is_some() || !full.level_build_ended(id))
        {
            return false;
        }
        // The work before the bytes: a job that has ended left what it made
        // on the ledger.
        if self.device.level_work().open(id.lifetime()) > 0 {
            return false;
        }
        // The set's rows first: a row only ever moves from its set to
        // `retiring`, so one read as neither has left.
        let ledger = self.device.ledger();
        ledger.lifetime_bytes(id.lifetime()) == 0 && ledger.lifetime_bytes(Lifetime::Retiring) == 0
    }
}
