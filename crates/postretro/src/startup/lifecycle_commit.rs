//! A level load's commit: the one frame that installs a bundle the load's
//! stages built off the main thread. Its checks run first and are all that can
//! fail; then the commit's stages (`lifecycle_commit_stages`) take each product
//! the bundle holds in place of computing it, and create no GPU object outside
//! the counted fallbacks. The stages only a commit runs live here too: the set
//! publish and the model cache sweep.
//! See: context/lib/boot_sequence.md §3 · context/plans/done/level-load-pipeline/index.md (Commit holds only main-pinned work, The commit cannot fail on level data, Settings and scene extent, dispatch to commit)

use super::lifecycle_commit_run::{CommitState, StageRun};
use super::*;
use crate::level_load::{
    BundleSet, CheckedLevelBundle, CommitBundle, LevelBundle, LevelCommitReport, LevelLoadFailure,
};
use crate::render::{LevelSetId, ModelCacheCommit};
use crate::session::level_streaming::{
    CommitStreaming, StreamingLevelData, prepare_level_streaming,
};
use postretro_renderer::{PreviousLevelSet, gpu_creation_counts};

/// What the commit's checks hand on: the set to publish (`None` for a
/// renderer-less commit) and the level's streaming sessions, built against
/// that set.
struct LevelCommitChecks {
    set: Option<LevelSetId>,
    streaming: Option<CommitStreaming>,
}

impl App {
    /// Install `bundle` in one frame: the load state machine calls this on
    /// the Loading frame its bundle is ready, and the beside order on its
    /// caller's commit, with the bundle already checked.
    ///
    /// The checks that can still fail run before anything mutates
    /// ([`Self::check_level_bundle`]; an already checked bundle skips them):
    /// none reads level data, as every level-data check ran in prep. A failure
    /// releases the bundle's set and returns the load's one `LevelLoadFailure`,
    /// with nothing else changed and no parity published. Past them nothing
    /// returns an error, and every stage of the list runs before this returns.
    pub(crate) fn commit_level_bundle(
        &mut self,
        bundle: impl Into<CommitBundle>,
    ) -> Result<LevelCommitReport, LevelLoadFailure> {
        let commit_start = gpu_creation_counts();
        // Before anything mutates: every check that can still fail, unless
        // the beside order ran them before it released the running level.
        let checked = match bundle.into() {
            CommitBundle::Checked(checked) => *checked,
            CommitBundle::Unchecked(bundle) => match self.check_level_bundle(*bundle) {
                Err(failure) => {
                    return Err(failure);
                }
                Ok(checked) => {
                    self.level_timings.record("commit_checks");
                    checked
                }
            },
        };
        let checks_created = gpu_creation_counts().since(commit_start);
        let mut run = StageRun::of_bundle(self, checked);
        run.count_created(checks_created);
        run.run_all(self);
        Ok(run.report())
    }

    /// The commit's checks on `bundle` ([`Self::check_level_commit`]),
    /// before anything mutates: the bundle, checked, for
    /// [`Self::commit_level_bundle`], or the load's one failure with the
    /// bundle's own set released, since nothing commits. They read only the
    /// bundle's unpublished set and its streaming data, touch no session
    /// state and start no thread, so the beside order runs them while the
    /// running level still runs, before it releases that level.
    pub(super) fn check_level_bundle(
        &mut self,
        bundle: LevelBundle,
    ) -> Result<CheckedLevelBundle, LevelLoadFailure> {
        let LevelBundle {
            world,
            collision,
            streaming,
            presentation,
            timings: _,
            upload_time: _,
            tiers,
            prm_cache_root,
            set,
            entry: _,
            view,
        } = bundle;
        match self.check_level_commit(&world, &set, streaming) {
            Ok(checks) => Ok(CheckedLevelBundle {
                world,
                collision,
                presentation,
                tiers,
                prm_cache_root,
                set: checks.set,
                streaming: checks.streaming,
                view,
            }),
            Err(failure) => {
                // Nothing commits: the bundle's own set goes with it.
                self.release_bundle_set(&set);
                Err(failure)
            }
        }
    }

