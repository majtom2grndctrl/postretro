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
                FrameScene::World(&no_fades),
                FirstPersonPass::Omit,
            )?;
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
            sh_withdrawn: std::mem::take(&mut self.sh_withdrawn),
            frame,
            acquire_nanos: None,
        }
    }
}
