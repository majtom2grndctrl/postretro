// Test observer of the fused walk's consumer: each partition folded or filled, and each skipped.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use std::sync::{Arc, Mutex};

use super::LightmapLayer;

/// What the consumer did with one partition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ConsumeStep {
    /// Folded into its layer's lightmap plane.
    Folded,
    /// Not folded: it holds no visible record.
    FoldSkipped,
    /// Ranked into owners and written by the shadowmask fill.
    Filled,
    /// Not filled: it holds no visible record.
    FillSkipped,
}

/// One step a consumer took: on which (layer, light source index), and how
/// many records the partition held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Consumed {
    pub(crate) layer: u32,
    pub(crate) source: usize,
    pub(crate) records: usize,
}

/// Every step the consumers took, in consume order.
#[derive(Clone, Default)]
pub(crate) struct ConsumeProbe {
    steps: Arc<Mutex<Vec<(ConsumeStep, Consumed)>>>,
}

impl ConsumeProbe {
    pub(crate) fn record(&self, step: ConsumeStep, source: usize, partition: &LightmapLayer) {
        self.steps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((
                step,
                Consumed {
                    layer: partition.target_layer,
                    source,
                    records: partition.texels.len(),
                },
            ));
    }

    /// Each partition that took `step`, in consume order.
    pub(crate) fn took(&self, step: ConsumeStep) -> Vec<Consumed> {
        self.steps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|(taken, _)| *taken == step)
            .map(|&(_, consumed)| consumed)
            .collect()
    }
}
