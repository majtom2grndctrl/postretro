// A continuous run's tick: the frame every tick draws from the player's own
// view, then an extra frame for each capture that names a camera.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};
use postretro_entities::EntityRegistry;
use thiserror::Error;

use super::CaptureRun;
use super::draw::DrawnView;
use super::eye::player_eye;
use super::list::HeldTick;
use super::video::VideoTake;
use crate::capture::{publish_capture, require_whole_level};
use crate::fluid_presentation::advance_fluid_eye;
use crate::frame_eye::FrameEye;
use crate::render::FirstPersonPass;
use crate::scene_presentation::{PresentationState, PresentationWorld};

/// The run has a frame to draw and nobody to draw it from.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "capture.mode \"continuous\" draws every tick from the player's own view, and there is no \
     local pawn after tick {completed_ticks}; use \"isolated\" with a `camera` on each capture"
)]
struct NoHeldView {
    completed_ticks: u32,
}

/// What a tick's own frame is drawn for.
struct HeldView {
    first_person: FirstPersonPass,
    read_back: bool,
}

impl CaptureRun {
    /// Draws the state after `completed_ticks`, `elapsed` seconds after the
    /// last. The player's own frame goes first, so no override of this tick
    /// shows in it; later ticks draw over the history both leave.
    pub(super) fn draw_continuous(
        &mut self,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let tick = HeldTick::new(self.captures.take_due(completed_ticks));
        let held = HeldView {
            first_person: tick.first_person(),
            read_back: tick.has_player_view(),
        };
        let rgba = self
            .draw_held_view(held, completed_ticks, elapsed, presentation, world)
            .with_context(|| tick.failure(completed_ticks))?;
        if let Some(rgba) = rgba {
            let [width, height] = self.resolution;
            tick.write_player_views(|output| {
                publish_capture(output, &rgba, [width, height], &self.renderer)
            })?;
        }
        for due in &tick.overrides {
            self.draw_capture(due, false, presentation, world)
                .with_context(|| due.failure())?;
        }
        Ok(())
    }

    /// Draws the state after `completed_ticks` and sends it to `video`.
    pub(super) fn record_tick(
        &mut self,
        video: &mut VideoTake,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let held = HeldView {
            first_person: video.first_person(),
            read_back: true,
        };
        let rgba = self
            .draw_held_view(held, completed_ticks, elapsed, presentation, world)?
            .context("a recorded frame is read back")?;
        require_whole_level(&self.renderer)?;
        video.send(&rgba)
    }

    fn draw_held_view(
        &mut self,
        held: HeldView,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<Option<Vec<u8>>> {
        let eye = held_eye(
            &world.script_ctx.registry.borrow(),
            self.aim_pitch,
            self.resolution,
            completed_ticks,
        )?;
        advance_fluid_eye(
            &mut presentation.fluid_eye,
            eye.camera.eye_position,
            elapsed,
            world.environment_volumes,
            world.environment_fluids,
            Some(&world.script_ctx.data_registry.borrow().fluids),
        );
        let view = DrawnView {
            eye: &eye,
            resolution: self.resolution,
            fog_weight: presentation.fluid_eye.fog_weight(),
            // The installed level has settled, as an isolated capture of it has.
            fresh: completed_ticks == 0,
            // Every tick poses the weapon, so its history never depends on
            // which ticks a capture asks for.
            poses_viewmodel: true,
            first_person: held.first_person,
            read_back: held.read_back,
        };
        self.draw_view(view, presentation, world)
    }
}

fn held_eye(
    registry: &EntityRegistry,
    aim_pitch: f32,
    resolution: [u32; 2],
    completed_ticks: u32,
) -> Result<FrameEye, NoHeldView> {
    player_eye(registry, aim_pitch, resolution).map_err(|_| NoHeldView { completed_ticks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_tick_without_a_local_pawn_fails_naming_the_mode() {
        let error = held_eye(&EntityRegistry::new(), 0.0, [64, 48], 7)
            .err()
            .expect("nobody holds a view");
        assert_eq!(error, NoHeldView { completed_ticks: 7 });
        let message = error.to_string();
        for named in ["capture.mode", "\"continuous\"", "local pawn", "tick 7"] {
            assert!(message.contains(named), "{message}");
        }
    }
}
