//! One run of the commit's stages: the cursor, what stages hand one another,
//! and each stage's time. It borrows nothing between two units, so the next
//! may run on a later frame.
//! See: context/lib/boot_sequence.md §3

use std::time::Duration;

use super::lifecycle_commit_stages::{COMMIT_STAGES, InstallReach, StageBody, SwapPart};
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_commit_watch::{CommitWatch, StageTime};
use super::lifecycle_install_presentation::{LevelFogMasks, LevelSounds};
use super::lifecycle_install_world::WorldInstallRole;
use super::lifecycle_model_sweep::{LevelModels, PreparedModelSweep};
use super::lifecycle_world_cpu::WorldInstallState;
use super::lifecycle_world_placements::LevelPlacements;
use super::*;
use crate::app::held_bundle_view::BundleView;
use crate::level_load::{
    ArrivalCells, CheckedLevelBundle, LevelCollision, LevelCommitReport, ModelInstallParams,
    add_creation_counts,
};
use crate::render::LevelSetId;
use crate::startup::level_loads::HeldBundle;
use crate::startup::render_profile::renderer_surface_depth_tier;
use crate::startup::settle_hold::SettleHold;
use postretro_level_loader::LevelWorld;
use postretro_renderer::gpu_creation_counts;
use postretro_scripting_core::runtime::LevelScriptVm;
use postretro_scripting_core::state_crossings::SlotValues;

/// What the stages take from the load and hand one another. All of it owned.
pub(super) struct CommitState {
    /// The level, until its stage makes it `App::level`.
    world: Option<LevelWorld>,
    pub(super) view: Option<BundleView>,
    pub(super) collision: Option<LevelCollision>,
    /// The collision's, which goes to the level before it is named.
    pub(super) content_digest: [u8; 32],
    /// The set to publish.
    pub(super) set: Option<LevelSetId>,
    pub(super) prm_cache_root: PathBuf,
    models: LevelModels,
    pub(super) fog_masks: LevelFogMasks,
    pub(super) sounds: Option<LevelSounds>,
    pub(super) role: WorldInstallRole,
    pub(super) installed: WorldInstallState,
    /// Descriptor entities the running host registration has registered.
    pub(super) registered: usize,
    pub(super) report: LevelCommitReport,
    /// How the load settled, until the level enters Running. `None` for an
    /// install no load held.
    pub(super) hold: Option<SettleHold>,
    /// A host named the level when its bundle got ready.
    pub(super) named_when_ready: bool,
}

impl CommitState {
    /// The level before it is `App::level`.
    pub(super) fn pending_world(&self) -> &LevelWorld {
        self.world
            .as_ref()
            .expect("the level installs after every stage that reads it from the load")
    }

    /// The level while this run still holds it: `None` once it is `App::level`.
    pub(super) fn world(&self) -> Option<&LevelWorld> {
        self.world.as_ref()
    }

    pub(super) fn take_world(&mut self) -> LevelWorld {
        self.world.take().expect("the level installs once")
    }
}

/// Dropped part-way, a run leaves a level that `unload_level` cleans like any
/// other: `App::committing_set` names what it had not yet handed to the level,
/// and the registry takes back the slots no placement filled.
pub(super) struct StageRun {
    reach: InstallReach,
    /// The part of a swap's commit under way; `None` runs the whole list in its
    /// one order.
    part: Option<SwapPart>,
    /// The entry of [`COMMIT_STAGES`] to run next, or part-way through.
    next: usize,
    /// The stage at `next` ran a unit and has more.
    part_way: bool,
    state: CommitState,
    times: Vec<StageTime>,
    /// What the frame under way spent.
    watch: CommitWatch,
}

