// The main thread's handle on a build in flight: what a load polls. Nothing
// here waits.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, Off-main GPU creation)

use std::sync::mpsc;

use super::LevelBuildError;
use super::shared::BuiltLevelSet;
use crate::render::Renderer;
use crate::render::gpu_create::GpuCreationCounts;
use crate::render::level_resource_set::LevelSetId;

/// One build's outcome, polled on the main thread.
pub struct PendingLevelSet {
    pub(super) result: mpsc::Receiver<Result<BuiltLevelSet, LevelBuildError>>,
    pub(super) id: LevelSetId,
    pub(super) done: bool,
    pub(super) upload_creations: Option<GpuCreationCounts>,
    pub(super) model_upload_creations: Option<GpuCreationCounts>,
    /// The upload writer's unsubmitted bytes when the set was delivered.
    #[cfg(test)]
    pub(crate) unsubmitted_at_delivery: Option<u64>,
}

impl PendingLevelSet {
    /// The key the build's set will have.
    pub fn id(&self) -> LevelSetId {
        self.id
    }

    /// `None` while the build runs, then its outcome exactly once: the set
    /// inserted into the resident sets (unpublished), or one
    /// [`LevelBuildError`]. Never blocks and creates nothing.
    pub fn try_take(
        &mut self,
        renderer: &mut Renderer,
    ) -> Option<Result<LevelSetId, LevelBuildError>> {
        if self.done {
            return None;
        }
        let outcome = match self.result.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(LevelBuildError::Abandoned),
        };
        self.done = true;
        Some(outcome.and_then(|built| {
            self.upload_creations = Some(built.creations);
            self.model_upload_creations = Some(built.model_creations);
            #[cfg(test)]
            {
                self.unsubmitted_at_delivery = Some(built.unsubmitted_at_delivery);
            }
            renderer.receive_level_set(built)
        }))
    }

    /// What the build's parts created on the upload thread, once its set was
    /// taken: nonzero for any set, beside a main-thread count of zero.
    pub fn upload_creations(&self) -> Option<GpuCreationCounts> {
        self.upload_creations
    }

    /// The share of [`Self::upload_creations`] the build's model parts made:
    /// zero when every model came from the shared cache.
    pub fn model_upload_creations(&self) -> Option<GpuCreationCounts> {
        self.model_upload_creations
    }
}
