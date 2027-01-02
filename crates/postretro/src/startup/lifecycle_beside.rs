//! Loads beside a running level: the pipeline's second commit order. A player
//! near a seam starts one (`seam_transition`). The load shares the
//! loading-screen order's machinery (its generation in `LevelLoads`, its
//! dispatch rules, its stages, their retirement and its bundle-ready step), but
//! nothing unloads, no loading screen starts, and nothing it credits reaches
//! `loading.progress`. Every Running frame polls it without blocking. Its
//! checked bundle is held, streaming the cells a swap would draw from, until a
//! swap commits it (`lifecycle_swap`), a loading screen takes it over
//! (`lifecycle_convert`) or it is cancelled. Nothing here waits on a stage thread
//! or the GPU.
//! See: context/lib/boot_sequence.md §4 · context/plans/done/level-load-pipeline/index.md (One pipeline, two commit orders, Cancellation, The commit cannot fail on level data, Progress covers the whole load) · research.md §9 (P16, P26–P28, P30, P31)

use std::sync::Arc;

use postretro_level_loader::{LevelLoadProgress, LevelWorld};
use postretro_render_cpu::seam_window::SeamWindow;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;
use postretro_sim::scripting::builtins::is_item_point;

use super::lifecycle_bundle_ready::BundlePoll;
use super::*;
#[cfg(test)]
use crate::level_load::LevelCommitReport;
use crate::seam_pools::Release;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::SetBuild;

/// What one Running frame's poll found of a load beside the running level.
// The frame loop ignores it: what follows a poll asks the load itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BesideLoadStep {
    /// No load runs beside the level.
    Idle,
    /// Queued or staged: nothing ended.
    Running,
    /// Its bundle is ready, checked and held for its caller to commit.
    Held,
    /// It ended without a bundle this frame: failed (reported once) or
    /// cancelled because no level runs. The running level is untouched.
    Ended,
}

/// Room for what a level's sections do not count: players and what they carry,
/// shots, and what its scripts spawn as it starts.
const SLOTS_BESIDE_A_LEVELS_OWN: usize = 64;

/// At most how many entities `world`'s own sections and placements become. An
/// item point makes its item too.
fn entities_placed_by(world: &LevelWorld, descriptors: &[EntityTypeDescriptor]) -> usize {
    let placed = world.map_entities.iter();
    let items = placed.filter(|record| is_item_point(&record.classname, descriptors));
    world.map_entities.len()
        + items.count()
        + world.lights.len()
        + world.fog_volumes.len()
        + world.trigger_volumes.len()
        + world.teleporters.teleporters.len()
        + world.seams.seams.len()
        + world.ghost_links.links.len()
        + world.emissive.volumes.len()
        + world.kinematic_geometry.movers.len()
}

impl App {
    /// Start `load` beside the Running level, under the next
    /// generation: no unload, no loading screen, `boot_state` stays
    /// `Running`. Its stages dispatch at once when nothing blocks them (a
    /// full-ready renderer, the session, an empty retirement list), else on
    /// a later Running frame, reading the tiers then (pins P21, P27). The
    /// load credits its own counter, which nothing reads into
    /// `loading.progress`. A load beside the level already in flight is
    /// superseded: cancelled, its stages retiring, reporting nothing.
    /// With [`SetBuild::Parked`] its set build makes no pool until
    /// [`Self::release_beside_level_build`]; with [`SetBuild::ThroughSeam`],
    /// until the fit guard finds room, and [`Self::step_seam_pools`] drops the
    /// load if its level has no window at that seam.
    /// Returns false, starting nothing, unless a level is Running that has a
    /// window at the seam named.
    pub(crate) fn begin_level_load_beside(
        &mut self,
        load: InFlightLevelLoad,
        set_build: SetBuild,
    ) -> bool {
        if self.boot_state != BootState::Running {
            log::warn!(
                "[Loader] a load beside a running level needs a Running level; ignoring {}",
                load.map_path.display()
            );
            return false;
        }
        let exit = match &set_build {
            SetBuild::ThroughSeam(seam) => {
                let level = self.level.as_ref();
                let Some(exit) = level.and_then(|level| SeamWindow::of_level(level, seam)) else {
                    log::warn!(
                        "[Loader] the running level has no window at seam `{seam}`; not loading \
                         {} beside it",
                        load.map_path.display()
                    );
                    return false;
                };
                Some(Arc::new(exit))
            }
            SetBuild::AtOnce | SetBuild::Parked => None,
        };
        // Only a load beside the level can be active while it runs.
        self.cancel_active_level_load();
        // The running level's line C may still wait for its first frame's
        // present (`pending_level_log`): log it now, with the marks it has,
        // rather than let the reset below hand it this load's marks. Its
        // `first_level_frame` then closes here instead of at that present.
        if std::mem::take(&mut self.pending_level_log) {
            self.level_timings.log_level_line();
        }
        self.level_timings = StartupTimings::new();
        let progress = Arc::new(LevelLoadProgress::new());
        let generation = self.level_loads.start_beside(load, set_build, progress);
        if let Some(exit) = exit {
            let running = self
                .renderer
                .as_ref()
                .and_then(|renderer| renderer.active_level_set());
            self.seam_pools.hold(running, generation, exit);
        }
        self.try_dispatch_level_load();
        true
    }

