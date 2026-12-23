//! The Settling boot state: an installed level held behind the loading tree
//! until every streamed resource its first frame draws is resident, or a
//! timeout releases it.
//! See: context/lib/boot_sequence.md §1

use std::time::Instant;

use winit::event_loop::ActiveEventLoop;

use crate::App;
use crate::startup::BootState;
use crate::startup::settle_hold::SettleState;

impl App {
    /// Install's last step: hold the level behind the loading tree. The
    /// loading screen stays active, so its tree and bar keep drawing.
    pub(crate) fn enter_settling(&mut self, now: Instant) {
        self.boot_state = BootState::Settling;
        self.settle = Some(SettleState::new(now));
    }

    /// One Settling redraw. A release decided on the previous frame reveals
    /// now, and this redraw runs as the first Running frame (returns true).
    /// Otherwise: a world-less transport poll, a staged-reload poll (Settling
    /// counts as installed), then the held level's streaming step from the
    /// presented pose, the settle check, the bar, and the loading tree over a
    /// compose-only frame. No tick, no system-command drain, no world present.
    pub(crate) fn run_settling_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        frame_dt: f32,
    ) -> bool {
        if self.reveal_if_released() {
            return true;
        }
        let _ = self.poll_world_less_transport(frame_dt);
        self.poll_staged_manifest_results();
        if self.boot_state != BootState::Settling {
            return false;
        }
        self.suspend_held_level_input();

        let frame_start = Instant::now();
        // The held view projects at the extent the reveal frame will commit,
        // not the camera's default aspect left by an unload.
        self.commit_render_extents();
        let view = self.presented_pose().held_view(self.camera.aspect());
        // A camera route holds its first pose instead, at its own FOV; a
        // route that does not match the level stops the run here, before any
        // world frame.
        #[cfg(feature = "dev-tools")]
        let Some(view) = self.playback_settling_view(event_loop, view) else {
            return false;
        };
        let held = match self.prepare_held_level_frame(view) {
            Ok(held) => held,
            Err(err) => {
                log::error!("[Loader] level streaming failed while settling: {err:#}");
                self.exit_result = Err(err);
                event_loop.exit();
                return false;
            }
        };
        let (report, set) = self.settle_answer();
        // A load or unload request that arrived in this frame's transport
        // poll wins: no release is decided for a level about to unload.
        if self.level_requests.is_empty() {
            self.observe_settle_frame(held.as_ref(), report, set);
            self.advance_settle(report, frame_start);
        }

        self.advance_loading_screen(frame_dt);
        self.sync_glyph_art();
        self.poll_loading_images();
        // Without a registered loading tree the held frame still composes, over
        // an empty UI on the splash color, so the settle advances.
        let snapshot = self.loading_screen_snapshot().unwrap_or_default();
        let painted = held.is_some_and(|held| {
            self.present_held_level_frame(
                event_loop,
                frame_start,
                snapshot,
                crate::render::SPLASH_CLEAR_COLOR,
                held,
            )
        });
        if !painted {
            let _ = self.paint_splash(event_loop);
        }
        if self
            .settle
            .as_ref()
            .is_some_and(|settle| settle.release.is_some())
        {
            // The sim owes nothing for the held stretch: the reveal frame
            // ticks only for the time since this frame.
            self.frame_timing.rearm(Instant::now());
        }
        self.request_redraw();
        false
    }

    /// Nothing the player does while the level is hidden acts on it: mouse
    /// look and gameplay presses lift without a pulse, as on the frontend.
    /// The pad's levels are recorded first, as the frontend does, so a pad
    /// input held through the hold stays inert after reveal instead of
    /// pressing fresh; the frame's pad presses and nav intents are dropped
    /// with it.
    pub(super) fn suspend_held_level_input(&mut self) {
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
#[path = "settling_planar_tests.rs"]
mod planar_tests;

#[cfg(test)]
#[path = "settling_probe_tests.rs"]
mod probe_tests;

#[cfg(test)]
#[path = "settling_tests.rs"]
mod tests;
