// Off-main level-set build: one load's renderer resources built as a job
// sequence on the upload thread, from renderer inputs snapshotted at dispatch.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, Per-load renderer resources, Off-main GPU creation, The commit cannot fail on level data)

use std::sync::{Arc, Mutex, OnceLock, mpsc};

use super::Renderer;
use super::level_resource_set::LevelSetId;
use super::upload_thread::UploadError;

mod builder;
mod context;
mod departure;
mod geometry;
mod parking;
mod pending;
mod report;
mod shared;
#[cfg(any(test, feature = "test-seams"))]
mod summary;

pub(in crate::render) use builder::BuildProgress;
pub use builder::{LevelSetBuilder, LevelSetBuilderProbe, SmokeCollectionRequest};
pub use context::LevelBuildSnapshotInputs;
pub(in crate::render) use context::{LevelBuildContext, SceneTargetTextures};
pub use geometry::LevelGeometryParts;
pub(in crate::render) use geometry::{GeometryExtras, GeometryRest, GeometrySource};
pub use pending::PendingLevelSet;
pub use report::{LevelBuildError, LevelBuildEvent, LevelBuildPart};
use shared::{BuildShared, BuildState, BuiltLevelSet};

impl Renderer {
    /// Start building one load's renderer set on the upload thread. Main
    /// thread, at dispatch: snapshots the build's inputs at `tiers` and
    /// creates nothing. Queue the parts through the returned builder from any
    /// thread, then [`LevelSetBuilder::finish`]; poll the pending handle each
    /// frame. A build that starts before the install pipelines are ready
    /// waits for them on the upload thread (they are its first job).
    pub fn begin_level_set_build(
        &mut self,
        tiers: LevelBuildSnapshotInputs,
    ) -> (LevelSetBuilder, PendingLevelSet) {
        let context = self.capture_level_build_context(tiers, false);
        let submitter = self.full().upload_thread.submitter();
        let id = context.id;
        let (result, receiver) = mpsc::channel();
        let shared = Arc::new(BuildShared {
            context,
            submitter,
            state: Mutex::new(BuildState::default()),
            result: Mutex::new(Some(result)),
            events: OnceLock::new(),
            #[cfg(test)]
            settle_panic: OnceLock::new(),
        });
        if shared.submitter.is_none() {
            shared.fail(LevelBuildError::Upload(UploadError::ThreadGone));
        }
        let builder = LevelSetBuilder { shared };
        self.full_mut().track_level_build(id, builder.probe());
        (
            builder,
            PendingLevelSet {
                result: receiver,
                id,
                done: false,
                upload_creations: None,
                model_upload_creations: None,
                #[cfg(test)]
                unsubmitted_at_delivery: None,
            },
        )
    }

    /// The receipt: insert a built set into the resident sets, unpublished,
    /// and register a tier it built off-main. Creates no GPU object. A live
    /// tier already registered at that resolution stays registered; the set
    /// then keeps its own tier privately, dropped with it.
    fn receive_level_set(&mut self, built: BuiltLevelSet) -> Result<LevelSetId, LevelBuildError> {
        let Some(full) = self.full.as_mut() else {
            return Err(LevelBuildError::StaleRenderer);
        };
        if !Arc::ptr_eq(&full.build_token, &built.token) {
            return Err(LevelBuildError::StaleRenderer);
        }
        let set = *built.set;
        if built.built_tier {
            full.shadow_tiers
                .register_if_vacant(set.shadow.tier.resolution(), &set.shadow.tier);
        }
        let id = set.id;
        full.resident_levels.push(set);
        Ok(id)
    }

    /// How many publishes found the kept reflection tier moved since their
    /// set's build and re-keyed its reflection targets (a counted fallback,
    /// like [`Self::extent_rebuilds`]).
    pub fn reflection_tier_rebuilds(&self) -> u64 {
        self.full
            .as_ref()
            .map_or(0, |full| full.reflection_tier_rebuilds)
    }

    /// How many publishes built the published set's glossy targets: a glossy
    /// level's publish above reflection quality off builds them there, since
    /// no set's build does (a counted fallback, like
    /// [`Self::reflection_tier_rebuilds`]).
    pub fn glossy_target_builds(&self) -> u64 {
        self.full
            .as_ref()
            .map_or(0, |full| full.glossy_target_builds)
    }
}

#[cfg(test)]
#[path = "level_build_tests.rs"]
pub(in crate::render) mod tests;

#[cfg(test)]
#[path = "level_build_parking_tests.rs"]
mod parking_tests;
