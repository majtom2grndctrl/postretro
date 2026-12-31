// The level load in flight: its generation, its commit order (loading screen or beside a running level), whether its stages run yet, and the whole load's progress counter.
// See: context/lib/boot_sequence.md §1, §4 · context/plans/done/level-load-pipeline/index.md (One pipeline, two commit orders, Cancellation, Progress covers the whole load)

use std::path::PathBuf;
use std::sync::Arc;

use postretro_level_loader::LevelLoadProgress;
use postretro_scripting_core::runtime::LevelScriptVm;

use crate::level_load::{CheckedLevelBundle, LevelLoadFailure, LevelLoadStages, LevelTiers};
#[cfg(feature = "observe-live")]
use crate::observability::HeldPhase;
use crate::seam_transition::SettleTarget;
use crate::startup::InFlightLevelLoad;
use crate::startup::settle_hold::SettleHold;

/// The App's level-load state machine. At most one load is active; a
/// cancelled or superseded load leaves only its retirement, which the App's
/// one retirement list polls.
///
/// A load's life:
/// 1. **Queued** ([`ActivePhase::Queued`]): resolved, its loading screen up,
///    no stage work at all (pin P12). It stays here until a full-ready
///    renderer and the session exist and every older generation's stages
///    have joined, so generations never overlap (pin P4) and no load's set
///    build ever begins on a renderer that is not full-ready.
/// 2. **Staged** ([`ActivePhase::Staged`]): dispatched with
///    `App::begin_level_load_stages`, which snapshots the tiers then (pin
///    P21). Every Loading frame polls it without blocking.
/// 3. **Ready** ([`ActivePhase::Ready`]): its bundle passed the commit's
///    checks and settles, streaming into its own unpublished set; its stages
///    retire.
/// 4. It ends exactly once: committed, failed through
///    `finish_level_failure`, or cancelled (superseded, a queued unload,
///    suspend), which reports nothing (pin P20).
///
/// A load's [`LoadOrder`] says which commit order it runs in. The
/// loading-screen order holds its bundle until it settles and commits it on the
/// next redraw. A load beside a running level ([`LoadOrder::Beside`]) shares
/// every step above, but its Running frames poll it, it stays Ready until its
/// caller commits it, and a failure leaves the running level Running. It may go
/// over to the loading-screen order once, in any phase
/// ([`LevelLoads::convert_to_loading_screen`]).
#[derive(Default)]
pub(crate) struct LevelLoads {
    /// The last generation handed out; each load takes the next.
    generation: u64,
    active: Option<ActiveLevelLoad>,
    /// This redraw does a swap's work, so nothing is built ahead on it.
    pub(crate) frame_swaps: bool,
    /// A dispatch that could not start (the engine pool failed to build):
    /// the active load's one failure, routed by the next Loading frame.
    pub(crate) pending_dispatch_failure: Option<LevelLoadFailure>,
    /// Test seams.
    #[cfg(test)]
    pub(crate) test: LoadTestSeams,
}

impl std::fmt::Debug for LevelLoads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LevelLoads")
            .field("generation", &self.generation)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

/// One load, from its request to its end.
pub(crate) struct ActiveLevelLoad {
    pub(crate) generation: u64,
    pub(crate) map_path: PathBuf,
    pub(crate) content_root: PathBuf,
    /// The whole load's counter: parse, prep and upload credit it from their
    /// threads, the settle from the main thread. The loading screen reads it.
    pub(crate) progress: Arc<LevelLoadProgress>,
    pub(crate) order: LoadOrder,
    pub(crate) set_build: SetBuild,
    pub(crate) phase: ActivePhase,
    /// The VM its level's script will run in, as far as it is built. `None` until
    /// a frame begins it, and for a level with no script. It ends with the load,
    /// or goes to its commit, which builds what it lacks.
    pub(crate) script_vm: Option<LevelScriptVm>,
    /// The renderer's uncaptured-error capture is armed for this load.
    pub(crate) error_capture_armed: bool,
}

