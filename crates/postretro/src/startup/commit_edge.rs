//! The commit edge: what turns a level its commit just installed into the
//! Running level, on the frame that first draws it.
//! See: context/lib/boot_sequence.md §1 (Commit edge)

use std::time::Instant;

use crate::startup::BootState;
use crate::startup::presented_pose::PresentedPose;
use crate::startup::settle_hold::SettleHold;
use crate::{App, netcode};

impl App {
    /// The redraw after a settle was decided, past its request drain: commit.
    /// This redraw goes on as the level's first Running frame.
    pub(super) fn commit_settled_load(&mut self) {
        self.level_timings.record("settle_hold");
        self.commit_held_bundle();
    }

    /// The commit placed the camera: warn once when it presents another pose
    /// than `settled`, the one the held frames streamed toward. Its own answer
    /// stands, and what it draws past the settle set shows the miss fallback.
    pub(super) fn check_presented_pose(&self, settled: Option<PresentedPose>) {
        let presented = self.presented_pose();
        let Some(settled) = settled.filter(|settled| presented.differs_from(*settled)) else {
            return;
        };
        log::warn!(
            "[Loader] the level settled toward {settled}, but its commit presents {presented}"
        );
    }

    /// The level `hold` settled is installed: it is the Running level from
    /// here, a timed-out one alike.
    ///
    /// The fixed-tick clock restarts at `now`, past everything the commit
    /// spent, so this frame ticks nothing and the next only for the time since.
    pub(super) fn enter_running(&mut self, hold: SettleHold, now: Instant) {
        // Input that arrived since the last held frame turns nothing the
        // settled pose presents and reaches no tick.
        self.suspend_held_level_input();
        let (report, _) = self.settle_answer(
            self.renderer
                .as_ref()
                .and_then(|renderer| renderer.active_level_set()),
        );
        let (timed_out, summary) = hold.end(report, now);
        self.settle_summary = Some(summary);
        // A camera route's record names how its level settled.
        #[cfg(feature = "dev-tools")]
        self.playback_level_settled(timed_out);
        #[cfg(not(feature = "dev-tools"))]
        let _ = timed_out;
        self.end_loading_screen();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_splash();
            renderer.start_next_promotions_whole();
        }
        // The commit frame never counts, and no CPU timing surface may show a
        // window from before it.
        self.cpu_timer.level_changed();
        self.publish_net_reveal();
        // This frame presents the pose the commit resolved: a spawn-pose hint
        // its Control drain brings moves the stand-in on the next frame.
        self.hold_spawn_pose_hint_through_commit_frame();
        let time_scale = netcode::client_time_scale(
            self.session
                .as_mut()
                .and_then(|session| session.net_endpoint.as_mut()),
            true,
        );
        self.frame_timing.set_time_scale(time_scale);
        self.frame_timing.rearm(now);
        self.boot_state = BootState::Running;
        // Line C closes when this level first presents, so its
        // `first_level_frame` holds the GPU work the player sees.
        self.pending_level_log = true;
    }

    /// Nothing the player does while the level is hidden acts on it: mouse
    /// look and gameplay presses lift without a pulse, as on the frontend.
    /// The pad's levels are recorded first, as the frontend does, so a pad
    /// input held through the hold stays inert after it instead of pressing
    /// fresh; the frame's pad presses and nav intents are dropped with it.
    fn suspend_held_level_input(&mut self) {
        let App {
            session,
            nav_stick_tracker,
            ..
        } = self;
        let Some(session) = session.as_mut() else {
            return;
        };
        let context = session.ui_nav_context();
        if let Some(gamepad) = session.gamepad_system.as_mut() {
            let _ = gamepad.update(
                &mut session.input_system,
                nav_stick_tracker,
                session.bindings.ui_nav(),
                context,
            );
        }
        session.input_system.suspend_gameplay();
    }
}

#[cfg(test)]
#[path = "commit_edge_tests.rs"]
mod tests;