    /// A bundle that commits nothing gives back its unpublished set, and any
    /// streaming load that fills it.
    pub(super) fn release_bundle_set(&mut self, set: &BundleSet) {
        let BundleSet::Resident(id) = *set else {
            return;
        };
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.release_level_set(id);
        }
        if let Some(session) = self.session.as_mut() {
            session.streaming.release(id);
        }
    }

    /// The commit's checks, before it mutates anything: a full renderer
    /// still holding the bundle's set, built and unpublished, and the
    /// level's streaming sessions, built against that set's residency
    /// snapshot (`prepare_level_streaming`: the snapshot's presence, the
    /// budget it yields, the generation clocks). A level that streams into
    /// that set already, beside the running one, needs none built. None reads
    /// level data: every level-data check ran in prep. A prep-only bundle checks
    /// nothing; its renderer-less route creates no session.
    fn check_level_commit(
        &self,
        world: &postretro_level_loader::LevelWorld,
        set: &BundleSet,
        streaming: StreamingLevelData,
    ) -> Result<LevelCommitChecks, LevelLoadFailure> {
        let id = match set {
            BundleSet::PrepOnly(_) => {
                return Ok(LevelCommitChecks {
                    set: None,
                    streaming: None,
                });
            }
            BundleSet::Resident(id) => *id,
        };
        let Some(renderer) = self
            .renderer
            .as_ref()
            .filter(|renderer| renderer.is_full_ready())
        else {
            return Err(LevelLoadFailure::commit(
                "the renderer that built the level's set is gone",
            ));
        };
        if !renderer.resident_level_sets().contains(&id) {
            return Err(LevelLoadFailure::commit(format!(
                "the level's set {id:?} is no longer resident"
            )));
        }
        let streams_already = self
            .session
            .as_ref()
            .is_some_and(|session| session.streaming.load(id).is_some());
        let streaming = if streams_already {
            CommitStreaming::Promote(id)
        } else {
            let prepared = prepare_level_streaming(world, streaming, renderer, id)
                .map_err(|error| LevelLoadFailure::commit(format!("{error:#}")))?;
            CommitStreaming::Install(Box::new(prepared))
        };
        Ok(LevelCommitChecks {
            set: Some(id),
            streaming: Some(streaming),
        })
    }

    /// Publish the bundle's set, retiring the active one: the set already
    /// holds the level's textures, normalized geometry, fluid surfaces, fog target and masks and its models'
    /// entries, built off the main thread at the dispatch tiers, so no live
    /// tier applies here (pin P17). The publish compares the extent the set
    /// was built at with the renderer's committed scene extent and rebuilds
    /// once if they differ (pin P16; a resize recorded but not yet committed
    /// is the next frame's, pin P23). Then the cache step enters the set's
    /// new model entries, freeing nothing: the commit sweeps once after its
    /// model install ([`Self::sweep_committed_model_cache`]), so the miss
    /// fallback can still hit an entry only the released level held, and
    /// this load's own offers. The level's planar verdict applies after the
    /// publish lent the set's planar targets, so a verdict without a
    /// candidate releases them.
    pub(super) fn publish_committed_set(&mut self, state: &mut CommitState) {
        let id = state
            .set
            .expect("only a commit with a set reaches its publish");
        let report = &mut state.report;
        let renderer = self
            .renderer
            .as_mut()
            .expect("the commit's checks found the renderer");
        let extent_rebuilds = renderer.extent_rebuilds();
        let reflection_tier_rebuilds = renderer.reflection_tier_rebuilds();
        let glossy_target_builds = renderer.glossy_target_builds();
        let before = gpu_creation_counts();
        renderer.publish_level_set(id, PreviousLevelSet::Retire);
        report.publish_created = gpu_creation_counts().since(before);
        report.extent_rebuilds = renderer.extent_rebuilds() - extent_rebuilds;
        report.reflection_tier_rebuilds =
            renderer.reflection_tier_rebuilds() - reflection_tier_rebuilds;
        report.glossy_target_builds = renderer.glossy_target_builds() - glossy_target_builds;
        report.model_cache =
            renderer
                .enter_model_cache_offers(id)
                .map(|inserted| ModelCacheCommit {
                    inserted,
                    ..ModelCacheCommit::default()
                });
        report.set = Some(id);
        self.sync_planar_candidate();
    }

    /// The commit's one model-cache sweep, after its model install: frees
    /// every entry nothing references any more (one only the released level
    /// held that the miss fallback did not hit, an over-prediction's) and
    /// completes the report's cache step. Creates nothing.
    pub(super) fn sweep_committed_model_cache(&mut self, report: &mut LevelCommitReport) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let Some(freed) = renderer.sweep_model_cache() else {
            return;
        };
        if let Some(cache) = report.model_cache.as_mut() {
            cache.freed = freed;
            cache.retained = renderer.model_cache_keys().len();
        }
    }
}
