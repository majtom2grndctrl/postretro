// How the fused walk windows its (layer, light) partitions, and the test holds it carries.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::window::LIGHTMAP_PARTITION_WINDOW;
#[cfg(test)]
use super::window::WindowProbe;
#[cfg(test)]
use crate::lightmap_layer;
#[cfg(test)]
use crate::shadowmask_bake;

/// How the fused walk windows its (layer, light) partitions. Production uses
/// [`LIGHTMAP_PARTITION_WINDOW`]; tests pick a size and attach probes.
#[derive(Clone)]
pub(crate) struct PartitionWindow {
    pub(crate) size: usize,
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
}

impl Default for PartitionWindow {
    fn default() -> Self {
        Self {
            size: LIGHTMAP_PARTITION_WINDOW,
            #[cfg(test)]
            probe: None,
            #[cfg(test)]
            hooks: PartitionHooks::default(),
            #[cfg(test)]
            raw_fill_probe: None,
            #[cfg(test)]
            step_threshold: None,
            #[cfg(test)]
            ignore_embedded_emitters: false,
            #[cfg(test)]
            exact_skips: lightmap_layer::ExactSkips::ON,
        }
    }
}

impl PartitionWindow {
    /// Whether the stage tests its lights' emitters: always, outside tests.
    #[cfg(not(test))]
    pub(super) fn tests_embedded_emitters(&self) -> bool {
        true
    }

    #[cfg(test)]
    pub(super) fn tests_embedded_emitters(&self) -> bool {
        !self.ignore_embedded_emitters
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

/// Test holds at a partition's chart bake and cache I/O, and in the consumer.
/// The chart and I/O hooks receive the light's position in the stage's
/// layer-light list and the target layer.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct PartitionHooks {
    pub(crate) before_chart: Option<ChartHook>,
    pub(crate) before_get: Option<PartitionIoHook>,
    pub(crate) before_put: Option<PartitionIoHook>,
    pub(crate) in_consume: Option<ConsumeHook>,
}
