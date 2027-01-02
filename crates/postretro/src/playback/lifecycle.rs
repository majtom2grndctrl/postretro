// Playback's App hooks: arming as its level settles, the held view, each world
// frame's begin and end, aborts on level requests and joins, the settle
// outcome, and the stall timeout's event-loop wait.
// See: context/lib/rendering_pipeline.md §12 · context/lib/boot_sequence.md §1 (Settling), §4

use std::net::SocketAddr;
use std::time::Instant;

use winit::event_loop::{ActiveEventLoop, ControlFlow};

use crate::App;
use crate::app::world_less_frame::HeldLevelView;
use crate::session::Session;
use crate::startup::{BootState, LevelRequest, LevelSource, LoopExit};

use super::ActivePlayback;
use super::marks::LifeKey;
use super::route::{self, Identity};
use super::run::{Phase, RowKind};
use super::stall::WaitScreen;

/// How a run ends.
enum Ending {
    Complete,
    /// The record is marked aborted with the reason, and the session exits
    /// non-zero naming it.
    Aborted(String),
    /// The session is already exiting on this error: the record is marked
    /// aborted with its message, and the session's own error stays the exit.
    Failed(String),
}

/// What a held frame does with its view.
pub(crate) enum HeldView {
    Hold(HeldLevelView),
    /// The level refused the route: the run stops, naming why.
    Refused(String),
}

impl App {
    /// The session's first gameplay level is ready and settling: the route's
    /// bake must be the level's (id-51 hash and walk epoch). A match arms the
    /// run; a mismatch answers why, and nothing commits. A frontend backdrop is
    /// never the route's level. A connected client's level is its host's world,
    /// which a route cannot measure: the run aborts instead of arming.
    fn playback_match_held_level(&mut self) -> Option<String> {
        let awaiting = self
            .playback
            .active
            .as_ref()
            .is_some_and(|active| active.run.phase() == Phase::AwaitingLevel);
        if !awaiting {
            return None;
        }
        let level = self.held_level()?;
        if self.bundle_is_backdrop(level) {
            return None;
        }
        let path = level.load.map_path.display().to_string();
        if self.is_connected_client() {
            self.playback_abort(Some(format!(
                "level {path} loaded as a connected client: a route measures a local level"
            )));
            return None;
        }
        let bake = postretro_camera_route::bake_identity(&path, level.world);
        let matched = self.playback.active.as_mut()?.match_level(&path, bake);
        if matched.is_ok() {
            self.playback_arm_timing();
        }
        matched.err()
    }

    /// Install's camera step on a gameplay level, never a frontend backdrop: a
    /// recording takes the level's bake, and an armed route takes the pawn's
    /// life state as the baseline its first planned frame compares with, so a
    /// change by then is named before the first row, never on it.
    ///
    /// `start_pose_moved_pawn`: this install's `--start-pose` moved the local
    /// pawn. The record's pawn hold names what install did, not what the
    /// launch asked: a pawnless session's start pose places the camera only.
    pub(crate) fn playback_level_installed(&mut self, start_pose_moved_pawn: bool) {
        if self.frontend_menu_is_present() {
            return;
        }
        self.recording_level_installed();
        let life_key = self.playback_life_key();
        let Some(active) = self.playback.active.as_mut() else {
            return;
        };
        if active.run.phase() != Phase::Settling {
            return;
        }
        active
            .record
            .set_pawn_hold(super::record::PawnHold::of_install(start_pose_moved_pawn));
        active.life.seed(life_key);
    }

    /// A held frame's view: the route's first pose at its FOV once its level
    /// armed the run, else `fallback`. `None` after stopping a run whose route
    /// the level refused.
    pub(crate) fn playback_held_view(
        &mut self,
        event_loop: &impl LoopExit,
        fallback: HeldLevelView,
    ) -> Option<HeldLevelView> {
        match self.playback_held_view_for(fallback) {
            HeldView::Hold(view) => Some(view),
            HeldView::Refused(refusal) => {
                log::error!("[Playback] {refusal}");
                self.exit_result = Err(anyhow::anyhow!(refusal));
                event_loop.exit();
                None
            }
        }
    }

