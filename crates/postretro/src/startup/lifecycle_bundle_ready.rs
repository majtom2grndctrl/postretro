//! The bundle-ready step both commit orders share: the frame a load's stages
//! deliver its bundle, the commit's checks run once, the level's streaming
//! sessions install against its unpublished set, and the load holds the checked
//! bundle, cancellable, until its commit.
//! See: context/lib/boot_sequence.md §4 (Load state machine)

use std::time::Instant;

use super::*;
use crate::level_load::{BundleSet, CheckedLevelBundle, LevelBundle, LevelLoadFailure};
use crate::render::LevelSetId;
use crate::session::level_streaming::{
    PreparedLevelStreaming, StreamingLevelData, prepare_level_streaming,
};
use crate::startup::level_loads::{ActivePhase, HeldBundle};
use crate::startup::settle_hold::SettleHold;

/// What polling the active load found.
pub(super) enum BundlePoll {
    /// No load, or its stages still wait or run.
    Pending,
    /// The load holds its checked bundle.
    Held,
    /// The load's one failure, for its order's failure route. The load is still
    /// active: that route ends it and retires its stages.
    Failed(LevelLoadFailure),
}

/// What the checks hand on: the set to publish and the sessions that stream
/// into it. Neither for a renderer-less commit.
type LevelCommitChecks = Option<(LevelSetId, PreparedLevelStreaming)>;

impl App {
    /// Poll the active load once, never waiting. An uncaptured wgpu error held
    /// for it fails it, whether its stages run or it holds its bundle.
    pub(super) fn poll_active_bundle(&mut self) -> BundlePoll {
        let Some(active) = self.level_loads.active_mut() else {
            return BundlePoll::Pending;
        };
        let generation = active.generation;
        if let Some(failure) = held_load_error(self.renderer.as_ref(), generation) {
            return BundlePoll::Failed(failure);
        }
        let stages = match &mut active.phase {
            ActivePhase::Queued => return BundlePoll::Pending,
            ActivePhase::Ready(_) => return BundlePoll::Held,
            ActivePhase::Staged(stages) => stages,
        };
        match stages.try_take(self.renderer.as_mut()) {
            None => BundlePoll::Pending,
            Some(Err(failure)) => BundlePoll::Failed(failure),
            Some(Ok(bundle)) => match self.hold_checked_bundle(generation, bundle) {
                Ok(()) => BundlePoll::Held,
                Err(failure) => BundlePoll::Failed(failure),
            },
        }
    }

    /// The active load's stages delivered `bundle`: check it, hand the stages to
    /// retirement (the load owns the set now, so nothing is released) and hold
    /// the checked bundle in their place. A failure has released the bundle's
    /// set and leaves the stages to the failure route.
    fn hold_checked_bundle(
        &mut self,
        generation: u64,
        bundle: LevelBundle,
    ) -> Result<(), LevelLoadFailure> {
        self.level_timings
            .record_containing("bundle_ready", bundle.line_c_marks());
        #[cfg(test)]
        let bundle = self.apply_bundle_test_seams(bundle);
        // An error the build's last step raised is still this load's.
        if let Some(failure) = held_load_error(self.renderer.as_ref(), generation) {
            if let BundleSet::Resident(set) = bundle.set {
                self.release_bundle_set(set);
            }
            return Err(failure);
        }
        let checked = self.check_level_bundle(bundle)?;
        self.level_timings.record("commit_checks");
        let held = self.settle_checked_bundle(checked, Instant::now());
        let Some(active) = self.level_loads.active_mut() else {
            unreachable!("only the active load's stages yield a bundle");
        };
        let ActivePhase::Staged(stages) =
            std::mem::replace(&mut active.phase, ActivePhase::Ready(Box::new(held)))
        else {
            unreachable!("only a staged load yields a bundle");
        };
        let retirement = stages.cancel(self.renderer.as_mut());
        self.stage_retirements.push_load(generation, retirement);
        Ok(())
    }

