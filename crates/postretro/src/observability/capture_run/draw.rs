// One capture: its view, that view's residency, the scene collected from it,
// and the PNG.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};
use glam::Vec3;
use postretro_level_loader::LevelWorld;
use postretro_stage_timing::TimingGate;
use postretro_visibility::VisibleCells;

use super::CaptureRun;
use super::advance::TICK_END;
use super::not_wired::NotWired;
use super::section::{CaptureFrame, CapturePose};
use crate::camera::RenderCamera;
use crate::capture::{
    CaptureFrameInputs, CaptureView, capture_camera, render_readback, write_capture_png,
};
use crate::fluid_presentation::{FluidEye, advance_fluid_eye};
use crate::frame_eye::FrameEye;
use crate::render::FirstPersonPass;
use crate::render_preparation::VisibleRenderPreparation;
use crate::scene_presentation::{
    CollectInputs, FrameView, PresentationState, PresentationWorld, collect, prepare_view,
};

impl CaptureRun {
    /// Draws every capture of the state after `completed_ticks`. The first
    /// that fails ends the run; the PNGs before it stay.
    pub(super) fn draw_captures_at(
        &mut self,
        completed_ticks: u32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        while let Some(frame) = self
            .frames
            .get(self.next_frame)
            .filter(|frame| frame.tick == completed_ticks)
            .cloned()
        {
            let index = self.next_frame;
            self.draw(index, &frame, presentation, world)
                .with_context(|| {
                    format!(
                        "capture.frames[{index}] at tick {completed_ticks} to `{}` failed",
                        frame.output.display()
                    )
                })?;
            self.next_frame += 1;
        }
        Ok(())
    }

    fn draw(
        &mut self,
        index: usize,
        frame: &CaptureFrame,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let level = world
            .level
            .context("a capture run has its level installed")?;
        let [width, height] = frame.resolution;
        let eye = capture_eye(index, frame)?;
        self.renderer.record_surface_size(width, height);
        self.renderer.commit_extents();
        let visible = prepare_view(
            presentation,
            Some(&mut self.renderer),
            world.script_ctx,
            world.level,
            &eye.camera,
            false,
            TimingGate::OFF,
        );
        self.settle_view(level, &eye.camera, &visible, presentation)?;
        // Isolated: the frame that follows owes nothing to any drawn before.
        self.renderer.drop_view_history();
        let fog_weight = settled_fog_weight(eye.camera.eye_position, world);
        self.renderer.set_fluid_fog_weight(fog_weight);

        let inputs = CollectInputs {
            view: FrameView {
                eye: &eye,
                visible: &visible,
            },
            alpha: TICK_END,
            // No net endpoint, so no replicated timing to present against.
            presentation_tick: 0.0,
            viewmodel_aspect: width as f32 / height as f32,
        };
        collect(
            presentation,
            &mut self.renderer,
            world,
            inputs,
            &self.cpu,
            // The view's streamed resources are resident already.
            |_, _| Ok(()),
            |_, _, _| None,
        )?;
        let particle_collections: Vec<(&str, &[u8])> =
            presentation.particle_render.iter_collections().collect();
        let rgba = render_readback(
            &mut self.renderer,
            self.residency.sh.as_mut(),
            capture_view(&eye.camera, &visible, presentation),
            CaptureFrameInputs {
                particle_collections: &particle_collections,
                time_seconds: presentation.script_time as f32,
                ..CaptureFrameInputs::default()
            },
            FirstPersonPass::Omit,
        )?;
        write_capture_png(&frame.output, &rgba, width, height)?;
        if let VisibleCells::Culled(cells) = visible.visible_cells {
            presentation.portal_walk_scratch.recycle_cells(cells);
        }
        Ok(())
    }

    /// Makes `visible`'s streamed resources resident. The renderer keeps the
    /// mirror view it was last handed, and the preload's own frames read it, so
    /// this view's goes over first.
    fn settle_view(
        &mut self,
        level: &LevelWorld,
        camera: &RenderCamera,
        visible: &VisibleRenderPreparation,
        presentation: &PresentationState,
    ) -> Result<()> {
        let planar = &presentation.planar_render;
        self.renderer
            .set_planar_reflection_view(planar.camera(), planar.visible());
        self.residency.preload(
            level,
            &mut self.renderer,
            capture_view(camera, visible, presentation),
            presentation.script_time as f32,
        )
    }
}

fn capture_view<'a>(
    camera: &RenderCamera,
    visible: &'a VisibleRenderPreparation,
    presentation: &'a PresentationState,
) -> CaptureView<'a> {
    CaptureView {
        visible,
        planar: &presentation.planar_render,
        mover_sample_regions: presentation.kinematic_mover_render.sh_sample_regions(),
        view_proj: camera.view_projection,
        eye: camera.eye_position,
    }
}

/// The eye a capture looks from. An authored pose carries no view feel.
fn capture_eye(index: usize, frame: &CaptureFrame) -> Result<FrameEye, NotWired> {
    let CapturePose::Override(pose) = &frame.pose else {
        return Err(NotWired::PlayerView { index });
    };
    let [width, height] = frame.resolution;
    Ok(FrameEye {
        camera: capture_camera(pose, width, height),
        camera_right: crate::camera_right_for_yaw(pose.yaw_deg.to_radians()),
        eye_offset: Vec3::ZERO,
        roll: 0.0,
        yaw_offset: 0.0,
        pitch_offset: 0.0,
    })
}

/// The fluid depth-fog weight of an eye that was always at `eye`.
fn settled_fog_weight(eye: Vec3, world: PresentationWorld<'_>) -> f32 {
    let mut fluid_eye = FluidEye::default();
    advance_fluid_eye(
        &mut fluid_eye,
        eye,
        0.0,
        world.environment_volumes,
        world.environment_fluids,
        Some(&world.script_ctx.data_registry.borrow().fluids),
    );
    fluid_eye.fog_weight()
}
