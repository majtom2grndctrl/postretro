// Holding a build's geometry and finish back until the caller releases them,
// with nothing on the upload thread waiting meanwhile.
// See: context/lib/rendering_pipeline.md §3 (Per-load sets)

use super::builder::LevelSetBuilder;
use super::shared::{BuildShared, PartDone};
use super::{LevelBuildError, LevelBuildPart};
use crate::render::upload_thread::{UploadContext, UploadError};

type PartWork =
    Box<dyn FnOnce(&BuildShared, &UploadContext) -> Result<PartDone, LevelBuildError> + Send>;

/// One of a build's parts, not yet on the upload thread. It owns its level
/// data and never the build: the build's state holds parked parts, and a
/// share of the build in one would keep both alive.
pub(super) struct BuildPart {
    pub(super) part: Option<LevelBuildPart>,
    pub(super) work: PartWork,
}

impl LevelSetBuilder {
    /// Park this build's geometry and finish: each is kept with the build as
    /// it is queued, and reaches the upload thread only at
    /// [`Self::release_geometry`]. Every other part still runs as queued.
    /// The geometry job creates all of the level's pools, so a parked build
    /// holds none of their bytes, and the running level's jobs find the
    /// upload thread free. Call before the first part; an ended build stays
    /// as it is.
    pub fn park_geometry(&self) {
        let mut state = self.shared.state();
        if !state.ended() {
            state.parked.get_or_insert_default();
        }
    }

    /// Queue what was parked, in the order it came, and park nothing more.
    /// Does nothing to a build that is not parked, a cancelled one included.
    /// Never waits on the upload thread.
    pub fn release_geometry(&self) {
        let mut queued = true;
        {
            // Sent under the lock, so a finish queued from another thread
            // meanwhile cannot pass its geometry.
            let mut state = self.shared.state();
            for part in state.parked.take().into_iter().flatten() {
                queued &= self.send_part(part);
            }
        }
        if !queued {
            self.shared
                .fail(LevelBuildError::Upload(UploadError::ThreadGone));
        }
    }

    /// Queue a part that parking holds back.
    pub(super) fn queue_or_park(
        &self,
        part: LevelBuildPart,
        work: impl FnOnce(&BuildShared, &UploadContext) -> Result<PartDone, LevelBuildError>
        + Send
        + 'static,
    ) {
        let part = BuildPart {
            part: Some(part),
            work: Box::new(work),
        };
        {
            let mut state = self.shared.state();
            if let Some(parked) = state.parked.as_mut() {
                parked.push(part);
                return;
            }
        }
        self.queue(part);
    }
}