    pub(crate) fn playback_held_view_for(&mut self, fallback: HeldLevelView) -> HeldView {
        if let Some(refusal) = self.playback_match_held_level() {
            self.playback.active = None;
            self.playback.stall = None;
            return HeldView::Refused(refusal);
        }
        let aspect = self.camera.aspect();
        let held = self
            .playback
            .active
            .as_ref()
            .and_then(|active| active.view(active.run.settling_pose()?, 0.0))
            .map(|view| view.held_view(aspect));
        HeldView::Hold(held.unwrap_or(fallback))
    }

    /// The commit edge: how the route's level settled goes in the record
    /// header.
    pub(crate) fn playback_level_settled(&mut self, timed_out: bool) {
        if let Some(active) = self.playback.active.as_mut()
            && active.run.phase() == Phase::Settling
        {
            active.record.set_settle(timed_out);
        }
    }

    /// A Running frame, after its tick loop and before its eye and streaming
    /// step: pick the frame's pose, log a pawn life-state change against the
    /// previous frame, close the span before the first row on the first
    /// planned frame, and mark the frame's GPU work with the index its row
    /// will take.
    pub(crate) fn playback_begin_world_frame(&mut self, now: Instant) {
        let life_key = self.playback_life_key();
        let Some(active) = self.playback.active.as_mut() else {
            return;
        };
        if !active.run.is_playing() {
            return;
        }
        active.presented = false;
        active.streamed = false;
        active.frame_interval_us = active.last_frame_start.map(|previous| {
            u64::try_from(now.duration_since(previous).as_micros()).unwrap_or(u64::MAX)
        });
        active.last_frame_start = Some(now);
        let Some(plan) = active.run.begin_world_frame(now) else {
            return;
        };
        let first_row = active.memory.needs_baseline();
        observe_life_state(active, self.session.as_ref(), life_key, first_row);
        if first_row {
            // The run's first row: load and settle peaks close apart, and
            // the first window's count from here. After the life-state check,
            // so a change since arming lands in this span, not on a window.
            let snapshot = active
                .memory
                .read(self.renderer.as_ref(), self.session.as_ref());
            active
                .memory
                .close_before_first_row(snapshot, &mut active.record);
        }
        if plan.kind == RowKind::Route && !active.record.has_rendered() {
            active.record.set_rendered(
                active.file.header.projection.hfov_degrees,
                self.camera.aspect(),
            );
        }
        let frame = active.record.next_frame();
        let needs_context = !active.record.has_context();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_frame_mark(Some(frame));
        }
        if needs_context
            && let Some(context) = self.playback_run_context()
            && let Some(active) = self.playback.active.as_mut()
        {
            active.record.set_context(context);
        }
        self.playback_sample_begin();
    }

    /// The followed local pawn's life-state identity, when one exists.
    fn playback_life_key(&self) -> Option<LifeKey> {
        self.playback.active.as_ref()?;
        let session = self.session.as_ref()?;
        let registry = session.scripting.script_ctx.registry.borrow();
        let pawn = crate::followed_player_pawn(&registry)?;
        let movement = registry
            .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
            .ok()?;
        Some(LifeKey {
            pawn: pawn.to_raw(),
            teleport_generation: movement.teleport.generation,
            life_state: movement.life_state,
            life_state_entry: movement.life_state_entry,
            table_revision: movement.life_state_table_revision,
        })
    }

    /// The frame's end: writes its row, if it has one, and advances. After
    /// the last pose's route frame the record is written, once, and the
    /// session exits 0, or non-zero if the write failed.
    pub(crate) fn playback_end_frame(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(recording) = self.playback.recording.as_mut() {
            recording.end_frame();
        }
        self.playback_finish_frame();
        self.playback_take_exit(event_loop);
    }

    pub(crate) fn playback_finish_frame(&mut self) {
        let fill = self.playback_row_fill();
        let session = self.session.as_ref();
        let renderer = self.renderer.as_ref();
        let Some(active) = self.playback.active.as_mut() else {
            return;
        };
        let presented = std::mem::take(&mut active.presented);
        let streamed = std::mem::take(&mut active.streamed);
        let planned = active.run.current().is_some();
        let outcome = active.run.finish_frame(presented, streamed);
        if let Some(plan) = outcome.row {
            let marks = active.marks.take_row_marks();
            active.record.push_row(
                plan,
                active.frame_interval_us,
                marks,
                fill.unwrap_or_default(),
            );
            // From the first row on, hold rows included, so a run aborted
            // during the hold still names a seeded cap.
            let cap = super::sample::cap_report(session);
            active.record.set_cap(cap);
            // A window's close, and only its close, reads a memory snapshot.
            if let Some(closed) =
                active
                    .windows
                    .after_row(active.record.rows(), active.args.pacing.key(), cap)
            {
                let snapshot = active.memory.read(renderer, session);
                active
                    .memory
                    .close_window(closed, snapshot, &mut active.record);
            }
            // The run's first world frame disarms the stall timeout.
            if plan.kind != RowKind::NoDraw {
                self.playback.stall = None;
            }
        }
        if planned {
            active.marks.after_frame(presented);
        }
        self.playback_take_gpu_samples();
        if outcome.complete {
            self.end_playback_run(Ending::Complete);
        }
    }

    /// Why `request` would end a playing run, naming it; `None` when no run
    /// is playing.
    pub(crate) fn playback_request_abort_reason(&self, request: &LevelRequest) -> Option<String> {
        let active = self.playback.active.as_ref()?;
        if !active.run.is_playing() {
            return None;
        }
        Some(match request {
            LevelRequest::Unload => "level unload requested".to_string(),
            LevelRequest::HostLevel { catalog_id, .. } => {
                format!("host level `{catalog_id}` requested")
            }
            LevelRequest::Seam {
                catalog_id, seam, ..
            } => {
                format!("level seam `{seam}` crossing to `{catalog_id}` requested")
            }
            LevelRequest::Load(source) if self.playback_level_source().as_ref() == Some(source) => {
                format!("level reload requested ({})", describe_source(source))
            }
            LevelRequest::Load(source) => {
                format!("level change requested ({})", describe_source(source))
            }
        })
    }

    /// Where the playing run's level came from, installed or still settling.
    fn playback_level_source(&self) -> Option<LevelSource> {
        self.active_level_source.clone().or_else(|| {
            let level = self.held_level()?;
            Some(crate::startup::lifecycle::level_source_for_load_entry(
                &level.load.entry,
            ))
        })
    }

    /// Why a frontend join to `addr` would end the run: any run not yet
    /// ended, one still awaiting its level included. A run launched with no
    /// map waits on the frontend, and a join there would install the host's
    /// level as the route's, whose eye a connected client adjusts.
    pub(crate) fn playback_join_abort_reason(&self, addr: SocketAddr) -> Option<String> {
        let active = self.playback.active.as_ref()?;
        active
            .run
            .is_live()
            .then(|| format!("join to host {addr} requested"))
    }

    /// Aborts a run not yet ended for `reason`: the record is written marked
    /// aborted with the rows so far, and the session exits non-zero. Returns
    /// whether a run aborted; the caller then leaves the request undone.
    pub(crate) fn playback_abort(&mut self, reason: Option<String>) -> bool {
        let Some(reason) = reason else {
            return false;
        };
        let aborted = self
            .playback
            .active
            .as_mut()
            .is_some_and(|active| active.run.abort());
        if aborted {
            self.end_playback_run(Ending::Aborted(reason));
        }
        aborted
    }

    /// The level an armed run holds failed to load, for `reason`: the run
    /// aborts. One still waiting for its level waits on for the next.
    pub(crate) fn playback_level_failed(&mut self, reason: String) {
        let active = self.playback.active.as_ref();
        if active.is_some_and(|active| active.run.is_playing()) {
            self.playback_abort(Some(reason));
        }
    }

    /// `exiting`: a run that had not ended writes its record marked aborted,
    /// with its final partial window before `run_end`. A session already
    /// exiting on an error records that error as the reason and keeps it as
    /// the exit. Otherwise the person closed the window or quit mid-route:
    /// the run is aborted like any other and the session exits non-zero, so
    /// an agent reading only the exit code never takes it for a result.
    pub(crate) fn playback_closed_on_exit(&mut self) {
        let Some(active) = self.playback.active.as_mut() else {
            return;
        };
        active.run.abort();
        let ending = match &self.exit_result {
            Err(err) => Ending::Failed(format!("{err:#}")),
            Ok(()) => Ending::Aborted("window closed or quit before the route ended".to_string()),
        };
        self.end_playback_run(ending);
    }

    /// Writes the record once, marked with how the run ended, and leaves
    /// the exit to the next hook holding the event loop.
    fn end_playback_run(&mut self, ending: Ending) {
        let life_key = self.playback_life_key();
        let Some(mut active) = self.playback.active.take() else {
            return;
        };
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_frame_mark(None);
        }
        // Every ending reads its final memory snapshot here, while the level
        // is still installed and before the GPU wait, so the wait's own work
        // never lands in it. A run that wrote no row closes the span before
        // the first row instead: its load and settle peaks.
        let before_first_row = active.memory.needs_baseline();
        if before_first_row {
            // No planned frame ran to look, so a change since arming would
            // otherwise go unnamed.
            observe_life_state(&mut active, self.session.as_ref(), life_key, true);
        }
        let final_memory = (before_first_row || active.windows.has_open_rows(active.record.rows()))
            .then(|| {
                active
                    .memory
                    .read(self.renderer.as_ref(), self.session.as_ref())
            })
            .flatten();
        self.playback_finish_gpu(&mut active);
        // The final partial window and its memory window, before the record's
        // write and so before `run_end`: no window follows the run's end.
        let closed = active.windows.finish(
            active.record.rows(),
            active.args.pacing.key(),
            super::sample::cap_report(self.session.as_ref()),
        );
        match closed {
            Some(closed) => active
                .memory
                .close_window(closed, final_memory, &mut active.record),
            None if before_first_row => active
                .memory
                .close_before_first_row(final_memory, &mut active.record),
            None => {}
        }
        active
            .record
            .set_telemetry_run(postretro_telemetry::with_hub(|hub| hub.run_id().to_owned()));
        let report = active.args.report.clone();
        match &ending {
            Ending::Complete => active.record.set_complete(),
            Ending::Aborted(reason) | Ending::Failed(reason) => {
                active.record.set_aborted(reason.clone())
            }
        }
        let rows = active.record.next_frame();
        let written = active.record.write(&report);
        // The first error stays the exit: a `Failed` ending's own, or one
        // set earlier in the same iteration (a refusal, a streaming error)
        // before the stall or an abort ended the run.
        match (ending, written) {
            (Ending::Complete, Ok(())) => log::info!(
                "[Playback] camera route complete: {rows} frames recorded to {}",
                report.display(),
            ),
            (Ending::Aborted(reason), Ok(())) => {
                log::error!(
                    "[Playback] camera route aborted: {reason}; {rows} frames recorded to {}",
                    report.display(),
                );
                if self.exit_result.is_ok() {
                    self.exit_result = Err(anyhow::anyhow!("camera route aborted: {reason}"));
                }
            }
            (Ending::Failed(reason), Ok(())) => log::error!(
                "[Playback] camera route aborted: {reason}; {rows} frames recorded to {}",
                report.display(),
            ),
            (_, Err(err)) => {
                log::error!("[Playback] {err}");
                if self.exit_result.is_ok() {
                    self.exit_result = Err(anyhow::anyhow!(err));
                }
            }
        }
        self.playback.stall = None;
        self.playback.exit_pending = true;
    }

    /// A run has ended, and the frame that next can exits for it.
    pub(crate) fn playback_ended(&self) -> bool {
        self.playback.exit_pending
    }

    /// Exits the event loop once a run has ended. Returns whether it did,
    /// so a frame stops before any more work.
    pub(crate) fn playback_take_exit(&mut self, event_loop: &ActiveEventLoop) -> bool {
        if !self.playback_ended() {
            return false;
        }
        self.release_cursor_for_exit();
        event_loop.exit();
        true
    }

    /// `about_to_wait`: exits an ended run, and fails a stalled one. While
    /// the stall timeout is armed the loop wakes at its deadline, because a
    /// hidden window gets no redraw to check it from; once disarmed the
    /// default wait returns. Returns whether the session is exiting.
    pub(crate) fn playback_about_to_wait(&mut self, event_loop: &ActiveEventLoop) -> bool {
        self.playback_check_stall(Instant::now());
        if self.playback_take_exit(event_loop) {
            return true;
        }
        match self.playback.stall {
            Some(stall) => {
                event_loop.set_control_flow(ControlFlow::WaitUntil(stall.deadline()));
                self.playback.waiting_on_stall = true;
            }
            None if self.playback.waiting_on_stall => {
                event_loop.set_control_flow(ControlFlow::Wait);
                self.playback.waiting_on_stall = false;
            }
            None => {}
        }
        false
    }

    /// Fails the run when the stall timeout has passed with no world frame.
    pub(crate) fn playback_check_stall(&mut self, now: Instant) {
        let Some(stall) = self.playback.stall else {
            return;
        };
        let Some(reason) = stall.expired(now, self.playback_wait_screen()) else {
            return;
        };
        self.playback.stall = None;
        log::error!("[Playback] {reason}");
        if let Some(active) = self.playback.active.as_mut() {
            // Any phase: a run that never armed still writes its record.
            active.run.abort();
            self.end_playback_run(Ending::Aborted(reason));
        } else {
            self.exit_result = Err(anyhow::anyhow!(reason));
            self.playback.exit_pending = true;
        }
    }

    fn playback_wait_screen(&self) -> WaitScreen {
        match self.boot_state {
            BootState::Booting | BootState::Splash => WaitScreen::Splash,
            BootState::Loading if self.level_loads.held_bundle().is_some() => WaitScreen::Settling,
            BootState::Loading => WaitScreen::Loading,
            BootState::FirstLaunchHold => WaitScreen::FirstLaunchPanel,
            BootState::Frontend => WaitScreen::FrontendMenu,
            BootState::Running if self.frontend_menu_is_present() => WaitScreen::FrontendMenu,
            BootState::Running => WaitScreen::Level,
        }
    }
}

