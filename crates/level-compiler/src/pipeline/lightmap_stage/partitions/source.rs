// The fused window's partition source: each item loaded by its key, or planned, walked and filed.
// See: context/lib/build_pipeline.md §Build Cache

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use super::{LayerPartitions, empty_partition, tiles_of};
use crate::lightmap_bake::light_is_dark;
use crate::lightmap_layer::{
    self, ChartBaseline, ChartRecords, ReachTally, StoredChart, assemble_layer, chart_may_cover,
    chart_tile_count, decode_partition, encode_partition, records_fit,
};
use crate::pipeline::lightmap_stage::window::PartitionSource;

impl PartitionSource for LayerPartitions<'_> {
    fn admission_cost(&self, item: usize) -> u64 {
        let (layer, light) = self.items.get(item);
        self.admission.cost(layer, light)
    }

    fn load(&self, item: usize) -> Option<lightmap_layer::LightmapLayer> {
        let (target_layer, light) = self.items.get(item);
        let entry = &self.layer_lights[light];
        let reaches_layer = self
            .keys
            .is_none_or(|keys| keys.lights[light].partitions[target_layer as usize].is_some());
        // A dark light covers no texel, and a light whose range reaches no
        // chart of the layer has nothing there: either partition is empty,
        // with no cache entry.
        if light_is_dark(entry.light) || (self.keys.is_some() && !reaches_layer) {
            self.control
                .advance_cached(self.layer_tiles[target_layer as usize]);
            let partition = empty_partition(self.shared, target_layer);
            self.inspect(item, &partition);
            return Some(partition);
        }
        let (cache, keys) = self.reads_cache()?;
        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_get {
            hook(light, target_layer);
        }
        let partition_key = keys.lights[light].partitions[target_layer as usize]
            .as_ref()
            .expect("a reached layer has a partition key");
        let partition = cache
            .get(&partition_key.cache_key())
            .and_then(|bytes| decode_partition(&bytes))
            .and_then(|stored| {
                let fits = stored.len() == partition_key.charts.len()
                    && stored.iter().zip(&partition_key.charts).all(|(chart, &face)| {
                        let shape = &self.shared.charts[face as usize];
                        chart.id == keys.context.chart_id(face)
                            && chart.frame == keys.context.chart_frame(face)
                            && records_fit(&chart.records, shape, chart_tile_count(shape))
                    });
                if !fits {
                    log::warn!(
                        "[Compiler] lightmap_layer cache entry does not match its charts on layer {target_layer}, re-baking"
                    );
                    return None;
                }
                // The verdict reads the stored records before the remap
                // drops any for the light's current colour and intensity.
                if let Some(verdicts) = self.verdicts {
                    verdicts.settle(cache, light, target_layer, &partition_key.input, &stored);
                }
                Some(assemble_layer(
                    entry.light,
                    self.shared,
                    target_layer,
                    stored
                        .iter()
                        .zip(&partition_key.charts)
                        .map(|(chart, &face)| (face as usize, chart.records.texels.as_slice())),
                ))
            });
        if self.args.verbose {
            log::info!(
                "[cache] lightmap_layer {}",
                if partition.is_some() { "hit" } else { "miss" }
            );
        }
        if let Some(partition) = &partition {
            if let Some(reach) = self.reach {
                ReachTally::add(&reach.tally.partitions_loaded, 1);
            }
            self.entries.lights[light]
                .hits
                .fetch_add(1, Ordering::Relaxed);
            self.control
                .advance_cached(self.layer_tiles[target_layer as usize]);
            self.inspect(item, partition);
        }
        partition
    }

    fn plan_charts(&self, item: usize) -> Vec<usize> {
        let (layer, light) = self.items.get(item);
        // Planning and the coverage cull read the light's reach tier, as
        // its partition key does.
        let map_light = self.layer_lights[light].tiered();
        let chart_cull = self.exact_skips.chart_cull;
        let reached = self.admission.chart_reach().reached(map_light, layer);
        #[cfg(test)]
        let reached: Vec<usize> = reached.collect();
        #[cfg(test)]
        let in_range = reached.len();
        let planned: Vec<usize> = reached
            .into_iter()
            // Range alone keeps many pairs that light no texel; the coverage
            // cull drops those whose direct term is zero at every texel.
            .filter(|&chart| !chart_cull || chart_may_cover(map_light, &self.shared.charts[chart]))
            .collect();
        #[cfg(test)]
        if let Some(stats) = self.exact_skips.stats {
            stats.add_dropped_pairs(in_range - planned.len());
        }
        // The baseline read is cache I/O, outside any permit, before the
        // item's chart walks start.
        if !planned.is_empty()
            && let Some(baseline) = self.light_baseline(light)
        {
            self.take_baseline_charts(item, &baseline);
        }
        // A culled chart bakes no texel, so it completes here.
        let planned_tiles = tiles_of(self.shared, planned.iter().copied());
        self.control
            .advance_cached(self.layer_tiles[layer as usize] - planned_tiles);
        planned
    }

    fn bake_chart(&self, item: usize, chart: usize) -> ChartRecords {
        let (_layer, light) = self.items.get(item);
        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_chart {
            hook(light, _layer, chart);
        }
        let entry = &self.layer_lights[light];
        if let Some(reach) = self.reach {
            ReachTally::add(&reach.tally.pairs_walked, 1);
        }
        let stored = self
            .diffs()
            .get_mut(&item)
            .and_then(|diff| diff.charts.remove(&(chart as u32)));
        let had_records = stored.is_some();
        let light_baseline = self.light_baseline(light);
        let baseline =
            stored
                .as_ref()
                .zip(light_baseline.as_deref())
                .map(|(records, light_baseline)| ChartBaseline {
                    records,
                    changed: &light_baseline.changed,
                });
        // The walk traces to the light's reach tier; the remap drops what
        // lies past its exact reach.
        let walk = lightmap_layer::bake_chart_records(
            entry.tiered(),
            self.shared,
            chart,
            self.bvh,
            self.primitives,
            self.geometry,
            self.args.soft_shadow_samples,
            self.penumbra_floor,
            self.embedded_emitters.is_embedded(entry.source_index),
            self.exact_skips,
            &self.shaft_scene,
            self.reach.and_then(|reach| reach.walk(light)),
            baseline,
            self.control,
        );
        let state = &self.entries.lights[light];
        state.retraced.fetch_add(walk.retraced, Ordering::Relaxed);
        state.copied.fetch_add(walk.copied, Ordering::Relaxed);
        // A chart its baseline holds under another frame traced with no
        // triangle changed: the cost lines name it apart from the changed set.
        if !had_records
            && walk.retraced > 0
            && let (Some(baseline), Some((_, keys))) = (&light_baseline, self.reads_cache())
        {
            let id = keys.context.chart_id(chart as u32);
            if baseline.reframes(id, keys.context.chart_frame(chart as u32)) {
                state
                    .reframed
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(id);
            }
        }
        if let Some(diff) = self.diffs().get_mut(&item) {
            diff.retraced += walk.retraced;
        }
        #[cfg(test)]
        if let Some(probe) = &self.retrace_probe {
            probe.record(entry.source_index, chart, &walk.retraced_locals);
        }
        walk.records
    }

    fn finish(
        &self,
        item: usize,
        charts: Vec<(usize, ChartRecords)>,
    ) -> lightmap_layer::LightmapLayer {
        let (target_layer, light) = self.items.get(item);
        let entry = &self.layer_lights[light];
        if let Some(reach) = self.reach {
            ReachTally::add(&reach.tally.partitions_baked, 1);
        }
        let diff = self.diffs().remove(&item);
        let state = &self.entries.lights[light];
        let counter = match &diff {
            Some(diff) if diff.retraced == 0 => &state.copied_partitions,
            _ => &state.walked_partitions,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        let mut by_face: HashMap<usize, ChartRecords> = charts.into_iter().collect();
        let partition = match self.cache.zip(self.keys) {
            Some((cache, keys)) => {
                let partition_key = keys.lights[light].partitions[target_layer as usize]
                    .as_ref()
                    .expect("a baked layer has a partition key");
                // Every chart the key lists, in its order; a culled chart
                // stores no record.
                let stored: Vec<StoredChart> = partition_key
                    .charts
                    .iter()
                    .map(|&face| StoredChart {
                        id: keys.context.chart_id(face),
                        frame: keys.context.chart_frame(face),
                        records: by_face.remove(&(face as usize)).unwrap_or_default(),
                    })
                    .collect();
                #[cfg(test)]
                if let Some(hook) = &self.hooks.before_put {
                    hook(light, target_layer);
                }
                cache.put(&partition_key.cache_key(), &encode_partition(&stored));
                if let Some(verdicts) = self.verdicts {
                    verdicts.settle(cache, light, target_layer, &partition_key.input, &stored);
                }
                assemble_layer(
                    entry.light,
                    self.shared,
                    target_layer,
                    stored
                        .iter()
                        .zip(&partition_key.charts)
                        .map(|(chart, &face)| (face as usize, chart.records.texels.as_slice())),
                )
            }
            None => {
                let mut faces: Vec<usize> = by_face.keys().copied().collect();
                faces.sort_unstable();
                assemble_layer(
                    entry.light,
                    self.shared,
                    target_layer,
                    faces
                        .iter()
                        .map(|face| (*face, by_face[face].texels.as_slice())),
                )
            }
        };
        self.inspect(item, &partition);
        partition
    }
}
