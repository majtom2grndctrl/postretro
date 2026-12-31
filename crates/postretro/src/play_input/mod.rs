// `--play-input`: a scripted input timeline drives the player of a windowed run,
// and the log says where they are.
// See: context/lib/development_guide.md §6.4

mod file;
mod record;

use std::path::PathBuf;

use postretro_entities::{EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;
use winit::event::WindowEvent;

use crate::scripted_input::{CommandTick, HeldTriggers};
use crate::startup::LoopExit;
use crate::startup::camera_route_flags::{CAMERA_ROUTE_FLAG, names_camera_route};
use crate::startup::cli_flags::{PLAY_INPUT_FLAG, PLAY_INPUT_REPORT_FLAG};
use crate::startup::session::{play_input_arg, play_input_report_arg};
use crate::{App, followed_player_pawn};
use file::Timeline;
use record::FrameRecord;

/// Ticks between two lines that say where the player is: a second.
const REPORT_TICKS: u64 = 60;

/// The launch's timeline. Without the flag it is empty, and every hook is one
/// `Option` check.
#[derive(Default)]
pub(crate) struct PlayInput {
    run: Option<Box<TimelineRun>>,
    /// The timeline ended and asks the engine to exit.
    exit_pending: bool,
    /// `--play-input-report`: a line for every frame, until the timeline ends.
    record: Option<FrameRecord>,
}

struct TimelineRun {
    file: PathBuf,
    timeline: Timeline,
    triggers: HeldTriggers,
    /// The first level is in play: the timeline plays, and the player's own
    /// input does nothing.
    started: bool,
    /// Ticks played, in every level and pass so far.
    played: u64,
}

impl TimelineRun {
    fn new(file: PathBuf, timeline: Timeline) -> Self {
        Self {
            file,
            timeline,
            triggers: HeldTriggers::default(),
            started: false,
            played: 0,
        }
    }

    /// What the timeline asks of the tick about to run. `None` before its first
    /// tick and after its last.
    fn next_tick(&mut self) -> Option<CommandTick> {
        if !self.started || self.is_over() {
            return None;
        }
        let pass_ticks = u64::from(self.timeline.ticks);
        let tick = u32::try_from(self.played % pass_ticks).expect("a pass counts in u32");
        self.played += 1;
        let commands = &self.timeline.commands;
        Some(CommandTick::at(commands, tick, &mut self.triggers))
    }

    fn is_over(&self) -> bool {
        self.played == self.timeline.total_ticks()
    }
}

impl PlayInput {
    /// Reads the flag and its file. A bad one stops the launch: it prints the
    /// reason and exits 1, before any window.
    pub(crate) fn from_args_or_exit(args: &[String]) -> Self {
        Self::from_args(args).unwrap_or_else(|err| {
            eprintln!("[Play] {err}");
            crate::telemetry::end_run_before_exit(1, &err);
            std::process::exit(1);
        })
    }

    fn from_args(args: &[String]) -> Result<Self, String> {
        let report = play_input_report_arg(args)
            .map(|file| file.ok_or_else(|| format!("{PLAY_INPUT_REPORT_FLAG} needs a file")))
            .transpose()?;
        let Some(file) = play_input_arg(args) else {
            return match report {
                Some(_) => Err(format!("{PLAY_INPUT_REPORT_FLAG} needs {PLAY_INPUT_FLAG}")),
                None => Ok(Self::default()),
            };
        };
        let file = PathBuf::from(file.ok_or_else(|| format!("{PLAY_INPUT_FLAG} needs a file"))?);
        if names_camera_route(args) {
            return Err(format!(
                "{PLAY_INPUT_FLAG} and {CAMERA_ROUTE_FLAG} cannot run together: a route holds the player still"
            ));
        }
        let timeline = Timeline::load(&file)?;
        // Made now, before any window, so no run plays to its end to find it
        // cannot write.
        let record = report.map(|report| FrameRecord::at(report.as_ref()));
        let record = record.transpose()?;
        log::info!(
            "[Play] input timeline {}: {} commands, {} pass(es) of {} ticks, from the first level's first tick",
            file.display(),
            timeline.commands.len(),
            timeline.repeat,
            timeline.ticks,
        );
        Ok(Self {
            run: Some(Box::new(TimelineRun::new(file, timeline))),
            exit_pending: false,
            record,
        })
    }

    /// The timeline ended and left the window open.
    fn is_done(&self) -> bool {
        self.run.is_none() && !self.exit_pending
    }

    /// The timeline plays the player, whose own input does nothing until it
    /// ends, or until the engine exits.
    pub(crate) fn holds_input(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.started)
    }

    /// `event` is the player's own input, or a change of focus, which would
    /// lift what the timeline holds down.
    pub(crate) fn ignores(&self, event: &WindowEvent) -> bool {
        self.holds_input()
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::ModifiersChanged(_)
                    | WindowEvent::Ime(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::Touch(_)
                    | WindowEvent::Focused(_)
            )
    }
}