impl StageRun {
    /// Over a checked bundle: every stage when it brings a set to publish, else
    /// the renderer-less install.
    pub(super) fn of_bundle(app: &mut App, held: HeldBundle) -> Self {
        let HeldBundle {
            bundle,
            settle,
            named_when_ready,
            settle_target: _,
        } = held;
        let CheckedLevelBundle {
            world,
            collision,
            presentation,
            tiers,
            prm_cache_root,
            set,
            entry: _,
            seam: _,
            view,
        } = bundle;
        app.committing_set = set;
        let params =
            ModelInstallParams::at_tier(renderer_surface_depth_tier(tiers.surface_depth_quality));
        let reach = if set.is_some() {
            InstallReach::Presented
        } else {
            InstallReach::Level
        };
        #[cfg(test)]
        let reach = match app.level_loads.test.world_without_a_renderer {
            true => reach.max(InstallReach::World),
            false => reach,
        };
        Self::new(
            reach,
            CommitState {
                world: Some(world),
                view: Some(view),
                content_digest: collision.content_digest,
                collision: Some(collision),
                set,
                prm_cache_root,
                models: LevelModels::Prepared(Box::new(PreparedModelSweep::new(
                    presentation.models,
                    params,
                ))),
                fog_masks: LevelFogMasks::InSet,
                sounds: Some(LevelSounds::Decoded(presentation.sounds)),
                role: app.world_install_role(),
                installed: WorldInstallState::default(),
                registered: 0,
                report: LevelCommitReport::default(),
                hold: Some(settle),
                named_when_ready,
            },
        )
    }

    fn new(reach: InstallReach, state: CommitState) -> Self {
        Self {
            reach,
            part: None,
            next: 0,
            part_way: false,
            state,
            times: Vec::with_capacity(COMMIT_STAGES.len()),
            watch: CommitWatch::by_real_time(),
        }
    }

    /// Commit in a swap's three parts. The placements in `cells` go up with the
    /// first, and the others follow nearest first. Set before any stage ran.
    pub(super) fn swapping_in(mut self, cells: ArrivalCells) -> Self {
        debug_assert!(self.times.is_empty(), "a swap is one from its first stage");
        self.part = Some(SwapPart::Frame);
        self.state.installed.arrive_in(cells);
        self
    }

    /// The level's script runs in `vm`, as far as its load built it.
    pub(super) fn running_script_in(mut self, vm: Option<LevelScriptVm>) -> Self {
        self.state.installed.script_vm = vm;
        self
    }

    /// Go on with a watch that timed what the frame did before the first stage.
    pub(super) fn timed_by(mut self, watch: CommitWatch) -> Self {
        self.watch = watch;
        self
    }

    pub(super) fn watch(&mut self) -> &mut CommitWatch {
        &mut self.watch
    }

    pub(super) fn placements(&mut self) -> &mut LevelPlacements {
        &mut self.state.installed.placements
    }

    /// Run all of the swap frame's part, in this frame.
    pub(super) fn run_swap_frame(&mut self, app: &mut App) {
        while self.upcoming_part() == Some(SwapPart::Frame) {
            self.run_unit(app);
        }
    }

    /// The slots as the swap frame leaves them, for the level's own crossings.
    pub(super) fn keep_slots_left(&mut self, slots: Option<SlotValues>) {
        self.state.installed.slots_left = slots;
    }

    /// The part the next unit belongs to: once it is [`SwapPart::Arming`], all
    /// that is left runs in one frame. `None` once every stage ran, and
    /// throughout a commit in one part.
    pub(super) fn upcoming_part(&self) -> Option<SwapPart> {
        self.upcoming()?.0
    }

