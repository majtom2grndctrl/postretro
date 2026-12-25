// The renderer's side of the frame's one streaming ledger: each drain records its time and GPU work, and a load beside the running level asks what is left.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds: Shares, Drain limits; Streaming frame bounds, Two loads)

use postretro_level_loader::{DrainBounds, LightmapLeft, ProbeLeft, ShLeft};
use postretro_render_cpu::streaming_ledger::{DrainSpend, StreamedDrain, StreamingLedger};

use super::Renderer;
use super::level_resource_set::LevelSetId;

pub(super) type StreamingSpend = StreamingLedger<LevelSetId>;

/// Record `set`'s `drain` as the running level's or as a load's beside it:
/// only the second runs on what the first left.
pub(super) fn record_drain<L>(
    ledger: &mut StreamingSpend,
    set: LevelSetId,
    drain: StreamedDrain,
    bounds: &DrainBounds<L>,
    spend: DrainSpend,
) {
    match bounds {
        DrainBounds::Play | DrainBounds::Lifted => ledger.record_running(drain, spend),
        DrainBounds::Left(_) => ledger.record_beside(set, drain, spend),
    }
}

impl Renderer {
    /// Start a frame's streaming drains. Call before the first of them.
    pub fn begin_streaming_drains(&mut self) {
        self.streaming_spend.begin_frame();
    }

    /// Count `set`'s probe plan and drain against the frame: the plan runs
    /// outside the renderer. `bounds` are the ones both ran under.
    pub fn record_probe_drain(
        &mut self,
        set: LevelSetId,
        bounds: &DrainBounds<ProbeLeft>,
        spend: DrainSpend,
    ) {
        record_drain(
            &mut self.streaming_spend,
            set,
            StreamedDrain::Probes,
            bounds,
            spend,
        );
    }

    /// What the running level's drains left this frame for the lightmap drain
    /// of `set`, a load beside it: `None` when its fixed work has no room, so
    /// the drain does not run. Ask after every drain of the running level.
    pub fn lightmap_drain_left(&self, set: LevelSetId) -> Option<LightmapLeft> {
        self.streaming_spend.lightmap_left(set)
    }

    /// [`Self::lightmap_drain_left`] for the probe plan and drain.
    pub fn probe_drain_left(&self, set: LevelSetId) -> Option<ProbeLeft> {
        self.streaming_spend.probes_left(set)
    }

    /// [`Self::lightmap_drain_left`] for the SH drain.
    pub fn sh_drain_left(&self, set: LevelSetId) -> Option<ShLeft> {
        self.streaming_spend.sh_left(set)
    }

    /// Count every drain as `script` says from now on, in place of its
    /// measured time, so a test makes a level busy or idle; `None` measures
    /// again.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn script_streaming_spend(
        &mut self,
        script: Option<postretro_render_cpu::streaming_ledger::ScriptedSpend>,
    ) {
        self.streaming_spend.script(script);
    }
}
