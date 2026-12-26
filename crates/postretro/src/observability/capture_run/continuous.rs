// A continuous run's tick: the frame every tick draws from the run's one camera,
// the player's own view or a video's, then an extra frame for each capture that
// names a camera.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};
use postretro_entities::EntityRegistry;
use thiserror::Error;

use super::CaptureRun;
use super::draw::DrawnView;
use super::eye::{placed_eye, player_eye};
use super::list::HeldTick;
use super::video::{FrameCamera, VideoTake};
use crate::capture::{publish_capture, require_whole_level};
use crate::fluid_presentation::advance_fluid_eye;
use crate::frame_eye::FrameEye;
use crate::render::FirstPersonPass;
use crate::scene_presentation::{PresentationState, PresentationWorld};

/// The run has a frame to draw and nobody to draw it from.
#[derive(Debug, Error, PartialEq, Eq)]
enum NoHeldView {
    #[error(
        "capture.mode \"continuous\" draws every tick from the player's own view, and there is no \
         local pawn after tick {completed_ticks}; use \"isolated\" with a `camera` on each capture"
    )]
    Stills { completed_ticks: u32 },
    #[error(
        "capture.video draws every tick from the player's own view, and there is no local pawn \
         after tick {completed_ticks}; give the video a `camera`"
    )]
    Video { completed_ticks: u32 },
}

/// What a tick's own frame is drawn from, and for.
struct HeldView {
    eye: FrameEye,
    /// Whether to pose the weapon, shown or not. One answer holds for the whole
    /// run, so its history never depends on which ticks a capture asks for.
    poses_viewmodel: bool,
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
        let rgba = self
            .held_eye(world, NoHeldView::Stills { completed_ticks })
            .and_then(|eye| {
                let held = HeldView {
                    eye,
                    poses_viewmodel: true,
                    first_person: tick.first_person(),
                    read_back: tick.has_player_view(),
                };
                self.draw_held_view(held, completed_ticks, elapsed, presentation, world)
            })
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

    /// Draws the state after `completed_ticks` from `video`'s camera, and sends
    /// the frame to it if it is one the video holds.
    pub(super) fn record_tick(
        &mut self,
        video: &mut VideoTake,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let frame = video.frame_on(completed_ticks);
        let held = match video.camera_of(frame) {
            FrameCamera::Player(first_person) => HeldView {
                eye: self.held_eye(world, NoHeldView::Video { completed_ticks })?,
                poses_viewmodel: true,
                first_person,
                read_back: frame.recorded,
            },
            // The weapon stands before the eye it is posed from, and nobody
            // holds one here.
            FrameCamera::Placed(pose) => HeldView {
                eye: placed_eye(&pose, self.resolution),
                poses_viewmodel: false,
                first_person: FirstPersonPass::Omit,
                read_back: frame.recorded,
            },
        };
        let rgba = self.draw_held_view(held, completed_ticks, elapsed, presentation, world)?;
        let Some(rgba) = rgba else {
            return Ok(());
        };
        require_whole_level(&self.renderer)?;
        video.send(frame, rgba)
    }

    /// The player's own view, or `refusal` where nobody has one.
    fn held_eye(&self, world: PresentationWorld<'_>, refusal: NoHeldView) -> Result<FrameEye> {
        held_eye(
            &world.script_ctx.registry.borrow(),
            self.aim_pitch,
            self.resolution,
            refusal,
        )
        .map_err(Into::into)
    }

    fn draw_held_view(
        &mut self,
        held: HeldView,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<Option<Vec<u8>>> {
        advance_fluid_eye(
            &mut presentation.fluid_eye,
            held.eye.camera.eye_position,
            elapsed,
            world.environment_volumes,
            world.environment_fluids,
            Some(&world.script_ctx.data_registry.borrow().fluids),
        );
        let view = DrawnView {
            eye: &held.eye,
            resolution: self.resolution,
            fog_weight: presentation.fluid_eye.fog_weight(),
            // The installed level has settled, as an isolated capture of it has.
            fresh: completed_ticks == 0,
            poses_viewmodel: held.poses_viewmodel,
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
    refusal: NoHeldView,
) -> Result<FrameEye, NoHeldView> {
    player_eye(registry, aim_pitch, resolution).map_err(|_| refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_tick_without_a_local_pawn_fails_naming_what_wants_one() {
        for (refusal, named) in [
            (
                NoHeldView::Stills { completed_ticks: 7 },
                ["capture.mode", "\"continuous\""],
            ),
            (
                NoHeldView::Video { completed_ticks: 7 },
                ["capture.video", "`camera`"],
            ),
        ] {
            let message = held_eye(&EntityRegistry::new(), 0.0, [64, 48], refusal)
                .err()
                .expect("nobody holds a view")
                .to_string();
            for named in named.into_iter().chain(["local pawn", "tick 7"]) {
                assert!(message.contains(named), "{message}");
            }
        }
    }
}