    /// Run one unit of the next stage this install reaches: a whole stage, or
    /// one entity's share of one that grows with the level. A caller may look at
    /// a clock before the next. Returns the stage and whether it has more, or
    /// `None` once every stage ran.
    pub(super) fn run_unit(&mut self, app: &mut App) -> Option<(&'static str, StageProgress)> {
        (self.part, self.next) = self.upcoming()?;
        let stage = &COMMIT_STAGES[self.next];
        let share = self
            .part
            .and_then(|part| stage.on_swap.share_in(part))
            .unwrap_or_default();
        self.state.installed.share = share;
        let created_before = gpu_creation_counts();
        self.watch.begin_work();
        let state = &mut self.state;
        let progress = match stage.body {
            StageBody::World(run) => {
                run(
                    &mut app.world_stage_host(state.role).handles,
                    &mut state.installed,
                );
                StageProgress::Done
            }
            StageBody::WorldUnits(run) => run(
                &mut app.world_stage_host(state.role).handles,
                &mut state.installed,
            ),
            StageBody::Models => {
                app.install_level_models(
                    state.role,
                    &state.installed,
                    &state.prm_cache_root,
                    &mut state.models,
                );
                state.models.count_into(&mut state.report);
                StageProgress::Done
            }
            StageBody::App(run) => {
                run(app, state);
                StageProgress::Done
            }
            StageBody::AppUnits(run) => run(app, state),
        };
        let took = self.watch.end_work(stage.name);
        self.add_time(stage.name, took);
        self.part_way = progress == StageProgress::More;
        if progress == StageProgress::Done {
            self.next += 1;
            // Line C is a loading screen's. A swap's own line reads the stage
            // times, for another load may take line C's marks over meanwhile.
            if self.part.is_none()
                && let Some(mark) = stage.mark
            {
                app.level_timings.record(mark);
            }
        }
        let created = gpu_creation_counts().since(created_before);
        self.count_created(created);
        if self.upcoming().is_none() {
            app.committing_set = None;
        }
        Some((stage.name, progress))
    }

    /// Run every stage left, in this frame.
    pub(super) fn run_all(&mut self, app: &mut App) {
        while self.run_unit(app).is_some() {}
        log::debug!("[Loader] commit stages: {}", self.time_summary());
    }

    /// A stage's units share one entry.
    fn add_time(&mut self, stage: &'static str, elapsed: Duration) {
        match self.times.last_mut() {
            Some((_, time)) if self.part_way => *time += elapsed,
            _ => self.times.push((stage, elapsed)),
        }
    }

    /// Add GPU objects the unit that just ran created on this thread.
    fn count_created(&mut self, created: postretro_renderer::GpuCreationCounts) {
        let total = &mut self.state.report.created;
        *total = add_creation_counts(*total, created);
    }

    pub(super) fn report(&self) -> LevelCommitReport {
        self.state.report
    }

    /// Each stage begun so far with its own time on this thread, in order.
    pub(super) fn stage_times(&self) -> &[StageTime] {
        &self.times
    }

    fn time_summary(&self) -> String {
        self.stage_times()
            .iter()
            .map(|(name, time)| format!("{name}={:.2}ms", time.as_secs_f64() * 1000.0))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The part under way and the index of the stage this install runs next, one
    /// it is part-way through included. A part that ran out hands over to the
    /// one after it, from the top of the list.
    fn upcoming(&self) -> Option<(Option<SwapPart>, usize)> {
        let mut part = self.part;
        let mut from = self.next;
        loop {
            if let Some(index) = self.stages_of(part, from).next() {
                return Some((part, index));
            }
            part = Some(part?.next()?);
            from = 0;
        }
    }

    /// The stages this install runs in `part`, by index, from the one at `from`.
    fn stages_of(&self, part: Option<SwapPart>, from: usize) -> impl Iterator<Item = usize> {
        let reach = self.reach;
        (from..COMMIT_STAGES.len()).filter(move |&index| {
            let stage = &COMMIT_STAGES[index];
            stage.reach <= reach && part.is_none_or(|part| stage.on_swap.share_in(part).is_some())
        })
    }
}

impl App {
    /// What every world stage of one install shares, resolved once: a trigger
    /// pool seed is a new run's, not a stage's.
    fn world_install_role(&self) -> WorldInstallRole {
        WorldInstallRole {
            suppress: self.is_connected_client(),
            trigger_pool_policy: self.session_boot_config.windowed_trigger_pool_policy(),
        }
    }

