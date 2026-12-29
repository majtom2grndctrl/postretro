// Test seam: an offscreen frame that reads nothing back and times its submit and its GPU completion.
// See: context/lib/rendering_pipeline.md §7.8, §12

use std::time::{Duration, Instant};

use postretro_model::fade_store::FadePoseStore;

use super::*;

/// When one offscreen frame's work left the CPU and when the GPU finished it.
#[derive(Debug, Clone, Copy)]
pub struct TimedFrame {
    /// The frame's submit returned.
    pub submitted: Instant,
    /// The GPU finished the frame's submission, and so every earlier one on
    /// the queue. A later submission is not waited for.
    pub gpu_done: Instant,
}

impl Renderer {
    /// Submit the writes queued so far, staged and direct, and wait until the
    /// GPU has finished them and every earlier submission. How long both took.
    pub fn finish_queued_writes(&mut self) -> Result<Duration> {
        let started = Instant::now();
        let submission = self.queue.submit(std::iter::empty());
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .context("waiting for the queued writes failed")?;
        Ok(started.elapsed())
    }

    /// Each pass's GPU milliseconds in the last timed frame, for the passes it
    /// ran; empty without per-pass timing. Waits for the readback, so call it
    /// after every timed frame or a frame's sample is another's.
    pub fn take_timed_frame_passes(&mut self) -> Result<Vec<(&'static str, f32)>> {
        let Self { device, full, .. } = self;
        let Some(timing) = full.as_mut().and_then(|full| full.frame_timing.as_mut()) else {
            return Ok(Vec::new());
        };
        // The first call starts the map, the second reads it.
        timing.post_submit(device);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("waiting for a timed frame's passes failed")?;
        timing.post_submit(device);
        let passes = timing.take_partial_window().passes;
        let ran = passes.iter();
        Ok(ran
            .filter_map(|pass| Some((pass.label, pass.average_ms?)))
            .collect())
    }

    /// Record, submit and wait for one offscreen world frame, as
    /// [`Self::capture_measurement_frame_indirect`] does, and answer when it was
    /// submitted and when it finished. It copies no pixels, resolves to no
    /// display target and draws no UI. Drain the level's streamed SH first.
    #[allow(clippy::too_many_arguments)]
    pub fn timed_frame_indirect(
        &mut self,
        cam_vis: CameraCullVisibility<'_>,
        light_reachable_cell_mask: &[bool],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        fog_reachable: &[u32],
        sh_sample_regions: ShSampleRegionSets<'_>,
        camera_cell: Option<u32>,
        view_proj: Mat4,
        camera_position: Vec3,
        now_seconds: f64,
        clear_color: ClearColor,
    ) -> FrameResult<TimedFrame> {
        self.begin_cpu_frame();
        self.commit_native_capture_extents();
        // No collector captured a fade for this frame.
        let no_fades = FadePoseStore::default();
        let scene = FrameScene::World(&no_fades);
        let mut compose_submitted = false;
        let frame = (|| -> Result<TimedFrame> {
            self.write_mover_depth_tiles()?;
            self.update_per_frame_uniforms(view_proj, camera_position, now_seconds as f32);
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Timed Frame Encoder"),
                });
            compose_submitted = self.record_scene_passes(
                &mut encoder,
                None,
                None,
                cam_vis,
                light_reachable_cell_mask,
                reachable_cell_aabbs,
                fog_reachable,
                sh_sample_regions,
                camera_cell,
                view_proj,
                &[],
                &[],
                now_seconds,
                clear_color,
                scene,
                FirstPersonPass::Omit,
            )?;
            self.record_held_sh_compose(&mut encoder, self.held_frame(scene));
            let submission = self.queue.submit(std::iter::once(encoder.finish()));
            let submitted = Instant::now();
            self.device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                })
                .context("waiting for the timed frame failed")?;
            Ok(TimedFrame {
                submitted,
                gpu_done: Instant::now(),
            })
        })();
        if frame.is_ok() {
            self.queue.complete_frame();
        }
        FrameResult {
            compose_submitted,
            frame,
            acquire_nanos: None,
        }
    }
}
