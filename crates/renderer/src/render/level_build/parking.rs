// Holding a build's parts back until the caller releases them, its textures and
// models apart from its geometry and finish, with nothing on the upload thread
// waiting meanwhile.
// See: context/lib/rendering_pipeline.md §3 (Per-load sets)

use super::builder::LevelSetBuilder;
use super::shared::{BuildShared, BuildState, PartDone};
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

/// What a part a build can park waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parking {
    /// [`LevelSetBuilder::release_assets`].
    Assets,
    /// [`LevelSetBuilder::release_geometry`].
    Geometry,
}

impl Parking {
    fn of(part: LevelBuildPart) -> Self {
        match part {
            LevelBuildPart::Textures | LevelBuildPart::Model => Self::Assets,
            _ => Self::Geometry,
        }
    }

    fn parts(self, state: &mut BuildState) -> &mut Option<Vec<BuildPart>> {
        match self {
            Self::Assets => &mut state.parked_assets,
            Self::Geometry => &mut state.parked,
        }
    }
}

impl LevelSetBuilder {
    /// Park this build's textures and models too, until
    /// [`Self::release_assets`]: before it, the build holds none of their
    /// bytes. A model the cache holds adds none and still runs as queued. Call
    /// before the first part; an ended build stays as it is.
    pub fn park_assets(&self) {
        self.park(Parking::Assets);
    }

    /// Queue the textures and models parked, in the order they came, and park
    /// no more of them. Otherwise as [`Self::release_geometry`].
    pub(in crate::render) fn release_assets(&self) {
        self.release(&[Parking::Assets]);
    }

    /// Park this build's geometry and finish: each is kept with the build as
    /// it is queued, and reaches the upload thread only at
    /// [`Self::release_geometry`]. Every other part still runs as queued.
    /// The geometry job creates all of the level's pools, so a parked build
    /// holds none of their bytes, and the running level's jobs find the
    /// upload thread free. Call before the first part; an ended build stays
    /// as it is.
    pub fn park_geometry(&self) {
        self.park(Parking::Geometry);
    }

    /// Queue everything parked, any textures and models first, each in the
    /// order it came, and park nothing more. Does nothing to a build that is
    /// not parked, a cancelled one included. Never waits on the upload thread.
    pub fn release_geometry(&self) {
        self.release(&[Parking::Assets, Parking::Geometry]);
    }

    fn park(&self, parking: Parking) {
        let mut state = self.shared.state();
        if !state.ended() {
            parking.parts(&mut state).get_or_insert_default();
        }
    }

    fn release(&self, parkings: &[Parking]) {
        let mut queued = true;
        {
            // Sent under the lock, so a finish queued from another thread
            // meanwhile cannot pass its geometry.
            let mut state = self.shared.state();
            for parking in parkings {
                for part in parking.parts(&mut state).take().into_iter().flatten() {
                    queued &= self.send_part(part);
                }
            }
        }
        if !queued {
            self.shared
                .fail(LevelBuildError::Upload(UploadError::ThreadGone));
        }
    }

    /// Queue a part, or keep it while the build parks its kind.
    pub(super) fn queue_or_park(
        &self,
        kind: LevelBuildPart,
        work: impl FnOnce(&BuildShared, &UploadContext) -> Result<PartDone, LevelBuildError>
        + Send
        + 'static,
    ) {
        let part = BuildPart {
            part: Some(kind),
            work: Box::new(work),
        };
        {
            let mut state = self.shared.state();
            if let Some(parked) = Parking::of(kind).parts(&mut state) {
                parked.push(part);
                return;
            }
        }
        self.queue(part);
    }
}