    /// A commit dropped part-way still holds its set unpublished, or its
    /// streaming load beside: release both. Once they are the level's, the
    /// level's own release already took them.
    pub(in crate::startup) fn release_committing_set(&mut self) {
        if let Some(set) = self.committing_set.take() {
            self.release_bundle_set(set);
        }
    }
}

/// How far a run has come.
#[cfg(any(test, feature = "observe-live"))]
impl StageRun {
    pub(super) fn next_stage(&self) -> Option<&'static str> {
        self.upcoming().map(|(_, index)| COMMIT_STAGES[index].name)
    }

    /// How many stages are still to run or to end. One that a swap runs in two
    /// parts counts in each.
    #[cfg(feature = "observe-live")]
    pub(super) fn stages_left(&self) -> usize {
        let Some((part, from)) = self.upcoming() else {
            return 0;
        };
        let later = std::iter::successors(part.and_then(SwapPart::next), |part| part.next());
        let later = later.map(|part| self.stages_of(Some(part), 0).count());
        self.stages_of(part, from).count() + later.sum::<usize>()
    }
}

/// How the main-thread oracle and the renderer-free fixtures run the list.
#[cfg(test)]
impl StageRun {
    /// Over a level parsed whole, whose models, fog masks and sounds install on
    /// this thread. The oracle publishes its set with its own renderer stage.
    pub(super) fn on_main_thread(
        app: &App,
        world: LevelWorld,
        collision: LevelCollision,
        prm_cache_root: PathBuf,
    ) -> Self {
        Self::new(
            InstallReach::Presented,
            CommitState {
                world: Some(world),
                view: None,
                content_digest: collision.content_digest,
                collision: Some(collision),
                set: None,
                prm_cache_root,
                models: LevelModels::Parse,
                fog_masks: LevelFogMasks::Upload,
                sounds: Some(LevelSounds::Load),
                role: app.world_install_role(),
                installed: WorldInstallState::default(),
                registered: 0,
                report: LevelCommitReport::default(),
                hold: None,
                named_when_ready: false,
            },
        )
    }

    /// `world` through every stage that needs no renderer.
    pub(super) fn without_renderer(app: &App, world: LevelWorld) -> Self {
        let collision = LevelCollision::from_level(&world).expect("fixture collision is valid");
        let mut run = Self::on_main_thread(app, world, collision, PathBuf::new());
        run.reach = InstallReach::World;
        run
    }

    /// Visit the level's placements by `rank`, lowest first. Set before the
    /// `placements` stage.
    pub(super) fn visiting_by(
        mut self,
        rank: impl Fn(&crate::scripting::map_entity::MapEntity) -> f32 + 'static,
    ) -> Self {
        self.state.installed.placements.visit_by(Box::new(rank));
        self
    }

    /// The level settled under `hold`: its run ends in Running.
    pub(super) fn settled_by(mut self, hold: SettleHold) -> Self {
        self.state.hold = Some(hold);
        self
    }

    /// Run the next stage to its end. Its name, or `None` once every stage ran.
    pub(super) fn run_next(&mut self, app: &mut App) -> Option<&'static str> {
        loop {
            let (stage, progress) = self.run_unit(app)?;
            if progress == StageProgress::Done {
                return Some(stage);
            }
        }
    }

    /// Run the stages before `name`.
    pub(super) fn run_to(&mut self, app: &mut App, name: &str) {
        while self.next_stage().is_some_and(|next| next != name) {
            self.run_next(app);
        }
        assert_eq!(self.next_stage(), Some(name), "the run reaches `{name}`");
    }

    pub(super) fn skip_next(&mut self) {
        let (part, index) = self.upcoming().expect("a stage to skip");
        (self.part, self.next) = (part, index + 1);
    }

    pub(super) fn stop_short_of_the_world(&mut self) {
        self.reach = InstallReach::Level;
    }

    /// A bundle with no set installs its world too.
    pub(super) fn reach_the_world(&mut self) {
        self.reach = InstallReach::World;
    }

    pub(super) fn renderer_stage_inputs(&mut self) -> (&mut LevelWorld, &Path) {
        (
            self.state
                .world
                .as_mut()
                .expect("the level is not installed yet"),
            &self.state.prm_cache_root,
        )
    }
}
