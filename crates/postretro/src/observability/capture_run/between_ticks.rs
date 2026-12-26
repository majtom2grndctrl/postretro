// The frames of a slow span that show moments between two ticks, drawn once the
// later tick has run and before its own frame.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};
use postretro_ai::AiWeaponControllers;

use super::CaptureRun;
use super::advance::{WeaponStep, glow_inputs, step_weapon};
use super::continuous::DrawnTime;
use super::settle::SimulatedTick;
use super::video::{VideoFrame, VideoTake};
use crate::followed_player_pawn;
use crate::model_glow::FrameShots;
use crate::scene_presentation::{
    KeptTick, NextTick, PresentationState, PresentationWorld, StepSpan, end_collection,
    finish_presentation,
};

/// A tick kept to draw moments after, once the next has run.
pub(super) struct SlowTick {
    kept: KeptTick,
    aim_pitch: f32,
}

impl CaptureRun {
    /// Keeps the tick just drawn, `completed_ticks` into the run, if the video
    /// slows the next.
    pub(super) fn keep_for_slow_tick(
        &mut self,
        completed_ticks: u32,
        presentation: &PresentationState,
        world: PresentationWorld<'_>,
        npc_weapons: &AiWeaponControllers,
    ) {
        let slows = |video: &VideoTake| video.frames_before(completed_ticks + 1).next().is_some();
        self.slow_tick = self.video.as_ref().is_some_and(slows).then(|| SlowTick {
            kept: KeptTick::keep(presentation, world.script_ctx, npc_weapons),
            aim_pitch: self.aim_pitch,
        });
    }

    /// Draws every frame the video shows between the tick before `simulated` and
    /// its end. The live state is only told that the renderer has taken other
    /// uploads since its own.
    pub(super) fn draw_between_ticks(
        &mut self,
        simulated: SimulatedTick<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let Some(slow) = self.slow_tick.take() else {
            return Ok(());
        };
        let mut video = self
            .video
            .take()
            .expect("only a video keeps a tick to slow the next");
        let next = NextTick {
            script_ctx: world.script_ctx,
            dt: simulated.dt,
            script_time: presentation.script_time,
            anim_time: presentation.anim_time,
            contacts: simulated.projectile_contacts,
        };
        let completed_ticks = simulated.tick + 1;
        for frame in video.frames_before(completed_ticks).collect::<Vec<_>>() {
            self.draw_moment(&slow, next, frame, &mut video, world)
                .with_context(|| format!("capture.video failed at tick {}", frame.time()))?;
        }
        self.video = Some(video);
        presentation.resend_uploads();
        Ok(())
    }

    fn draw_moment(
        &mut self,
        slow: &SlowTick,
        next: NextTick<'_>,
        frame: VideoFrame,
        video: &mut VideoTake,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let fraction = frame.fraction();
        let elapsed = (f64::from(next.dt) * fraction) as f32;
        let mut moment = slow.kept.moment(next, fraction);
        let (state, world) = moment.lend(world);
        step_weapon(
            WeaponStep::between_ticks(elapsed, fraction as f32),
            state,
            world.script_ctx,
            world.hit_zone_store,
        );
        let glow = glow_inputs(slow.kept.npc_weapons(), FrameShots::default());
        self.advance_presentation(StepSpan::Part, elapsed, glow, state, world);
        self.or_raised(Ok(()))?;
        self.record_frame(
            video,
            frame,
            DrawnTime {
                aim_pitch: self.pitch_part_way(slow, next, fraction as f32),
                elapsed,
                between_ticks: true,
                fresh: false,
            },
            state,
            world,
        )?;
        end_collection(state);
        finish_presentation(state, true);
        Ok(())
    }

    /// The player's pitch `fraction` of the way to the last aim. A cut takes
    /// their whole view with it.
    fn pitch_part_way(&self, slow: &SlowTick, next: NextTick<'_>, fraction: f32) -> f32 {
        let pawn = followed_player_pawn(&next.script_ctx.registry.borrow());
        if pawn.is_some_and(|pawn| slow.kept.goes_on(next, pawn)) {
            slow.aim_pitch + (self.aim_pitch - slow.aim_pitch) * fraction
        } else {
            slow.aim_pitch
        }
    }
}