impl std::fmt::Debug for ActiveLevelLoad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveLevelLoad")
            .field("generation", &self.generation)
            .field("map_path", &self.map_path)
            .field("order", &self.order)
            .field("set_build", &self.set_build)
            .field("phase", &self.phase)
            .field("error_capture_armed", &self.error_capture_armed)
            .finish_non_exhaustive()
    }
}

impl ActiveLevelLoad {
    /// The load runs beside a running level.
    pub(crate) fn is_beside(&self) -> bool {
        matches!(self.order, LoadOrder::Beside(_))
    }

    /// The player's tiers it was dispatched at, once dispatched.
    pub(crate) fn tiers(&self) -> Option<LevelTiers> {
        match &self.phase {
            ActivePhase::Queued => None,
            ActivePhase::Staged(stages) => Some(stages.tiers()),
            ActivePhase::Ready(held) => Some(held.bundle.tiers),
        }
    }

    /// How far it has come, for the live channel.
    #[cfg(feature = "observe-live")]
    pub(crate) fn held_phase(&self) -> HeldPhase {
        match self.phase {
            ActivePhase::Queued => HeldPhase::Queued,
            ActivePhase::Staged(_) => HeldPhase::Loading,
            ActivePhase::Ready(_) => HeldPhase::Ready,
        }
    }

    /// Release a parked set build: one still queued then dispatches
    /// unparked. Changes nothing for a build that is not parked.
    #[cfg(test)]
    pub(crate) fn release_set_build(&mut self) {
        self.set_build = SetBuild::AtOnce;
        if let ActivePhase::Staged(stages) = &self.phase {
            stages.release_set_build();
        }
    }
}

/// When a load's set build makes the level's pools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SetBuild {
    /// As soon as prep hands the geometry over.
    AtOnce,
    /// Once released (`App::release_beside_level_build`): until then the
    /// load reads, preps and uploads the rest, and never gets ready.
    // Tests alone park one yet.
    #[cfg_attr(not(test), allow(dead_code))]
    Parked,
    /// Once the renderer's fit guard finds room for them beside the running
    /// level: at the size of the level's window at this seam.
    ThroughSeam(Arc<str>),
}

/// Which of the pipeline's two commit orders a load runs in.
#[derive(Debug)]
pub(crate) enum LoadOrder {
    /// The loading-screen order: the installed level unloaded first, the
    /// loading screen up, the bundle settled behind it, then committed.
    LoadingScreen,
    /// Beside a running level: no unload, no loading screen, no
    /// `loading.progress` credit, and the uncaptured-error capture stays
    /// disarmed. The request's metadata waits here until the commit installs it.
    Beside(Box<InFlightLevelLoad>),
}

/// Whether the active load's stages run yet.
pub(crate) enum ActivePhase {
    /// Waiting to dispatch; no stage work.
    Queued,
    /// Dispatched: prep on the pool, the set build on the upload thread.
    Staged(Box<LevelLoadStages>),
    /// The checked bundle, its stages handed to retirement. The load owns its
    /// set, resident and unpublished, and what streams into it: a cancel or a
    /// failure releases both, and its hold goes with them.
    Ready(Box<HeldBundle>),
}

/// A checked bundle and the hold it settles under.
pub(crate) struct HeldBundle {
    pub(crate) bundle: CheckedLevelBundle,
    pub(crate) settle: SettleHold,
    /// A host named the level to its clients when the bundle got ready: its
    /// commit names it no more, and a cancel withdraws the name.
    pub(crate) named_when_ready: bool,
    /// Beside a running level, the cells it settles on.
    pub(crate) settle_target: Option<SettleTarget>,
}

impl std::fmt::Debug for ActivePhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActivePhase::Queued => f.write_str("Queued"),
            ActivePhase::Staged(stages) => f.debug_tuple("Staged").field(stages).finish(),
            ActivePhase::Ready(held) => f
                .debug_tuple("Ready")
                .field(&held.bundle.set)
                .field(&held.settle)
                .finish(),
        }
    }
}

