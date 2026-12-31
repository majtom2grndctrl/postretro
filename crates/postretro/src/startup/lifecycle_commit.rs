//! A level load's commit: the one frame that installs the checked bundle the
//! active load holds. Nothing here can fail: the checks ran when the bundle was
//! ready (`lifecycle_bundle_ready`). The commit's stages
//! (`lifecycle_commit_stages`) take each product the bundle holds in place of
//! computing it, and create no GPU object outside the counted fallbacks. The
//! stages only a commit runs live here too: the set publish and the model cache
//! sweep.
//! See: context/lib/boot_sequence.md §3 · context/plans/done/level-load-pipeline/index.md (Commit holds only main-pinned work, The commit cannot fail on level data, Settings and scene extent, dispatch to commit)

use super::lifecycle_commit_run::{CommitState, StageRun};
use super::*;
use crate::level_load::LevelCommitReport;
use crate::render::ModelCacheCommit;
use crate::startup::level_loads::{ActivePhase, LoadOrder};
use postretro_renderer::{PreviousLevelSet, gpu_creation_counts};

impl App {
    /// Commit the checked bundle the active load holds, in either order; its
    /// report, or `None`, changing nothing, when no load holds one.
    ///
    /// Line C folds the commit frame into one `commit_frame` mark, its stage
    /// marks inside it and summing to it.
    pub(in crate::startup) fn commit_held_bundle(&mut self) -> Option<LevelCommitReport> {
        let level = postretro_telemetry::active()
            .then(|| self.level_loads.active())
            .flatten()
            .map(|active| {
                crate::startup::timing_events::committed_level(active.generation, &active.map_path)
            });
        let mut run = self.begin_held_commit()?;
        self.level_timings.open_group();
        run.run_all(self);
        self.level_timings.close_group("commit_frame");
        // The level every later event names.
        postretro_telemetry::set_level(level);
        self.report_level_surfaces();
        let report = run.report();
        report.warn_of_uncounted_creations();
        Some(report)
    }

    /// End the active load and start its commit's run. The load owns the
    /// bundle's set, and a cancel releases it, until this takes the load; from
    /// there the run does ([`App::committing_set`]).
    ///
    /// First the load's geometry install is reported, while the envelope still
    /// names any level it replaces, and a running level it commits over is
    /// released, which frees and cancels nothing the bundle holds.
    pub(super) fn begin_held_commit(&mut self) -> Option<StageRun> {
        self.level_loads.held_bundle()?;
        self.report_geometry_install();
        if self.level_loads.beside_active() {
            self.level_timings.record("bundle_held");
            if self.level_is_installed_state() {
                self.unload_level();
            }
            self.level_timings.record("running_release");
        }
        self.take_held_commit()
    }

    /// End the active load, which holds its bundle, and start its commit's run:
    /// no level is installed any more. `None` with no load.
    pub(super) fn take_held_commit(&mut self) -> Option<StageRun> {
        let active = self.level_loads.take_active()?;
        let ActivePhase::Ready(held) = active.phase else {
            unreachable!("a load holding its bundle keeps it until it commits");
        };
        self.seam_transition.end_load(
            active.generation,
            crate::seam_transition::PrefetchEnd::Swapped,
        );
        let run = StageRun::of_bundle(self, *held).running_script_in(active.script_vm);
        if let LoadOrder::Beside(load) = active.order {
            self.level_load = Some(*load);
        }
        // The poll that found the bundle took any error held for this load.
        if active.error_capture_armed
            && let Some(renderer) = self.renderer.as_ref()
        {
            renderer.disarm_load_error_capture();
        }
        Some(run)
    }

    /// Emit the geometry install of the set the active load is about to commit.
    pub(super) fn report_geometry_install(&self) {
        let Some(active) = self
            .level_loads
            .active()
            .filter(|_| postretro_telemetry::active())
        else {
            return;
        };
        let timing = self
            .level_loads
            .held_bundle()
            .and_then(|bundle| bundle.set)
            .zip(self.renderer.as_ref())
            .and_then(|(set, renderer)| renderer.level_set_geometry_install(set));
        crate::startup::timing_events::emit_geometry_install(active.generation, timing);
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
