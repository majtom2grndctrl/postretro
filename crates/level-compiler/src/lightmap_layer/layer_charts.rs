// One bake layer's chart index: the single coverage-only chart walk the fold and the shadowmask fill share.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use std::sync::Arc;

use super::SharedAtlas;
use super::chart_walk::for_each_chart_interior_texel;

/// Which chart (face index) owns each chart-interior texel of one bake layer.
/// Padded charts never overlap, so each texel has at most one. Built by one
/// walk that reads no world position or seed: coverage is the interior's
/// presence, and the fallback normal is the chart's own normal.
pub(crate) struct LayerChartIndex {
    layer: u32,
    faces: Vec<u32>,
}

impl LayerChartIndex {
    const NONE: u32 = u32::MAX;

    /// Walk every chart placed on `layer` once, in face order.
    pub(crate) fn walk(shared: &SharedAtlas<'_>, layer: u32) -> Self {
        let plane = shared.atlas_width as usize * shared.atlas_height as usize;
        let mut faces = vec![Self::NONE; plane];
        for face in 0..shared.placements.len() {
            if shared.placements[face].layer != layer {
                continue;
            }
            for_each_chart_interior_texel(shared, face, |_, _, idx| {
                faces[idx as usize] = face as u32;
            });
        }
        Self { layer, faces }
    }

    pub(crate) fn layer(&self) -> u32 {
        self.layer
    }

    /// The chart owning within-layer texel `idx`, if any.
    pub(crate) fn face(&self, idx: u32) -> Option<usize> {
        let face = *self.faces.get(idx as usize)?;
        (face != Self::NONE).then_some(face as usize)
    }

    /// Every texel's chart, `None` where no chart interior lies.
    pub(crate) fn texels(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        self.faces
            .iter()
            .map(|&face| (face != Self::NONE).then_some(face as usize))
    }
}

/// The current layer's [`LayerChartIndex`], walked when a layer's first
/// consumer asks for it. Partitions arrive layer-major, so one index is live
/// and each layer is walked once per pass.
#[derive(Default)]
pub(crate) struct LayerCharts {
    current: Option<Arc<LayerChartIndex>>,
    #[cfg(test)]
    probe: Option<ChartWalkProbe>,
}

impl LayerCharts {
    #[cfg(test)]
    pub(crate) fn probed(probe: Option<ChartWalkProbe>) -> Self {
        Self {
            current: None,
            probe,
        }
    }

    pub(crate) fn ensure(&mut self, layer: u32, shared: &SharedAtlas<'_>) -> &Arc<LayerChartIndex> {
        if self
            .current
            .as_ref()
            .is_none_or(|index| index.layer != layer)
        {
            // Drop the previous layer's index before allocating the next.
            self.current = None;
            #[cfg(test)]
            if let Some(probe) = &self.probe {
                probe.record(layer);
            }
            self.current = Some(Arc::new(LayerChartIndex::walk(shared, layer)));
        }
        self.current
            .as_ref()
            .expect("the layer's index was just set")
    }
}

/// Test observer of every layer a fused pass walked, in walk order.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct ChartWalkProbe {
    layers: Arc<std::sync::Mutex<Vec<u32>>>,
}

#[cfg(test)]
impl ChartWalkProbe {
    fn record(&self, layer: u32) {
        self.layers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(layer);
    }

    pub(crate) fn layers(&self) -> Vec<u32> {
        self.layers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}
