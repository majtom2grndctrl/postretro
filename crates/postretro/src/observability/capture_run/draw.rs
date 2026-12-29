// Drawing one view: its residency, the scene collected from it and the frame,
// and the PNG of a capture that has the frame to itself.
// See: context/lib/rendering_pipeline.md §7.8

use anyhow::{Context, Result};
use glam::Vec3;
use postretro_stage_timing::TimingGate;
use postretro_visibility::VisibleCells;

use super::CaptureRun;
use super::advance::{PRESENTATION_TICK, TICK_END};
use super::eye::capture_eye;
use super::list::DueCapture;
use crate::camera::RenderCamera;
use crate::capture::{
    CaptureFrameInputs, CaptureView, publish_capture, read_back_frame, submit_frame,
};
use crate::fluid_presentation::{FluidEye, advance_fluid_eye};
use crate::frame_eye::FrameEye;
use crate::render::{FirstPersonPass, FrameScene, SpriteCollectionDraw};
use crate::render_preparation::VisibleRenderPreparation;
use crate::scene_presentation::{
    CollectInputs, FrameView, PresentationState, PresentationWorld, collect, prepare_view,
};

/// One view to draw, and what it shows beside the world.
pub(super) struct DrawnView<'a> {
    pub(super) eye: &'a FrameEye,
    pub(super) resolution: [u32; 2],
    /// The fluid depth fog's weight at this eye.
    pub(super) fog_weight: f32,
    /// Whether the view owes nothing to any drawn before it.
    pub(super) fresh: bool,
    /// Whether it shows a moment between two ticks. What a tick steps by one,
    /// poses held at a distance and streaming, then stays as the tick left it.
    pub(super) between_ticks: bool,
    /// Whether to pose the first-person weapon, shown or not.
    pub(super) poses_viewmodel: bool,
    /// Whether the frame shows the weapon. Only one read back can.
    pub(super) first_person: FirstPersonPass,
    /// Whether a PNG or a video holds the frame. If none does, it is submitted
    /// and never read.
    pub(super) read_back: bool,
}

impl CaptureRun {
    /// Draws every capture of the state after `completed_ticks`, each as the
    /// run's only one. The first that fails ends the run; the PNGs before it
    /// stay.
    pub(super) fn draw_isolated(
        &mut self,
        completed_ticks: u32,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        for due in self.captures.take_due(completed_ticks) {
            self.draw_capture(&due, true, presentation, world)
                .with_context(|| due.failure())?;
        }
        Ok(())
    }

    /// Draws `due` in a frame of its own, from an eye that was always there.
    pub(super) fn draw_capture(
        &mut self,
        due: &DueCapture,
        fresh: bool,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<()> {
        let eye = capture_eye(
            &due.frame,
            &world.script_ctx.registry.borrow(),
            self.aim_pitch,
        )?;
        let first_person = due.first_person();
        let view = DrawnView {
            eye: &eye,
            resolution: due.frame.resolution,
            fog_weight: settled_fog_weight(eye.camera.eye_position, world),
            fresh,
            between_ticks: false,
            poses_viewmodel: first_person == FirstPersonPass::Record,
            first_person,
            read_back: true,
        };
        let rgba = self
            .draw_view(view, presentation, world)?
            .context("a frame a PNG holds is read back")?;
        publish_capture(
            &due.frame.output,
            &rgba,
            due.frame.resolution,
            &self.renderer,
        )
    }

    /// Draws `view` and waits for the GPU, so an error it raised is its own.
    /// Its RGBA pixels, where it is read back.
    pub(super) fn draw_view(
        &mut self,
        view: DrawnView<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<Option<Vec<u8>>> {
        let read_back = view.read_back;
        let drawn = self.draw_frame(view, presentation, world).and_then(|rgba| {
            if read_back {
                self.residency.require_whole_view(&self.renderer)?;
            }
            Ok(rgba)
        });
        self.or_raised(drawn)
    }

    /// Draws `drawn` over whatever history the renderer and the mirror hold,
    /// or over none where it is fresh.
    fn draw_frame(
        &mut self,
        drawn: DrawnView<'_>,
        presentation: &mut PresentationState,
        world: PresentationWorld<'_>,
    ) -> Result<Option<Vec<u8>>> {
        let level = world
            .level
            .context("a capture run has its level installed")?;
        let camera = &drawn.eye.camera;
        let [width, height] = drawn.resolution;
        self.renderer.record_surface_size(width, height);
        self.renderer.commit_extents();
        // What an earlier view left goes in two halves: the mirror's plane
        // before this view picks one, the renderer's after the preload, whose
        // own frames leave history too.
        if drawn.fresh {
            presentation.planar_render.forget_selection();
        }
        let visible = prepare_view(
            presentation,
            Some(&mut self.renderer),
            world.script_ctx,
            world.level,
            camera,
            false,
            TimingGate::OFF,
        );
        // The renderer keeps the mirror view it was last handed, and a
        // preload's own frames read it.
        let planar = &presentation.planar_render;
        self.renderer
            .set_planar_reflection_view(planar.camera(), planar.visible());
        // A preload's frames draw the last view's bodies again.
        self.renderer.hold_pose_history(true);
        self.residency.settle(
            level,
            &mut self.renderer,
            capture_view(camera, &visible, presentation),
            presentation.script_time,
            drawn.between_ticks,
        )?;
        self.renderer.hold_pose_history(drawn.between_ticks);
        if drawn.fresh {
            self.renderer.drop_view_history();
        }
        self.renderer.set_fluid_fog_weight(drawn.fog_weight);

        collect(
            presentation,
            &mut self.renderer,
            world,
            CollectInputs {
                view: FrameView {
                    eye: drawn.eye,
                    visible: &visible,
                },
                alpha: TICK_END,
                presentation_tick: PRESENTATION_TICK,
                viewmodel_aspect: width as f32 / height as f32,
                poses_viewmodel: drawn.poses_viewmodel,
            },
            &self.cpu,
            |renderer, scene| {
                let residency = &mut self.residency;
                residency.before_draws(level, renderer, scene, drawn.between_ticks)
            },
        )?;
        let particle_collections: Vec<SpriteCollectionDraw<'_>> =
            presentation.particle_render.sprite_draws().collect();
        let view = capture_view(camera, &visible, presentation);
        let inputs = CaptureFrameInputs {
            particle_collections: &particle_collections,
            time_seconds: presentation.script_time as f32,
            ..CaptureFrameInputs::default()
        };
        // A withdrawn cluster streams in again, whether or not its frame failed.
        let (rgba, withdrawn) = if drawn.read_back {
            let rendered = read_back_frame(&mut self.renderer, view, inputs, drawn.first_person);
            (rendered.frame.map(Some), rendered.sh_withdrawn)
        } else {
            // The GPU timing it answers is a measurement's.
            let rendered = submit_frame(
                &mut self.renderer,
                view,
                inputs,
                FrameScene::World(view.fades),
            );
            (rendered.frame.map(|_| None), rendered.sh_withdrawn)
        };
        let withdrawn = self.residency.withdraw(&withdrawn);
        let rgba = rgba.and_then(|rgba| withdrawn.map(|()| rgba))?;
        if let VisibleCells::Culled(cells) = visible.visible_cells {
            presentation.portal_walk_scratch.recycle_cells(cells);
        }
        Ok(rgba)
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
        fades: &presentation.fade_poses,
        view_proj: camera.view_projection,
        eye: camera.eye_position,
    }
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
