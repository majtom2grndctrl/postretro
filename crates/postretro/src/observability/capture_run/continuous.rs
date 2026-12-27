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
use super::video::{FrameCamera, VideoFrame, VideoTake};
use crate::capture::{publish_capture, require_whole_level};
use crate::fluid_presentation::advance_fluid_eye;
use crate::frame_eye::FrameEye;
use crate::render::FirstPersonPass;
use crate::scene_presentation::{PresentationState, PresentationWorld};

/// The run has a frame to draw and nobody to draw it from.
#[derive(Debug, Error, PartialEq)]
enum NoHeldView {
    #[error(
        "capture.mode \"continuous\" draws every tick from the player's own view, and there is no \
         local pawn after tick {completed_ticks}; use \"isolated\" with a `camera` on each capture"
    )]
    Stills { completed_ticks: u32 },
    #[error(
        "capture.video draws every frame from the player's own view, and there is no local pawn \
         at tick {tick}; give the video a `camera`"
    )]
    Video { tick: f64 },
}

/// When a frame drawn from the run's one camera shows it.
pub(super) struct DrawnTime {
    /// The player's pitch then.
    pub(super) aim_pitch: f32,
    /// Seconds since the last tick's frame.
    pub(super) elapsed: f32,
    /// [`DrawnView::between_ticks`].
    pub(super) between_ticks: bool,
    /// [`DrawnView::fresh`].
    pub(super) fresh: bool,
}

/// What a frame is drawn from, and for.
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
        let time = self.on_tick(completed_ticks, elapsed);
        let rgba = self
            .held_eye(
                time.aim_pitch,
                world,
                NoHeldView::Stills { completed_ticks },
            )
            .and_then(|eye| {
                let held = HeldView {
                    eye,
                    poses_viewmodel: true,
                    first_person: tick.first_person(),
                    read_back: tick.has_player_view(),
                };
                self.draw_held_view(held, time, presentation, world)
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

    /// Draws the state after `completed_ticks` as `video`'s frame of that tick.
    pub(super) fn record_tick(
        &mut self,
        video: &mut VideoTake,
        completed_ticks: u32,
        elapsed: f32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let frame = video.frame_on(completed_ticks);
        let time = self.on_tick(completed_ticks, elapsed);
        self.record_frame(video, frame, time, presentation, world)
    }

    fn on_tick(&self, completed_ticks: u32, elapsed: f32) -> DrawnTime {
        DrawnTime {
            aim_pitch: self.aim_pitch,
            elapsed,
            between_ticks: false,
            // The installed level has settled, as an isolated capture of it has.
            fresh: completed_ticks == 0,
        }
    }

    /// Draws `frame` from `video`'s camera, and sends it on if it is one the
    /// video holds.
    pub(super) fn record_frame(
        &mut self,
        video: &mut VideoTake,
        frame: VideoFrame,
        time: DrawnTime,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let held = match video.camera_of(frame) {
            FrameCamera::Player(first_person) => HeldView {
                eye: self.held_eye(
                    time.aim_pitch,
                    world,
                    NoHeldView::Video { tick: frame.time() },
                )?,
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
        let rgba = self.draw_held_view(held, time, presentation, world)?;
        let Some(rgba) = rgba else {
            return Ok(());
        };
        require_whole_level(&self.renderer)?;
        video.send(frame, rgba)
    }

    /// The player's own view, or `refusal` where nobody has one.
    fn held_eye(
        &self,
        aim_pitch: f32,
        world: PresentationWorld<'_>,
        refusal: NoHeldView,
    ) -> Result<FrameEye> {
        held_eye(
            &world.script_ctx.registry.borrow(),
            aim_pitch,
            self.resolution,
            refusal,
        )
        .map_err(Into::into)
    }

    fn draw_held_view(
        &mut self,
        held: HeldView,
        time: DrawnTime,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<Option<Vec<u8>>> {
        advance_fluid_eye(
            &mut presentation.fluid_eye,
            held.eye.camera.eye_position,
            time.elapsed,
            world.environment_volumes,
            world.environment_fluids,
            Some(&world.script_ctx.data_registry.borrow().fluids),
        );
        let view = DrawnView {
            eye: &held.eye,
            resolution: self.resolution,
            fog_weight: presentation.fluid_eye.fog_weight(),
            fresh: time.fresh,
            between_ticks: time.between_ticks,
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
                NoHeldView::Video { tick: 7.0 },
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
