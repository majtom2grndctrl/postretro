//! The swap: leave the running level through a seam for the one held beside it,
//! with no loading screen between them. One frame unloads the first and commits
//! what it draws of the second; the frames after it, the stepper, commit the
//! rest a little at a time.
//! See: context/lib/boot_sequence.md §3 (Swap in parts, The stepper)

use std::time::Duration;

use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::state_crossings::SlotValues;
use postretro_visibility::VisibleCells;

use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_stages::{LEVEL_LOAD, SwapPart};
use super::lifecycle_commit_watch::CommitWatch;
use super::lifecycle_swap_report::SwapReport;
use super::*;
use crate::app::world_less_frame::HeldLevelView;
use crate::level_load::ArrivalCells;
#[cfg(feature = "observe-live")]
use crate::observability::LevelSwapDump;
use crate::session::role_state::SessionRole;
use crate::startup::commit_edge::LevelEntry;
use crate::startup::level_loads::{LoadOrder, SetBuild};

/// The CPU time of a stepper frame past which it starts no more commit work: it
/// overruns by one unit at most. With it no crossing frame on an i5-9400F passed
/// 16.7 ms of CPU. A frame's streaming has as much of its own
/// (`STREAMING_DRAINS_CPU_CEILING`).
pub(super) const STEPPER_CPU_CAP: Duration = Duration::from_millis(4);
// With none, no frame would start any work, and no swap would end.
const _: () = assert!(!STEPPER_CPU_CAP.is_zero());

/// A swap whose level is not whole yet: the rest of its commit, and what it did
/// so far. The App holds it from the swap frame to the stepper's last frame.
/// Whatever ends the level drops it first. The entity slots no placement filled
/// stay reserved until that unload clears the registry.
pub(crate) struct LevelSwap {
    run: StageRun,
    report: SwapReport,
    /// The cell each player stood in on the last frame that drew, or arrived in.
    stood_in: Vec<(EntityId, u32)>,
    /// The frame saw to the swap's save before the stepper's turn.
    saw_to_save: bool,
}

impl LevelSwap {
    /// One frame's commit work. True once every stage ran.
    ///
    /// The part that arms the level runs whole, on a frame that did no other
    /// commit work: that frame also runs the level's first full tick, which
    /// wakes everyone the level placed. What the frame did first for a save is
    /// counted in its time and takes none of the stages' share.
    fn step(&mut self, app: &mut App) -> bool {
        let watch = self.run.watch();
        let before = if std::mem::take(&mut self.saw_to_save) {
            watch.begin_work();
            watch.spent()
        } else {
            watch.begin_frame();
            Duration::ZERO
        };
        let mut worked = false;
        loop {
            match self.run.upcoming_part() {
                None => return true,
                Some(_) if self.run.watch().spent() - before >= STEPPER_CPU_CAP => return false,
                Some(SwapPart::Arming) if worked => return false,
                Some(SwapPart::Arming) => self.arm(app),
                Some(SwapPart::Frame | SwapPart::Stepper) => {
                    self.run.run_unit(app);
                    worked = true;
                }
            }
        }
    }

    /// How far it is, for the live channel.
    #[cfg(feature = "observe-live")]
    pub(crate) fn dump(&self) -> LevelSwapDump {
        self.report
            .dump(self.run.next_stage(), self.run.stages_left())
    }

    fn arm(&mut self, app: &mut App) {
        let seam = &self.report.seam;
        let shut = app.doors_held_shut_at(seam);
        while let Some((stage, _)) = self.run.run_unit(app) {
            if stage == LEVEL_LOAD {
                app.warn_of_doors_started(seam, &shut);
            }
        }
    }
}