impl App {
    /// A Running frame is about to read its input. On the first with a level in
    /// play, not the frontend's backdrop, the timeline takes the player over:
    /// what they hold down is let go of, and the cursor is theirs again.
    pub(crate) fn play_input_begin_frame(&mut self) {
        if self.play_input.holds_input() || self.frontend_menu_is_present() {
            return;
        }
        let level = self.running_level_identity();
        let Some(run) = self.play_input.run.as_mut() else {
            return;
        };
        run.started = true;
        log::info!(
            "[Play] input timeline {} starts in {level}",
            run.file.display()
        );
        self.release_cursor_for_exit();
        self.let_go_of_all_input();
        self.start_frame_record();
    }

    /// Whoever held the input holds nothing down any more.
    fn let_go_of_all_input(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.input_system.clear_all();
        self.client_weapon.suspend(
            &session.scripting.script_ctx.registry.borrow(),
            &mut session.gameplay_input_latch.activation,
        );
        session.gameplay_input_latch.clear();
    }

    /// The timeline's next tick, its aim already the camera's. As in play, an
    /// aim is lost while the player's life state forbids looking.
    pub(crate) fn play_input_next_tick(
        &mut self,
        registry: &EntityRegistry,
    ) -> Option<CommandTick> {
        let tick = self.play_input.run.as_mut()?.next_tick()?;
        if let Some(aim) = &tick.aim
            && crate::life_state_eye::look_allowed(registry)
        {
            self.camera.yaw = aim.yaw_deg.to_radians();
            self.camera.pitch = aim.pitch_deg.to_radians();
        }
        Some(tick)
    }

    /// A tick has run. Once a second the log says where it left the player; after
    /// the last, that the timeline ended.
    pub(crate) fn play_input_tick_ran(&mut self, registry: &EntityRegistry) {
        if let Some(record) = self.play_input.record.as_mut() {
            record.tick_ran();
        }
        let Some(run) = self.play_input.run.as_ref() else {
            return;
        };
        if !run.started || self.play_input.exit_pending {
            return;
        }
        let over = run.is_over();
        // The tick that ran, counted from 0 as the file counts them.
        let tick = run.played - 1;
        if over || tick.is_multiple_of(REPORT_TICKS) {
            log::info!(
                "[Play] tick {tick}, pass {} of {}: {}",
                tick / u64::from(run.timeline.ticks) + 1,
                run.timeline.repeat,
                self.where_the_player_is(registry),
            );
        }
        if over {
            self.end_input_timeline();
        }
    }

    fn where_the_player_is(&self, registry: &EntityRegistry) -> String {
        let level = self.running_level_identity();
        let yaw = self.camera.yaw.to_degrees().rem_euclid(360.0);
        let body = followed_player_pawn(registry).and_then(|pawn| {
            let transform = registry.get_component::<Transform>(pawn).ok()?;
            let movement = registry.get_component::<PlayerMovementComponent>(pawn);
            let capsule = &movement.ok()?.capsule;
            Some((transform.position, capsule.half_height + capsule.radius))
        });
        match body {
            Some((at, above_feet)) => format!(
                "{level}, feet ({:.2}, {:.2}, {:.2}), yaw {yaw:.1}",
                at.x,
                at.y - above_feet,
                at.z,
            ),
            None => format!("{level}, no player"),
        }
    }

    fn end_input_timeline(&mut self) {
        let Some(run) = self.play_input.run.as_ref() else {
            return;
        };
        let hold = run.timeline.hold;
        log::info!(
            "[Play] input timeline {} ended after {} ticks; {}",
            run.file.display(),
            run.played,
            if hold {
                "the window stays open"
            } else {
                "the engine exits"
            },
        );
        self.play_input.exit_pending = !hold;
        if hold {
            self.play_input.run = None;
            self.let_go_of_all_input();
            let focused = self.window_state.as_ref();
            if focused.is_some_and(|state| state.window.has_focus()) {
                self.reapply_focus();
            }
        }
    }

    /// Exits the event loop once the timeline has ended. Returns whether it did.
    pub(crate) fn play_input_take_exit(&mut self, event_loop: &impl LoopExit) -> bool {
        if self.play_input.exit_pending {
            event_loop.exit();
        }
        self.play_input.exit_pending
    }

    /// The engine is exiting. A timeline cut short fails the run, so an agent
    /// that reads only the exit code never takes it for a whole one. So does a
    /// frame record that misses a frame.
    pub(crate) fn play_input_session_exits(&mut self) {
        let recorded = self.finish_frame_record();
        self.fail_a_timeline_cut_short();
        if let Err(reason) = recorded {
            log::error!("[Play] {reason}");
            if self.exit_result.is_ok() {
                self.exit_result = Err(anyhow::anyhow!(reason));
            }
        }
    }

    fn fail_a_timeline_cut_short(&mut self) {
        let Some(run) = self.play_input.run.as_ref() else {
            return;
        };
        if run.is_over() || self.exit_result.is_err() {
            return;
        }
        let reason = format!(
            "input timeline {} cut short: {} of {} ticks played",
            run.file.display(),
            run.played,
            run.timeline.total_ticks(),
        );
        log::error!("[Play] {reason}");
        self.exit_result = Err(anyhow::anyhow!(reason));
    }
}

#[cfg(test)]
pub(crate) use record::tests as frame_record_tests;
#[cfg(test)]
pub(crate) mod tests;
