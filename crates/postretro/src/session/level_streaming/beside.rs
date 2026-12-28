//! The second half of a frame's streaming step: the drains of a load beside
//! the running level, on what that level's left of the frame's bounds.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use anyhow::Result;
use postretro_level_loader::{DrainBounds, LevelWorld};
use postretro_renderer::{LevelSetId, Renderer};

use super::level::BegunDrains;
use super::{SessionStreaming, ShLoadBatch, StreamingFrame};
use crate::session::probe_residency::landing_mode;

/// The half-step of a load beside the running level, if one streams.
#[derive(Debug, Default)]
#[must_use = "the load beside drains nothing until this half-step runs"]
pub(crate) struct BesideStep<'a>(pub(super) Option<BesideLoad<'a>>);

#[derive(Debug)]
pub(super) struct BesideLoad<'a> {
    pub(super) set: LevelSetId,
    pub(super) level: &'a LevelWorld,
    pub(super) settling: bool,
    pub(super) begun: BegunDrains,
}

impl SessionStreaming {
    /// Runs the drains of the load beside the running level: its lightmap,
    /// probes, then SH. Call after every drain of the running level, its SH
    /// drain last, so the renderer knows what they left.
    ///
    /// A drain whose fixed work has no room in what is left does not run: its
    /// admitted work and target changes wait, whole and in order, for the next
    /// frame that has room. That is no failure of the load's: nothing is rolled
    /// back or declined, and its reads go on. Nor does it hold the running
    /// level back: a resize step of the load's that a growth of the running
    /// level's waits on moves on last, whatever is left.
    pub(crate) fn run_beside_streaming_step(
        &mut self,
        renderer: &mut Renderer,
        frame: StreamingFrame<'_>,
        step: BesideStep<'_>,
    ) -> Result<()> {
        if let BesideStep(Some(load)) = step {
            self.run_beside_drains(renderer, frame, load)?;
        }
        renderer.advance_awaited_resize()
    }

    fn run_beside_drains(
        &mut self,
        renderer: &mut Renderer,
        frame: StreamingFrame<'_>,
        load: BesideLoad<'_>,
    ) -> Result<()> {
        let StreamingFrame { scene_time, cpu } = frame;
        let BesideLoad {
            set,
            level,
            settling,
            begun,
        } = load;
        if begun.lightmap
            && let Some((streaming, share)) = self.beside(set)
        {
            streaming.finish_lightmap_drain(begun.lifted, cpu, share)?;
            let runs = renderer.lightmap_drain_left(set).is_some_and(|left| {
                streaming
                    .lightmap_mut()
                    .is_none_or(|lightmap| lightmap.bound_parked_batch(left))
            });
            if runs {
                let now_seconds = self.clock_seconds();
                self.drain_lightmap_streaming(renderer, set, cpu, now_seconds)?;
            }
        }
        if begun.probe
            && let Some((streaming, share)) = self.beside(set)
        {
            let left = renderer.probe_drain_left(set).map(DrainBounds::Left);
            streaming.finish_probe_drain(left, cpu, share)?;
            if left.is_some() {
                let mode = landing_mode(streaming.rank(), settling, scene_time);
                self.drain_probe_streaming(renderer, set, level, cpu, mode)?;
            }
        }
        if let Some(pending) = begun.sh
            && let Some((streaming, share)) = self.beside(set)
        {
            let left = renderer.sh_drain_left(set).map(DrainBounds::Left);
            let batch = streaming.finish_sh_drain(pending, left, share)?;
            self.drain_sh_streaming(renderer, batch.map(|batch| ShLoadBatch { set, batch }))?;
        }
        Ok(())
    }
}