impl LevelLoads {
    /// Make a queued loading-screen load for `map_path` the active one,
    /// under the next generation. The caller has already cancelled any
    /// active load.
    pub(crate) fn start(
        &mut self,
        map_path: PathBuf,
        content_root: PathBuf,
        progress: Arc<LevelLoadProgress>,
    ) -> u64 {
        self.start_in(
            LoadOrder::LoadingScreen,
            SetBuild::AtOnce,
            map_path,
            content_root,
            progress,
        )
    }

    /// Make a queued load of `load` beside the running level the active
    /// one, under the next generation. `progress` is the load's own counter,
    /// which its stages credit and nothing reads into `loading.progress`.
    /// The caller has already cancelled any active load.
    pub(crate) fn start_beside(
        &mut self,
        load: InFlightLevelLoad,
        set_build: SetBuild,
        progress: Arc<LevelLoadProgress>,
    ) -> u64 {
        let (map_path, content_root) = (load.map_path.clone(), load.content_root.clone());
        self.start_in(
            LoadOrder::Beside(Box::new(load)),
            set_build,
            map_path,
            content_root,
            progress,
        )
    }

    fn start_in(
        &mut self,
        order: LoadOrder,
        set_build: SetBuild,
        map_path: PathBuf,
        content_root: PathBuf,
        progress: Arc<LevelLoadProgress>,
    ) -> u64 {
        debug_assert!(self.active.is_none(), "cancel the active load first");
        self.generation += 1;
        self.active = Some(ActiveLevelLoad {
            generation: self.generation,
            map_path,
            content_root,
            progress,
            order,
            set_build,
            phase: ActivePhase::Queued,
            script_vm: None,
            error_capture_armed: false,
        });
        self.generation
    }

