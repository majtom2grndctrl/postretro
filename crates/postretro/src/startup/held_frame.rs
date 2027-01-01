//! A held frame: a Loading redraw whose load holds its checked bundle. It
//! resolves the pose the commit will present, streams what that pose draws into
//! the bundle's own unpublished set, and decides when the load has settled. It
//! writes nothing of a published level.
//! See: context/lib/boot_sequence.md §1 (Settling)

use std::time::Instant;

use anyhow::Context;
use postretro_visibility::{VisibilityPath, VisibleCells};

use crate::App;
use crate::app::held_bundle_view::BundleView;
use crate::app::world_less_frame::HeldLevelView;
use crate::cpu_timing::StreamingStage;
use crate::level_load::{BundleLevel, CheckedLevelBundle};
use crate::render_preparation::VisibleRenderPreparation;
use crate::session::level_streaming::{LevelFrame, StreamingFrame, StreamingView};
use crate::startup::LoopExit;
use crate::startup::level_loads::LoadOrder;

/// What one held frame's walk drew, for the entry's `[Settling]` line.
struct HeldWalkSeen {
    path: VisibilityPath,
    /// The height of the plane the mirror drew.
    plane: Option<f32>,
    /// The lightmap blocks only the mirror demands, past the camera cell's
    /// baked set.
    mirror_only_blocks: Option<usize>,
}

impl CheckedLevelBundle {
    /// This held level's part of a streaming step, from the last walk of its
    /// `view`; `None` without a set to stream into. Nothing draws it yet, so
    /// what it installs lands settled.
    pub(crate) fn held_level_frame<'a>(
        &'a self,
        view: &'a BundleView,
        visible: &'a VisibleRenderPreparation,
    ) -> Option<LevelFrame<'a>> {
        Some(LevelFrame {
            set: self.set?,
            level: &self.world,
            view: StreamingView::of(view.planar(), visible),
            settling: true,
            movers: view.mover_travel(),
        })
    }
}

impl App {
    /// The held bundle's level under the load it belongs to.
    pub(crate) fn held_level(&self) -> Option<BundleLevel<'_>> {
        let active = self.level_loads.active()?;
        let load = match &active.order {
            LoadOrder::LoadingScreen => self.level_load.as_ref()?,
            LoadOrder::Beside(load) => load,
        };
        Some(self.level_loads.held_bundle()?.level(load))
    }

    /// One held frame, between its transport poll and its paint. No release is
    /// decided while a request is queued, one this frame's transport poll
    /// brought included: the next redraw's drain ends this load. False when the
    /// session is exiting and the frame paints nothing.
    pub(super) fn step_held_bundle(&mut self, event_loop: &impl LoopExit) -> bool {
        let now = Instant::now();
        // The view projects at the extent the commit frame draws at.
        self.commit_render_extents();
        let Some(pose) = self
            .held_level()
            .map(|level| self.bundle_presented_pose(level))
        else {
            return true;
        };
        if let Some(hold) = self.level_loads.settle_hold_mut() {
            hold.pose = Some(pose);
        }
        let view = pose.held_view(self.camera.aspect());
        // A camera route settles at its first pose instead, at its own FOV; one
        // that does not match the level stops the run here.
        #[cfg(feature = "dev-tools")]
        let Some(view) = self.playback_held_view(event_loop, view) else {
            return false;
        };
        self.step_loading_pools();
        let seen = match self.stream_held_bundle(view) {
            Ok(seen) => seen,
            Err(err) => {
                log::error!("[Loader] level streaming failed while settling: {err:#}");
                self.exit_result = Err(err);
                event_loop.exit();
                return false;
            }
        };
        if self.level_requests.is_empty() {
            self.observe_held_frame(seen, now);
        }
        true
    }

    /// The held bundle's view and one streaming step of its load alone, SH
    /// drained. `None`, having done nothing, when the bundle has no set to
    /// stream into.
    ///
    /// Its drawn cells, main and mirror, are what the settle demands on any
    /// path, a main fallback included. From the commit the play frame's path
    /// rules apply.
    fn stream_held_bundle(&mut self, view: HeldLevelView) -> anyhow::Result<Option<HeldWalkSeen>> {
        let Some(set) = self.level_loads.held_bundle().and_then(|bundle| bundle.set) else {
            return Ok(None);
        };
        let preset = self
            .renderer
            .as_ref()
            .and_then(|renderer| renderer.planar_reflection_preset());
        // Out of the App for the walk, which reads the bundle's level beside it.
        let Some(bundle) = self.level_loads.held_bundle_mut() else {
            return Ok(None);
        };
        let mut held_view = std::mem::take(&mut bundle.view);
        let visible = self
            .held_level()
            .map(|level| self.held_bundle_visibility(level, &mut held_view, &view, preset));
        let seen = visible.map(|visible| {
            let planar = held_view.planar();
            let App {
                level_loads,
                session,
                renderer,
                cpu_timer,
                presentation,
                ..
            } = self;
            let (Some(bundle), Some(session), Some(renderer)) = (
                level_loads.held_bundle(),
                session.as_mut(),
                renderer.as_mut(),
            ) else {
                anyhow::bail!("[Streaming] no renderer or session streams the held level");
            };
            let cpu = postretro_stage_timing::StageFrame::<StreamingStage>::new(cpu_timer.gate());
            let frame = StreamingFrame {
                scene_time: presentation.script_time,
                cpu: &cpu,
            };
            let step = session.streaming.run_level_streaming_step(
                renderer,
                frame,
                bundle.held_level_frame(&held_view, &visible).as_slice(),
            )?;
            session.streaming.drain_sh_streaming(renderer, step.sh)?;
            session
                .streaming
                .run_beside_streaming_step(renderer, frame, step.beside)?;
            // The mirror's drawable cells: its empty reach demands no block.
            let mirror_cells: &[u32] = match planar.visible() {
                VisibleCells::Culled(cells) if planar.camera().is_some() => cells,
                _ => &[],
            };
            let seen = HeldWalkSeen {
                path: visible.stats.path,
                plane: planar.camera().map(|mirror| mirror.h),
                mirror_only_blocks: session.streaming.load(set).and_then(|load| {
                    load.mirror_only_lightmap_blocks(&visible.visible_cells, mirror_cells)
                }),
            };
            held_view.recycle(visible);
            Ok(seen)
        });
        if let Some(bundle) = self.level_loads.held_bundle_mut() {
            bundle.view = held_view;
        }
        seen.transpose()
            .context("[Streaming] the held level's streaming step")
    }

    /// The frame's settle answer, recorded and decided on.
    fn observe_held_frame(&mut self, seen: Option<HeldWalkSeen>, now: Instant) {
        let set = self.level_loads.held_bundle().and_then(|held| held.set);
        let (report, size) = self.settle_answer(set);
        if let Some(hold) = self.level_loads.settle_hold_mut() {
            hold.log
                .observe_frame(seen.as_ref().map(|seen| seen.path), report, size);
            if let Some(seen) = seen {
                hold.log.observe_planar(seen.plane, seen.mirror_only_blocks);
            }
        }
        self.advance_settle(report, now);
    }
}

#[cfg(test)]
#[path = "held_frame_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "held_planar_tests.rs"]
mod planar_tests;