    /// `checked` as the active load holds it, settling since `started`. Behind
    /// the loading screen a host names the level to its clients first; beside a
    /// running level nothing is said of it before its commit.
    pub(crate) fn settle_checked_bundle(
        &mut self,
        checked: CheckedLevelBundle,
        started: Instant,
    ) -> HeldBundle {
        let load = self
            .level_load
            .clone()
            .filter(|_| !self.level_loads.beside_active());
        let named_when_ready = load.is_some_and(|load| self.name_ready_level(checked.level(&load)));
        HeldBundle {
            bundle: checked,
            settle: SettleHold::new(started),
            named_when_ready,
            settle_target: None,
        }
    }

    /// The commit's checks on `bundle`, everything that can still fail, and the
    /// level's streaming sessions, installed against its unpublished set. They
    /// touch nothing else and read nothing, so a running level runs on beside
    /// them. A failure releases the bundle's set.
    pub(crate) fn check_level_bundle(
        &mut self,
        bundle: LevelBundle,
    ) -> Result<CheckedLevelBundle, LevelLoadFailure> {
        #[cfg(test)]
        {
            self.level_loads.test.commit_checks += 1;
        }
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
            entry,
            seam,
            view,
        } = bundle;
        let set = match self.check_level_commit(&world, &set, streaming) {
            Ok(checks) => checks.map(|(set, prepared)| {
                if let Some(session) = self.session.as_mut() {
                    session
                        .streaming
                        .install_prepared_level_streaming(&world, prepared);
                }
                set
            }),
            Err(failure) => {
                if let BundleSet::Resident(set) = set {
                    self.release_bundle_set(set);
                }
                return Err(failure);
            }
        };
        Ok(CheckedLevelBundle {
            world,
            collision,
            presentation,
            tiers,
            prm_cache_root,
            set,
            entry,
            seam,
            view,
        })
    }

    /// A full renderer still holding the bundle's set, built and unpublished,
    /// and the level's streaming sessions, built against that set's residency
    /// snapshot. None reads level data: every level-data check ran in prep. A
    /// prep-only bundle checks nothing; its renderer-less commit creates no
    /// session.
    fn check_level_commit(
        &self,
        world: &postretro_level_loader::LevelWorld,
        set: &BundleSet,
        streaming: StreamingLevelData,
    ) -> Result<LevelCommitChecks, LevelLoadFailure> {
        let id = match set {
            BundleSet::PrepOnly(_) => return Ok(None),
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
        let prepared = prepare_level_streaming(world, streaming, renderer, id)
            .map_err(|error| LevelLoadFailure::commit(format!("{error:#}")))?;
        Ok(Some((id, prepared)))
    }

    /// A load that commits nothing gives back its unpublished set and what
    /// streams into it.
    pub(super) fn release_bundle_set(&mut self, set: LevelSetId) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.release_level_set(set);
        }
        if let Some(session) = self.session.as_mut() {
            session.streaming.release(set);
        }
    }

    #[cfg(test)]
    fn apply_bundle_test_seams(&mut self, mut bundle: LevelBundle) -> LevelBundle {
        self.level_loads.test.last_upload_creations =
            self.level_loads.staged().and_then(|stages| {
                stages
                    .upload_creations()
                    .zip(stages.model_upload_creations())
            });
        if let Some(edit) = self.level_loads.test.edit_bundle.take() {
            edit(self, &mut bundle);
        }
        bundle
    }
}

/// The uncaptured wgpu error held for load `generation`, once. Only a load whose
/// capture was armed can have one.
fn held_load_error(
    renderer: Option<&crate::render::Renderer>,
    generation: u64,
) -> Option<LevelLoadFailure> {
    renderer
        .and_then(|renderer| renderer.take_load_error(generation))
        .map(LevelLoadFailure::uncaptured)
}