impl App {
    /// Swap to the level held beside the running one, whose load is through
    /// `seam`. The caller has seen the held level settle; this neither asks nor
    /// checks its bundle again.
    ///
    /// Call it from the frame's request drain and nowhere else. That runs before
    /// the frame ticks and before it gathers what it draws, so the frame goes on
    /// in the new level whole. Any later, what it holds of the level left behind
    /// (entity ids, visible cells) would be read against the new one.
    ///
    /// What of the level left behind goes on is the unload table's to say. Its
    /// players arrive by the seam, or at the new level's starts if they stood
    /// outside it.
    ///
    /// False, changing nothing, unless a level runs whole, this machine places
    /// its players, and the held level's load has a window at `seam`: a warning
    /// says which it was.
    pub(crate) fn swap_through_seam(&mut self, seam: &str) -> bool {
        let cells = match self.arrival_cells_through(seam) {
            Ok(cells) => cells,
            Err(why) => {
                log::warn!("[Loader] no swap through seam `{seam}`: {why}");
                return false;
            }
        };
        self.bring_script_time_to_frame();
        let mut watch = self.new_swap_watch();
        let report = self.new_swap_report(seam);
        let level = postretro_telemetry::active()
            .then(|| self.level_loads.active())
            .flatten()
            .map(|active| {
                crate::startup::timing_events::committed_level(active.generation, &active.map_path)
            });

        let aspect = self.camera.aspect();
        self.report_geometry_install();
        self.release_level(Some(seam), true, LevelEntry::SeamSwap);
        self.start_level_at_seam(seam);
        watch.end_work("unload");
        watch.begin_work();
        let cells = self.with_what_the_first_player_sees(cells, aspect);
        watch.end_work("arrival_view");

        let mut run = self
            .take_held_commit()
            .expect("an unload ends no load beside its level")
            .swapping_in(cells)
            .timed_by(watch);
        run.run_swap_frame(self);
        // The level every later event names.
        postretro_telemetry::set_level(level);
        run.watch().begin_work();
        // Too small a share of the frame for a name of its own.
        run.keep_slots_left(self.settle_slots_of_a_swap());
        // The GPU starts on what the commit wrote while this frame ticks, and
        // the frame's own submit carries that much less.
        if let Some(renderer) = self.renderer.as_ref() {
            renderer.submit_queued_writes();
        }
        run.watch().end_work("early_submit");
        self.enter_running_through_a_seam(run.watch().now());
        self.hold_swapped_level();
        self.note_players_arrive();

        let mut swap = LevelSwap {
            run,
            report,
            stood_in: self.cells_arrived_in(),
            saw_to_save: false,
        };
        swap.report.count_swap_frame(swap.run.watch());
        self.level_swap = Some(Box::new(swap));
        true
    }

