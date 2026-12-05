// The warm diff's side of the partition source: an item's charts taken from its light's baseline.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard};

use super::LayerPartitions;
use crate::lightmap_layer::{
    ChartRecords, StoredChart, chart_tile_count, decode_partition, partition_cache_key, records_fit,
};
use crate::pipeline::lightmap_stage::light_entries::LightBaseline;

/// A partition item's charts taken from its light's baseline, by face
/// index, and how many texels its walks re-traced.
#[derive(Default)]
pub(super) struct ItemDiff {
    pub(super) charts: HashMap<u32, ChartRecords>,
    pub(super) retraced: u64,
}

impl LayerPartitions<'_> {
    pub(super) fn diffs(&self) -> MutexGuard<'_, HashMap<usize, ItemDiff>> {
        self.diffs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The light's baseline, resolved on its first miss; `None` when it
    /// bakes whole, for want of one, past the dense-change threshold or for
    /// a flipped embedded-emitter flag.
    pub(super) fn light_baseline(&self, light: usize) -> Option<Arc<LightBaseline>> {
        let (cache, keys) = self.reads_cache()?;
        self.entries
            .baseline(
                light,
                cache,
                keys,
                &self.layer_lights[light],
                self.shared,
                self.primitives,
                self.geometry,
                self.control,
            )
            .filter(|baseline| !baseline.bakes_whole())
    }

    /// Take the item's charts from its light's baseline: each chart the
    /// baseline holds under the same stable id and frame, read from the
    /// partitions the baseline names, each read once. A partition that is
    /// missing or corrupt leaves its charts to bake whole.
    pub(super) fn take_baseline_charts(&self, item: usize, baseline: &LightBaseline) {
        let (Some((cache, keys)), (layer, light)) = (self.reads_cache(), self.items.get(item))
        else {
            return;
        };
        let Some(partition) = &keys.lights[light].partitions[layer as usize] else {
            return;
        };
        let context = &keys.context;
        let mut wanted: HashMap<crate::geometry::StableFaceId, u32> = HashMap::new();
        let mut sources: Vec<u32> = Vec::new();
        for &face in &partition.charts {
            let id = context.chart_id(face);
            // A re-framed chart re-traces whole, so its partition is not read
            // for it.
            if let Some(&(source, frame)) = baseline.charts.get(&id)
                && frame == context.chart_frame(face)
            {
                wanted.insert(id, face);
                sources.push(source);
            }
        }
        sources.sort_unstable();
        sources.dedup();
        let mut charts = HashMap::new();
        for source in sources {
            let key = partition_cache_key(&baseline.partitions[source as usize]);
            let Some(stored) = cache
                .read_baseline_entry(&key)
                .and_then(|bytes| decode_partition(&bytes))
            else {
                continue;
            };
            for StoredChart { id, frame, records } in stored {
                let Some(&face) = wanted.get(&id) else {
                    continue;
                };
                let chart = &self.shared.charts[face as usize];
                if frame == context.chart_frame(face)
                    && records_fit(&records, chart, chart_tile_count(chart))
                {
                    charts.insert(face, records);
                }
            }
        }
        self.diffs().insert(
            item,
            ItemDiff {
                charts,
                retraced: 0,
            },
        );
    }
}
