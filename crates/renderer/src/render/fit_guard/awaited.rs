//! A size change of the level beside that the running level's needed growth
//! waits on, moved on in a frame that left that level's drain no room.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two
//! loads; Seam windows)

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use postretro_render_cpu::lightmap_pool::PerPool;
use postretro_render_cpu::streaming_ledger::StreamedDrain;

use super::super::Renderer;
use super::super::level_resource_set::{LevelResourceSet, StreamingLevelSet};
use super::{GuardedChange, GuardedPools};

impl Renderer {
    /// Move on the resize step of the level beside that a growth the running
    /// level needs waits behind, if one does and that level's own drain could
    /// not: it did not run, or found the frame's landing taken. It lands what
    /// is built and asks for its next slice, on whatever clock is left and
    /// within the counts the running level left, and does nothing else. Call
    /// after every drain of the frame; costs nothing otherwise.
    ///
    /// An error is that level's stream's, as its drain would report it.
    pub fn advance_awaited_resize(&mut self) -> Result<()> {
        let awaited = self.fit_guard.awaited();
        let Some(change) = awaited else {
            return Ok(());
        };
        let started = Instant::now();
        let drain = match change.pools {
            GuardedPools::Lightmap => StreamedDrain::Lightmap,
            GuardedPools::Sh => StreamedDrain::Sh,
            GuardedPools::First => return Ok(()),
        };
        let ran = self.streaming_spend.ran_beside(drain);
        let moved = match change.pools {
            GuardedPools::Lightmap => self.advance_awaited_lightmap(change, ran)?,
            // Its drain lands a slice past the frame's bound while awaited.
            GuardedPools::Sh if !ran => self.advance_awaited_sh(change)?,
            GuardedPools::Sh | GuardedPools::First => false,
        };
        if moved {
            self.streaming_spend
                .record_awaited_step(drain, started.elapsed());
        }
        // This frame's drain or step may have asked for its next slice.
        self.await_change(awaited);
        Ok(())
    }

    fn advance_awaited_lightmap(&mut self, change: GuardedChange, ran: bool) -> Result<bool> {
        let mut left = self.streaming_spend.lightmap_left_in(Duration::ZERO);
        if ran && left.lands {
            return Ok(false);
        }
        left.lands = true;
        if ran {
            // Its drain took its share of the copies: this only lands.
            left.repack_copies = 0;
            left.growth_layers = PerPool::both(0);
        }
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let Some(StreamingLevelSet { level, .. }) = full
            .as_mut()
            .and_then(|full| full.streaming_level_set(change.set))
        else {
            return Ok(false);
        };
        let _lifetime = postretro_memory::lifetime(change.set.lifetime());
        let lightmap = &mut level.lightmap_resources;
        let meter_changed = lightmap
            .advance_awaited_resize(device, queue, left)
            .map_err(|error| anyhow!("an awaited lightmap resize failed: {error}"))?;
        if meter_changed {
            level.lightmap_residency_report = level
                .lightmap_residency_report
                .with_static_rows(lightmap.residency.clone(), lightmap.retiring_bytes());
        }
        Ok(true)
    }

    fn advance_awaited_sh(&mut self, change: GuardedChange) -> Result<bool> {
        let left = self.streaming_spend.sh_left_in(Duration::ZERO);
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let Some(StreamingLevelSet { level, .. }) = full
            .as_mut()
            .and_then(|full| full.streaming_level_set(change.set))
        else {
            return Ok(false);
        };
        let LevelResourceSet {
            sh_streaming,
            sh_volume_resources,
            promoted_static_weight_buffer,
            ..
        } = level;
        let Some(state) = sh_streaming.as_mut() else {
            return Ok(false);
        };
        let _lifetime = postretro_memory::lifetime(change.set.lifetime());
        state
            .advance_awaited_resize(
                device,
                queue,
                sh_volume_resources,
                promoted_static_weight_buffer,
                left,
            )
            .map_err(|error| anyhow!("an awaited SH resize failed: {error}"))?;
        Ok(true)
    }

    /// Say which change the running level waits on. The stream thread builds
    /// that change's own requests before the running level's; every other
    /// request of its level stays behind them. An SH one lands a slice
    /// whatever the running level landed.
    pub(super) fn await_change(&mut self, awaited: Option<GuardedChange>) {
        for set in self.guarded_sets() {
            if let Ok(level) = self.level_set_mut(set) {
                if let Some(lightmap) = level.lightmap_resources.resizable_stream() {
                    lightmap.await_resize(awaited == Some(GuardedChange::lightmap(set)));
                }
                if let Some(sh) = level.sh_streaming.as_mut() {
                    sh.await_resize(awaited == Some(GuardedChange::sh(set)));
                }
            }
        }
    }
}
