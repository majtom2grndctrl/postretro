// How the fused walk windows its (layer, light) partitions, and the test holds it carries.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::window::WindowLimit;
#[cfg(test)]
use super::window::WindowProbe;
use crate::lightmap_layer;
#[cfg(test)]
use crate::shadowmask_bake;

/// How the fused walk windows its (layer, light) partitions. Production
/// admits by bytes against the window's share of the stage budget
/// (`window_admission`); tests may also cap the count, as the retired fixed
/// window did, and attach probes. Outside tests it carries nothing.
#[derive(Clone)]
#[cfg_attr(not(test), derive(Default))]
pub(crate) struct PartitionWindow {
    /// Caps admitted, unconsumed items at a count beside the byte share.
    #[cfg(test)]
    pub(crate) count: Option<usize>,
    #[cfg(test)]
    pub(crate) probe: Option<WindowProbe>,
    #[cfg(test)]
    pub(crate) hooks: PartitionHooks,
    #[cfg(test)]
    pub(crate) raw_fill_probe: Option<shadowmask_bake::RawFillProbe>,
    /// Replaces [`TEXEL_STEP_THRESHOLD`] in the detector and the section key.
    #[cfg(test)]
    pub(crate) step_threshold: Option<f32>,
    /// Skips the embedded-emitter test, so every light keeps the probe
    /// early-out, to show a fixture's bytes depend on the flags. No key
    /// holds this; run it without a cache.
    #[cfg(test)]
    pub(crate) ignore_embedded_emitters: bool,
    /// The exact skips the stage takes, [`lightmap_layer::ExactSkips::ON`]
    /// outside tests. Skips leave bytes unchanged, so no key holds this.
    #[cfg(test)]
    pub(crate) exact_skips: lightmap_layer::ExactSkips,
    /// Records every texel each chart walk re-traced.
    #[cfg(test)]
    pub(crate) retrace_probe: Option<RetraceProbe>,
    /// Skips reading the per-layer encode, ShadowmaskAtlas layer and
    /// cut-face estimate memos, so a fixture exercises the fill they stand
    /// in for. Writes stay.
    #[cfg(test)]
    pub(crate) skip_layer_memo_reads: bool,
    /// Records every layer each pass walks for its chart index.
    #[cfg(test)]
    pub(crate) chart_walk_probe: Option<lightmap_layer::ChartWalkProbe>,
    /// Checks every layer close against the whole-plane reference close.
    #[cfg(test)]
    pub(crate) close_oracle: Option<CloseOracle>,
    /// Folds and fills a partition with no visible record too, which the
    /// consumers otherwise skip, to show the skip moves no byte.
    #[cfg(test)]
    pub(crate) consume_invisible: bool,
    /// Records each partition the consumers folded, filled or skipped.
    #[cfg(test)]
    pub(crate) consume_probe: Option<lightmap_layer::ConsumeProbe>,
    /// Records each block the block memo closed, and whether it hit.
    #[cfg(test)]
    pub(crate) block_probe: Option<super::block_memo::BlockProbe>,
}

#[cfg(test)]
impl Default for PartitionWindow {
    fn default() -> Self {
        Self {
            count: None,
            probe: None,
            hooks: PartitionHooks::default(),
            raw_fill_probe: None,
            step_threshold: None,
            ignore_embedded_emitters: false,
            exact_skips: lightmap_layer::ExactSkips::ON,
            retrace_probe: None,
            skip_layer_memo_reads: false,
            chart_walk_probe: None,
            close_oracle: None,
            consume_invisible: false,
            consume_probe: None,
            block_probe: None,
        }
    }
}

impl PartitionWindow {
    /// The window's limit at `share` bytes.
    pub(super) fn limit(&self, share: u64) -> WindowLimit {
        WindowLimit {
            share,
            #[cfg(test)]
            count: self.count,
        }
    }

    /// Whether the stage tests its lights' emitters: always, outside tests.
    #[cfg(not(test))]
    pub(super) fn tests_embedded_emitters(&self) -> bool {
        true
    }

    #[cfg(test)]
    pub(super) fn tests_embedded_emitters(&self) -> bool {
        !self.ignore_embedded_emitters
    }

    /// Whether the stage reads its per-layer memos: always, outside tests.
    #[cfg(not(test))]
    pub(super) fn reads_layer_memos(&self) -> bool {
        true
    }

    #[cfg(test)]
    pub(super) fn reads_layer_memos(&self) -> bool {
        !self.skip_layer_memo_reads
    }

    /// A pass's chart-index slot: one walk per layer, shared by the fold and
    /// the shadowmask fill.
    #[cfg(not(test))]
    pub(super) fn layer_charts(&self) -> lightmap_layer::LayerCharts {
        lightmap_layer::LayerCharts::default()
    }