impl super::ActivePlayback {
    /// The level at `path`, baked as `bake`, is ready while the run awaits
    /// its level. A match arms the run; a mismatch answers why.
    fn match_level(&mut self, path: &str, bake: String) -> Result<(), String> {
        match route::match_level(&self.file, &bake) {
            Ok(identity) => {
                if identity == Identity::Unproven {
                    log::warn!(
                        "[Playback] level {path} has no id-51 hash; camera route {} accepted unproven",
                        self.args.poses.display(),
                    );
                }
                self.record.set_level(bake, identity);
                self.run.arm();
                Ok(())
            }
            Err(reason) => Err(format!(
                "camera route {} does not match level {path}: {reason}",
                self.args.poses.display(),
            )),
        }
    }
}

/// Logs a pawn life-state change against the last one seen. Before the first
/// row it is named in the span before the first row and on no row: it
/// happened during the install, or in the first planned frame's ticks, which run
/// before that frame's row and before the span's snapshot. After it, the
/// record names it on the next row written: this frame's, or a later one's
/// when this frame writes none.
fn observe_life_state(
    active: &mut ActivePlayback,
    session: Option<&Session>,
    life_key: Option<LifeKey>,
    before_first_row: bool,
) {
    let Some(previous) = active.life.observe(life_key) else {
        return;
    };
    let name = life_key.and_then(|key| {
        session.and_then(|session| {
            let names = &session.scripting.script_ctx.data_registry;
            names
                .borrow()
                .life_state_names
                .get(usize::from(key.life_state))
                .cloned()
        })
    });
    let from = previous.map(|key| key.life_state);
    let to = life_key.map(|key| key.life_state);
    let shown = name.as_deref().unwrap_or("unnamed");
    if before_first_row {
        log::info!(
            "[Playback] before the first row: local pawn life state {from:?} -> {to:?} ({shown})",
        );
        active
            .record
            .push_life_state_before_first_row(life_key, name, previous);
    } else {
        log::info!(
            "[Playback] row {}: local pawn life state {from:?} -> {to:?} ({shown})",
            active.record.next_frame(),
        );
        active.record.push_life_state(life_key, name, previous);
    }
}

fn describe_source(source: &LevelSource) -> String {
    match source {
        LevelSource::Catalog(id) => format!("catalog `{id}`"),
        LevelSource::Path(path) => path.display().to_string(),
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
pub(crate) mod tests;