    pub(crate) fn active(&self) -> Option<&ActiveLevelLoad> {
        self.active.as_ref()
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut ActiveLevelLoad> {
        self.active.as_mut()
    }

    /// The load beside the running level goes on in the loading-screen order,
    /// its generation and phase as they stand. What its commit installs, for the
    /// caller, which has unloaded that level; `None` with no such load.
    ///
    /// A load dispatched through a seam keeps the pools its window sized, and
    /// goes on waiting for the fit guard if it has yet to make them.
    pub(crate) fn convert_to_loading_screen(&mut self) -> Option<Box<InFlightLevelLoad>> {
        let active = self.active.as_mut()?;
        match std::mem::replace(&mut active.order, LoadOrder::LoadingScreen) {
            LoadOrder::Beside(load) => {
                active.set_build = SetBuild::AtOnce;
                Some(load)
            }
            LoadOrder::LoadingScreen => None,
        }
    }

    /// End the active load's tenure here; the caller retires its stages.
    pub(crate) fn take_active(&mut self) -> Option<ActiveLevelLoad> {
        self.active.take()
    }

    /// The active load's stages, once dispatched.
    #[cfg(test)]
    pub(crate) fn staged(&self) -> Option<&LevelLoadStages> {
        match &self.active.as_ref()?.phase {
            ActivePhase::Staged(stages) => Some(stages),
            ActivePhase::Queued | ActivePhase::Ready(_) => None,
        }
    }

    /// Whether the active load was dispatched.
    #[cfg(test)]
    pub(crate) fn is_staged(&self) -> bool {
        matches!(
            self.active.as_ref().map(|active| &active.phase),
            Some(ActivePhase::Staged(_))
        )
    }

    /// The active load, if it runs beside a running level.
    pub(crate) fn beside(&self) -> Option<&ActiveLevelLoad> {
        self.active.as_ref().filter(|active| active.is_beside())
    }

    /// The active load runs beside a running level.
    pub(crate) fn beside_active(&self) -> bool {
        self.beside().is_some()
    }

    /// The active load is that of `generation`, beside a running level.
    pub(crate) fn runs_beside(&self, generation: u64) -> bool {
        self.beside()
            .is_some_and(|active| active.generation == generation)
    }

    /// The active load's generation.
    pub(crate) fn active_generation(&self) -> Option<u64> {
        self.active.as_ref().map(|active| active.generation)
    }

    /// The checked bundle and all it settles under, once ready.
    pub(crate) fn held(&self) -> Option<&HeldBundle> {
        match &self.active.as_ref()?.phase {
            ActivePhase::Ready(held) => Some(held),
            ActivePhase::Queued | ActivePhase::Staged(_) => None,
        }
    }

    pub(crate) fn held_mut(&mut self) -> Option<&mut HeldBundle> {
        match &mut self.active.as_mut()?.phase {
            ActivePhase::Ready(held) => Some(held),
            ActivePhase::Queued | ActivePhase::Staged(_) => None,
        }
    }

    /// The checked bundle the active load holds, once ready.
    pub(crate) fn held_bundle(&self) -> Option<&CheckedLevelBundle> {
        self.held().map(|held| &held.bundle)
    }

    pub(crate) fn held_bundle_mut(&mut self) -> Option<&mut CheckedLevelBundle> {
        self.held_mut().map(|held| &mut held.bundle)
    }

    /// How the held bundle settles, once ready.
    pub(crate) fn settle_hold(&self) -> Option<&SettleHold> {
        self.held().map(|held| &held.settle)
    }

    pub(crate) fn settle_hold_mut(&mut self) -> Option<&mut SettleHold> {
        self.held_mut().map(|held| &mut held.settle)
    }
}

/// A test's edit of every dispatch's prep inputs.
#[cfg(test)]
pub(crate) type EditInputs = Box<dyn Fn(&mut crate::level_load::LevelPrepInputs)>;

/// A test's stand-in for what a Loading frame's transport poll received.
#[cfg(test)]
pub(crate) type TransportReceipt = Box<dyn FnOnce(&mut crate::App)>;

/// A test's edit of a bundle just taken, before its checks.
#[cfg(test)]
pub(crate) type EditBundle = Box<dyn FnOnce(&mut crate::App, &mut crate::level_load::LevelBundle)>;

/// What tests reach into the state machine with.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct LoadTestSeams {
    /// Applied to every dispatch's prep inputs: hooks, roots.
    pub(crate) edit_inputs: Option<EditInputs>,
    /// Loading-frame transport polls, counted.
    pub(crate) transport_polls: usize,
    /// Every load dispatched, by generation, with whether a level was
    /// installed at that moment.
    pub(crate) dispatched: Vec<(u64, bool)>,
    /// Runs once on the next Loading frame, right after its transport poll:
    /// stands in for what that poll received.
    pub(crate) on_transport_poll: Option<TransportReceipt>,
    /// What the last bundle's set build created on the upload thread, all
    /// parts and its model parts, read as its stages retire.
    pub(crate) last_upload_creations: Option<(
        postretro_renderer::GpuCreationCounts,
        postretro_renderer::GpuCreationCounts,
    )>,
    /// Applied once, to the next bundle taken, before its checks.
    pub(crate) edit_bundle: Option<EditBundle>,
    /// Bundles the commit's checks ran on, counted.
    pub(crate) commit_checks: usize,
    /// A bundle with no set installs all that needs no renderer.
    pub(crate) world_without_a_renderer: bool,
    /// Times the next swap's commit.
    pub(crate) swap_clock: Option<crate::startup::lifecycle::StageClock>,
    /// Times what the next frame builds of a held level's VM.
    pub(crate) script_vm_clock: Option<crate::startup::lifecycle::StageClock>,
    /// When a stand-in frame asks about its seams; the time itself with none.
    pub(crate) evaluated_at: Option<std::time::Instant>,
    /// The last swap whose commit ended, whole or not.
    pub(crate) ended_swap: Option<crate::startup::lifecycle::SwapReport>,
}