    /// Where the level held beside the running one takes players through
    /// `seam`, or why no swap can go there now.
    fn arrival_cells_through(&self, seam: &str) -> Result<ArrivalCells, &'static str> {
        if self.boot_state != BootState::Running {
            return Err("no level is running");
        }
        if self.level_swap.is_some() {
            return Err("the last swap is not whole yet");
        }
        if self.session_role() == SessionRole::Client {
            return Err("a client goes where its host does");
        }
        let Some(active) = self.level_loads.beside() else {
            return Err("no level is loaded beside the running one");
        };
        if !matches!(&active.set_build, SetBuild::ThroughSeam(name) if **name == *seam) {
            return Err("the level beside was not loaded through it");
        }
        let Some(held) = self.level_loads.held_bundle() else {
            return Err("the level beside is still loading");
        };
        let cells = held.arrival_cells().cloned();
        cells.ok_or("the level beside has no window at it")
    }

    /// The swap frame committed what it does. The slots read of the player who
    /// arrived, not as they last did of the one who left; a crossing on the
    /// player counts starts over from the players who are here; and what every
    /// slot holds is what the level's own crossings compare with once they arm.
    pub(super) fn settle_slots_of_a_swap(&mut self) -> Option<SlotValues> {
        let session = self.session.as_mut()?;
        let scripting = &mut session.scripting;
        scripting
            .player_hud_state
            .tick_for_role_and_report_sampled_weapon(false, None);
        let script_ctx = &scripting.script_ctx;
        session
            .crossing_detector
            .start_player_counts_over(script_ctx);
        Some(SlotValues::of(&script_ctx.slot_table.borrow()))
    }

    /// Until the `level_let_go` stage nothing of the level acts but its players.
    fn hold_swapped_level(&mut self) {
        if let Some(session) = self.session.as_ref() {
            let registry = &session.scripting.script_ctx.registry;
            registry.borrow_mut().hold_level();
        }
    }

    /// The level acts from here on. One behind a loading screen was never held.
    pub(super) fn let_swapped_level_go(&mut self) {
        if let Some(session) = self.session.as_ref() {
            let registry = &session.scripting.script_ctx.registry;
            registry.borrow_mut().release_level_hold();
        }
    }

    /// The level left behind went, and every pawn's state with it. As at any
    /// level start through a seam, the level entered spawns at the seam's own
    /// starts, each guest gets back what it carries, and the save is of now. Made
    /// before the commit: its spawns, respawns and hints all choose within that
    /// set.
    fn start_level_at_seam(&mut self, seam: &str) {
        let load = self
            .level_loads
            .active()
            .and_then(|active| match &active.order {
                LoadOrder::Beside(load) => Some(load),
                LoadOrder::LoadingScreen => None,
            });
        let destination = load.and_then(|load| load.entry.catalog_id.clone());
        self.owe_save_on_seam_swap(destination.as_deref(), seam);
    }

    /// `cells`, and what the first player sees where they arrive, unless that is
    /// in them. The commit presents this pose, which its settle hold keeps.
    fn with_what_the_first_player_sees(
        &mut self,
        cells: ArrivalCells,
        aspect: f32,
    ) -> ArrivalCells {
        let Some((pose, cell)) = self.held_level().map(|level| {
            let pose = self.bundle_presented_pose(level);
            (pose, level.world.locate_cell(pose.position) as u32)
        }) else {
            return cells;
        };
        if let Some(hold) = self.level_loads.settle_hold_mut() {
            hold.pose = Some(pose);
        }
        if cells.hold(Some(cell)) {
            return cells;
        }
        let seen = self.held_cells_seen_from(&pose.held_view(aspect));
        cells.also_placing(&seen)
    }

    /// Every cell of the held level `view` draws, those its mirror does
    /// included.
    pub(crate) fn held_cells_seen_from(&mut self, view: &HeldLevelView) -> Vec<u32> {
        let preset = self
            .renderer
            .as_ref()
            .and_then(|renderer| renderer.planar_reflection_preset());
        // Out of the App for the walk, which reads the bundle's level beside it.
        let Some(bundle) = self.level_loads.held_bundle_mut() else {
            return Vec::new();
        };
        let mut held_view = std::mem::take(&mut bundle.view);
        let seen = self.held_level().map(|level| {
            let visible = self.held_bundle_visibility(level, &mut held_view, view, preset);
            let seen = match held_view.planar().drawn_cells(&visible.visible_cells) {
                VisibleCells::Culled(cells) => cells.clone(),
                VisibleCells::DrawAll => (0..level.world.cell_count() as u32).collect(),
            };
            held_view.recycle(visible);
            seen
        });
        if let Some(bundle) = self.level_loads.held_bundle_mut() {
            bundle.view = held_view;
        }
        seen.unwrap_or_default()
    }

    /// The name a peer knows the running level by.
    pub(crate) fn running_level_identity(&self) -> String {
        let source = self.active_level_source.as_ref();
        source
            .map(|source| level_identity(source, &self.content_root))
            .unwrap_or_default()
    }

    fn new_swap_report(&self, seam: &str) -> SwapReport {
        let active = self.level_loads.active();
        let generation = active.map_or(0, |active| active.generation);
        let to = active.and_then(|active| match &active.order {
            LoadOrder::Beside(load) => Some(load),
            LoadOrder::LoadingScreen => None,
        });
        SwapReport {
            seam: seam.to_string(),
            from: self.running_level_identity(),
            to: to.map(|load| load.identity()).unwrap_or_default(),
            generation,
            since_dispatch: self.seam_transition.since_dispatch_of(generation),
            swap_frame: Duration::ZERO,
            swap_frame_stages: Vec::new(),
            stepper_frames: 0,
            slowest_frame: Duration::ZERO,
            slowest_stage: None,
            owed_save: Duration::ZERO,
            late_spawns: 0,
            incomplete_entries: 0,
            stopped_by: None,
        }
    }

    fn new_swap_watch(&mut self) -> CommitWatch {
        #[cfg(test)]
        if let Some(clock) = self.level_loads.test.swap_clock.take() {
            return CommitWatch::new(clock);
        }
        CommitWatch::by_real_time()
    }

    /// The load whose level is entered and not whole yet. Until it is, its
    /// players tick and nothing the map placed may act: `levelLoad` has not
    /// fired, and some placements have not spawned.
    pub(crate) fn swap_under_way(&self) -> Option<u64> {
        self.level_swap.as_ref().map(|swap| swap.report.generation)
    }

    /// This thread's share of the save an earlier frame read, if there is any now:
    /// a thread of its own writes the files. A swap still under way counts the
    /// share in this frame, ahead of its stages.
    pub(super) fn step_owed_save(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.saves.owes_step() {
            return;
        }
        let mut swap = self.level_swap.as_deref_mut();
        if let Some(swap) = swap.as_mut() {
            swap.run.watch().begin_frame();
        }
        crate::session::saves::step_owed_save(session);
        if let Some(swap) = swap {
            swap.report.owed_save += swap.run.watch().end_work("owed_save");
            swap.saw_to_save = true;
        }
    }

    /// One frame of the swap under way: at the redraw boundary, once the frame's
    /// requests drained and before anything ticks. So a request ends the level
    /// before another stage runs, and the level's first whole tick is the one
    /// after `levelLoad`, on the same frame. `before_drain` is what
    /// [`Self::swap_under_way`] answered before that drain: a swap it made has
    /// done its work for this frame.
    pub(crate) fn step_level_swap(&mut self, before_drain: Option<u64>) {
        if before_drain.is_none() || self.swap_under_way() != before_drain {
            return;
        }
        let Some(mut swap) = self.level_swap.take() else {
            return;
        };
        self.bring_script_time_to_frame();
        let finished = swap.step(self);
        let LevelSwap { run, report, .. } = &mut *swap;
        report.count_stepper_frame(run.watch());
        if finished {
            run.report().warn_of_uncounted_creations();
            report.log_line(run.stage_times());
            self.end_level_swap(*swap);
        } else {
            self.level_swap = Some(swap);
        }
    }

    /// `by` ends the level before the swap to it is whole: its commit stops where
    /// it is, and what it installed goes with the level. So do the commands that
    /// waited for it, and the load it came from, which nothing may name again.
    pub(crate) fn abandon_level_swap(&mut self, by: &'static str) {
        if let Some(mut swap) = self.level_swap.take() {
            if let Some(session) = self.session.as_ref() {
                let dropped = session.scripting.script_ctx.held_commands.take().len();
                if dropped > 0 {
                    log::debug!("[Swap] dropped {dropped} command(s) that waited for the level");
                }
            }
            self.level_load = None;
            swap.report.stopped_by = Some(by);
            self.end_level_swap(*swap);
        }
    }

    fn end_level_swap(&mut self, swap: LevelSwap) {
        swap.report.emit();
        #[cfg(test)]
        {
            self.level_loads.test.ended_swap = Some(swap.report);
        }
    }

    /// A frame drew `main` of the running level. While a swap is under way,
    /// count what that showed missing: a placement in a drawn cell, and a player
    /// who stepped into a cell one was to stand in. A player new to the level
    /// arrived in their cell, and stepped into none.
    pub(crate) fn count_what_a_swap_drew_missing(&mut self, main: &VisibleCells) {
        let App {
            level_swap,
            level,
            presentation,
            session,
            ..
        } = self;
        let (Some(swap), Some(world), Some(session)) =
            (level_swap.as_deref_mut(), level.as_ref(), session.as_ref())
        else {
            return;
        };
        let LevelSwap {
            run,
            report,
            stood_in,
            ..
        } = swap;
        let placements = run.placements();
        report.late_spawns += placements.count_late(presentation.planar_render.drawn_cells(main));
        let registry = session.scripting.script_ctx.registry.borrow();
        let stand_in = cells_players_stand_in(&registry, world);
        for &(player, cell) in &stand_in {
            let mut before = stood_in.iter().filter(|(stood, _)| *stood == player);
            let stepped_in = before.any(|&(_, left)| left != cell);
            if stepped_in && placements.lacks_one_in(cell) {
                report.incomplete_entries += 1;
            }
        }
        *stood_in = stand_in;
    }

    fn cells_arrived_in(&self) -> Vec<(EntityId, u32)> {
        let (Some(world), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return Vec::new();
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        cells_players_stand_in(&registry, world)
    }
}

/// Each player, and the cell they stand in.
fn cells_players_stand_in(registry: &EntityRegistry, world: &LevelWorld) -> Vec<(EntityId, u32)> {
    registry
        .iter_with_kind(ComponentKind::PlayerMovement)
        .filter_map(|(player, _)| {
            let at = registry.get_component::<Transform>(player).ok()?;
            Some((player, world.locate_cell(at.position) as u32))
        })
        .collect()
}