    /// Let a parked load beside the running level build its geometry, then
    /// finish. Does nothing with no such load, a cancelled one included, or
    /// for one that is not parked. Never waits.
    // No production verb parks one yet.
    #[cfg(test)]
    pub(crate) fn release_beside_level_build(&mut self) {
        if let Some(active) = self.level_loads.active_mut()
            && active.is_beside()
        {
            active.release_set_build();
        }
    }

    /// Every Running frame, before its input and game logic: poll a load
    /// beside the running level once, never waiting. A queued load
    /// dispatches when nothing blocks it; a staged one is polled without
    /// blocking (the retirement list is polled at the top of every frame).
    /// A ready bundle is checked and held, not committed
    /// ([`Self::poll_active_bundle`]). A failure takes the one failure route,
    /// whose beside half leaves the running level Running. The running level
    /// draws and simulates on as if nothing ran: nothing the stages created is
    /// bound before a commit. A beside load outliving its Running level (no
    /// production path leaves one) is cancelled.
    pub(crate) fn poll_beside_level_load(&mut self, event_loop: &impl LoopExit) -> BesideLoadStep {
        if !self.level_loads.beside_active() {
            return BesideLoadStep::Idle;
        }
        if self.boot_state != BootState::Running {
            self.cancel_active_level_load();
            return BesideLoadStep::Ended;
        }
        if let Some(failure) = self.level_loads.pending_dispatch_failure.take() {
            self.finish_level_failure(failure.to_string(), event_loop);
            return BesideLoadStep::Ended;
        }
        self.try_dispatch_level_load();
        match self.poll_active_bundle() {
            BundlePoll::Pending => BesideLoadStep::Running,
            BundlePoll::Held if self.held_seam_lacks_a_window() => {
                self.release_for_window(Release::NoEntryWindow);
                BesideLoadStep::Ended
            }
            BundlePoll::Held => {
                if let Some(ready) = self.level_loads.active_generation() {
                    self.seam_transition.load_ready(ready);
                }
                self.make_room_for_held_entities();
                self.build_held_script_vm();
                BesideLoadStep::Held
            }
            BundlePoll::Failed(failure) => {
                self.finish_level_failure(failure.to_string(), event_loop);
                BesideLoadStep::Ended
            }
        }
    }

    /// The bundle was loaded through a seam its level has no window at. The
    /// window's stage tells first where a renderer sizes pools by it.
    fn held_seam_lacks_a_window(&self) -> bool {
        let through_seam = self
            .level_loads
            .active()
            .is_some_and(|active| matches!(active.set_build, SetBuild::ThroughSeam(_)));
        let bundle = self.level_loads.held_bundle();
        through_seam && bundle.is_some_and(|bundle| bundle.arrival_cells().is_none())
    }

    /// Grow the entity registry a step toward what the held level needs beside
    /// the entities a swap keeps. Its placements take their slots on the swap
    /// frame, and for a crowd that much new storage is most of a frame's time. A
    /// commit that comes sooner grows the rest itself.
    fn make_room_for_held_entities(&mut self) {
        let Some(bundle) = self.level_loads.held_bundle() else {
            return;
        };
        if let Some(session) = self.session.as_ref() {
            let script_ctx = &session.scripting.script_ctx;
            let data = script_ctx.data_registry.borrow();
            let slots =
                entities_placed_by(&bundle.world, &data.entities) + SLOTS_BESIDE_A_LEVELS_OWN;
            let mut registry = script_ctx.registry.borrow_mut();
            registry.make_room_step(slots);
        }
    }

    /// Commit the bundle a load beside the running level holds, releasing that
    /// level first in the same frame (pin P30). Its checks passed when it was
    /// ready, so nothing here fails. The running level's release drops only its
    /// own set and frees no cache entry; the commit rebuilds the bundle's
    /// extent-bound groups once if the scene extent moved since its build, loads
    /// its predicted models with no miss and no re-upload, and frees the entries
    /// only the released level referenced. The commit edge applies as on a
    /// loading screen (no visual hand-off is built for it yet), and what the
    /// load streamed becomes the running level's. `None`, changing nothing,
    /// when no beside load holds a ready bundle.
    // Tests alone commit one whole: play swaps to it.
    #[cfg(test)]
    pub(crate) fn commit_ready_beside_bundle(&mut self) -> Option<LevelCommitReport> {
        if !self.level_loads.beside_active() {
            return None;
        }
        self.commit_held_bundle()
    }

    /// Cancel a load beside the running level, if one is active: its stages
    /// retire through the list every frame polls, a held bundle's set and what
    /// streams into it are released, nothing is reported, and the running level
    /// is untouched (pin P28). Returns whether one was cancelled.
    pub(crate) fn cancel_beside_level_load(&mut self) -> bool {
        self.level_loads.beside_active() && self.cancel_active_level_load()
    }

    /// The failure route's beside half: the load's one report, its stages
    /// retiring, and nothing else. No state change toward Frontend, no exit:
    /// the running level stays Running with its cache entries (pin P31).
    pub(in crate::startup) fn finish_beside_level_failure(&mut self, reason: &str) {
        self.end_prefetch(PrefetchEnd::Failed(reason));
        log::error!(
            "[Loader] {reason}; the load beside the running level failed and it keeps running"
        );
    }
}