    #[cfg(test)]
    pub(super) fn layer_charts(&self) -> lightmap_layer::LayerCharts {
        lightmap_layer::LayerCharts::probed(self.chart_walk_probe.clone())
    }

    /// Whether the consumers skip `partition`'s fold and fill: it holds no
    /// visible record, so neither would change a byte. The mover gate and
    /// the texel-step detector have already read it.
    #[cfg(not(test))]
    pub(super) fn skips_consume(&self, partition: &lightmap_layer::LightmapLayer) -> bool {
        partition.holds_no_visible_record()
    }

    #[cfg(test)]
    pub(super) fn skips_consume(&self, partition: &lightmap_layer::LightmapLayer) -> bool {
        !self.consume_invisible && partition.holds_no_visible_record()
    }
}

/// A test hold at one chart bake: (light position, layer, chart index).
#[cfg(test)]
pub(crate) type ChartHook = std::sync::Arc<dyn Fn(usize, u32, usize) + Send + Sync>;

/// A test hold at one partition cache get or put: (light position, layer).
#[cfg(test)]
pub(crate) type PartitionIoHook = std::sync::Arc<dyn Fn(usize, u32) + Send + Sync>;

/// A test hold inside the consumer's permit, before it folds: (item index).
#[cfg(test)]
pub(crate) type ConsumeHook = std::sync::Arc<dyn Fn(usize) + Send + Sync>;

/// A test hold at either end of one lightmap layer close, or at its
/// hand-off: (layer).
#[cfg(test)]
pub(crate) type CloseHook = std::sync::Arc<dyn Fn(u32) + Send + Sync>;

/// Test holds at a partition's chart bake and cache I/O, in the consumer,
/// around each layer close and its hand-off, and after a verdict is filed. The chart and I/O hooks receive the light's
/// position in the stage's layer-light list and the target layer.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct PartitionHooks {
    pub(crate) before_chart: Option<ChartHook>,
    pub(crate) before_get: Option<PartitionIoHook>,
    pub(crate) before_put: Option<PartitionIoHook>,
    pub(crate) in_consume: Option<ConsumeHook>,
    /// On the close's thread, before the close reads its plane.
    pub(crate) before_close: Option<CloseHook>,
    /// On the close's thread, after the close filed its memo and steps.
    pub(crate) after_close: Option<CloseHook>,
    /// On the consumer, holding no permit, when it hands a layer to the
    /// close while the previous close is still in flight, before it waits.
    pub(crate) before_close_wait: Option<CloseHook>,
    /// On the consumer, holding no permit, right after a layer's close
    /// starts, before the next fold.
    pub(crate) after_hand_off: Option<CloseHook>,
    /// After a partition's inert verdict was filed: (light position, layer).
    pub(crate) after_verdict_write: Option<PartitionIoHook>,
    /// After a block's close filed its block-memo entry.
    pub(crate) after_block_write: Option<super::block_memo::BlockHook>,
}

/// Test comparison of every per-block layer close with the whole-plane
/// reference close of the same folded plane: blocks compared, and each
/// `(layer, block id)` whose stored planes differ.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct CloseOracle {
    tally: std::sync::Arc<std::sync::Mutex<OracleTally>>,
}

/// Blocks compared, and each `(layer, block id)` that differed.
#[cfg(test)]
type OracleTally = (usize, Vec<(u32, usize)>);

#[cfg(test)]
impl CloseOracle {
    pub(super) fn compare(
        &self,
        layer: u32,
        builder: &crate::lightmap_bake::BlockSectionBuilder<'_>,
        expected: Vec<(usize, postretro_level_format::lightmap::LightmapBlock)>,
    ) {
        let mut tally = self
            .tally
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (id, block) in expected {
            tally.0 += 1;
            if builder.block(id) != Some(&block) {
                tally.1.push((layer, id));
            }
        }
    }

    pub(crate) fn tally(&self) -> OracleTally {
        self.tally
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Test observer of the texels the chart walks re-traced: (light source
/// index, chart face index, chart-interior texel index), in any order.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct RetraceProbe {
    texels: std::sync::Arc<std::sync::Mutex<Vec<(usize, usize, u32)>>>,
}

#[cfg(test)]
impl RetraceProbe {
    pub(crate) fn record(&self, light: usize, chart: usize, locals: &[u32]) {
        self.texels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend(locals.iter().map(|&local| (light, chart, local)));
    }

    /// Every recorded texel, sorted.
    pub(crate) fn texels(&self) -> Vec<(usize, usize, u32)> {
        let mut texels = self
            .texels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        texels.sort_unstable();
        texels
    }
}
