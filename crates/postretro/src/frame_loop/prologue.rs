// The redraw's prologue: the frame's clock, then the housekeeping every boot
// state runs, up to boot dispatch.
// See: context/lib/boot_sequence.md §1 · context/lib/rendering_pipeline.md §1

use std::time::Instant;

use postretro_sim::sim::frame_timing::FrameTickResult;
use winit::event_loop::ActiveEventLoop;

use crate::startup::BootState;
use crate::{App, netcode};

/// The redraw's clock, fixed once before anything runs.
pub(super) struct RedrawClock {
    pub(super) now: Instant,
    pub(super) frame_result: FrameTickResult,
    pub(super) tick_dt: f32,
}

/// What boot dispatch leaves of the redraw.
pub(super) enum BootDispatch {
    /// The boot state ran its whole frame; the redraw ends.
    FrameDone,
    Continue {
        clock: RedrawClock,
        /// This redraw committed a level: its first Running frame.
        commit_frame: bool,
    },
}

/// Fix the frame's time scale, tick count, frame time and alpha.
pub(super) fn begin_frame_clock(app: &mut App) -> RedrawClock {
    let now = Instant::now();
    // Lead control: a client's tick rate follows the host's input-playout
    // record within ±5%; single player and the host seat stay at exactly 1.
    // A commit restarts it at 1. See: context/lib/networking.md
    // §Host input command queue (Lead control).
    let time_scale = netcode::client_time_scale(
        app.session.as_mut().and_then(|s| s.net_endpoint.as_mut()),
        false,
    );
    app.frame_timing.set_time_scale(time_scale);

    // CPU stage timing: frontend and early-returned frames never
    // commit. See: context/lib/rendering_pipeline.md §12
    app.cpu_timer.begin_frame(now);
    clock_at(app, now)
}

fn clock_at(app: &mut App, now: Instant) -> RedrawClock {
    RedrawClock {
        now,
        frame_result: app.frame_timing.begin_frame(now),
        tick_dt: app.frame_timing.tick_dt(),
    }
}

/// The clock of a redraw that committed a level, in place of the one fixed
/// before the commit ran. The commit edge re-armed the frame timing, and it is
/// read at that same instant, so nothing has elapsed: no tick, no frame time,
/// and an alpha of 0 between endpoints the install holds at one pose.
pub(super) fn commit_frame_clock(app: &mut App) -> RedrawClock {
    let committed = app.frame_timing.last_frame;
    clock_at(app, committed)
}

/// Run the housekeeping every boot state gets, then drive the boot state.
pub(super) fn run_boot_dispatch(
    app: &mut App,
    event_loop: &ActiveEventLoop,
    clock: RedrawClock,
) -> BootDispatch {
    let frame_dt = clock.frame_result.frame_dt;
    // OS preference replies land ahead of the Input stage, so a
    // player write later this frame wins over them.
    app.poll_os_preferences();
    app.poll_window_mode_readback();
    // Every boot state, Booting and Splash included: retired stages (level
    // loads, and the upload threads of suspended renderers) join here once
    // finished, never on suspend or on any other frame path.
    app.poll_stage_retirements();

    #[cfg(feature = "observe-live")]
    app.drain_observe_live_requests();

    // Seat holds measure elapsed rendered time rather than fixed
    // simulation time: Frontend and Loading keep polling a
    // host even though none runs the simulation loop. Advance exactly
    // here, once per frame, because a Splash/install frame can drain the
    // transport more than once.
    app.advance_seat_hold_clock(frame_dt);
    // Streaming's time runs on every redraw too, whatever it draws: a level's
    // install resets the level clocks, never this one.
    if let Some(session) = app.session.as_mut() {
        session.streaming.advance_clock(frame_dt);
    }
    // An ended host delivers its closing causes in every boot state.
    app.pump_closing_host_transport(std::time::Duration::from_secs_f32(frame_dt.max(0.0)));

    // Drain changed paths every frame so the watcher channel does
    // not back up even when the summary is empty. ScriptRuntime
    // checks them against the active dependency set before queuing
    // the serialized staged build.
    //
    // Guarded behind the per-boot signal "the splash logo frame has
    // presented this boot cycle" (`splash_frame >= 2`: frame 0 = black,
    // frame 1 = logo) — so reload draining never runs before the splash
    // logo paints, and a suspend→resume re-blocks it until the resumed
    // logo repaints (suspend resets `splash_frame` to 0). Past the logo
    // also guarantees the script runtime exists: the watcher starts in
    // the deferred mod init on the logo frame, and the runtime is
    // session-lifetime. See: context/lib/boot_sequence.md §1.
    if crate::startup::boot_allows_reload_drain(app.splash_frame >= 2) {
        app.drain_script_reload_requests();
    }

    app.bring_script_time_to_frame(frame_dt);

    // A load commits only here, so a Loading redraw that ends Running is its
    // level's first frame.
    let was_loading = app.boot_state == BootState::Loading;
    if !app.drive_boot_state_for_redraw(event_loop, frame_dt) {
        app.service_window_modes();
        return BootDispatch::FrameDone;
    }
    let commit_frame = was_loading && app.boot_state == BootState::Running;
    BootDispatch::Continue {
        clock: if commit_frame {
            commit_frame_clock(app)
        } else {
            clock
        },
        commit_frame,
    }
}

impl App {
    /// What a swap's commit starts in a Running frame's boot dispatch starts on
    /// that frame's clock, the one its ticks and its draw read. A loading-screen
    /// commit starts the clock over.
    pub(super) fn bring_script_time_to_frame(&self, frame_dt: f32) {
        if self.boot_state == BootState::Running
            && let Some(session) = self.session.as_ref()
        {
            let (_, script_time) = self.frame_script_clock(frame_dt);
            let ctx = &session.scripting.script_ctx;
            ctx.presentation_script_time.set(script_time);
        }
    }
}

#[cfg(test)]
#[path = "prologue_tests.rs"]
mod tests;
