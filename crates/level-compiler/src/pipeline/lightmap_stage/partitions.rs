// The fused walk's partition source: each (layer, light) partition loaded by its
// key, rebuilt from the light's baseline by the warm diff, or baked, with chart culls.
// See: context/lib/build_pipeline.md §Build Cache

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

use bvh::bvh::Bvh;
use glam::Vec3;

use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_bake::light_is_dark;
use crate::lightmap_layer::{
    self, ChartBaseline, ChartRecords, ExactSkips, ReachTally, ShaftScene, SharedAtlas,
    StoredChart, assemble_layer, chart_may_cover, chart_texel_bounds, chart_tile_count,
    decode_partition, encode_partition, light_may_reach, partition_cache_key, records_fit,
};
use crate::texel_footprint::EmbeddedEmitters;

#[cfg(test)]
use super::PartitionHooks;
use super::PartitionWindow;
use super::inert_verdicts::InertVerdicts;
use super::light_entries::{LightBaseline, LightEntries, StageKeys};
use super::mover_gate::MoverGateDetector;
use super::reach::StageReach;
use super::texel_steps::StepDetector;
use super::window::PartitionSource;

/// Layer-major work: every (layer, light) pair, indexed without a
/// layer-by-light allocation, or a listed subset. A list is layer-major and
/// in light order within each layer, the fold order: a layer memo serves
/// some layers whole, and the re-read pass after a section memo hit reads
/// only what the shadowmask and the mover gate still need.
#[derive(Clone, Copy)]
pub(super) struct LayerItems<'a> {
    layers: u32,
    lights: usize,
    listed: Option<&'a [(u32, usize)]>,
}

impl<'a> LayerItems<'a> {
    pub(super) fn all(layers: u32, lights: usize) -> Self {
        Self {
            layers,
            lights,
            listed: None,
        }
    }

    pub(super) fn listed(listed: &'a [(u32, usize)]) -> Self {
        debug_assert!(listed.windows(2).all(|pair| pair[0] < pair[1]));
        Self {
            layers: 0,
            lights: 0,
            listed: Some(listed),
        }
    }

    pub(super) fn len(self) -> usize {
        match self.listed {
            Some(listed) => listed.len(),
            None => (self.layers as usize)
                .checked_mul(self.lights)
                .expect("admitted partition count fits address space"),
        }
    }

    pub(super) fn get(self, item: usize) -> (u32, usize) {
        assert!(item < self.len());
        match self.listed {
            Some(listed) => listed[item],
            None => ((item / self.lights) as u32, item % self.lights),
        }
    }
}

/// Exact legacy layer-major hash order, with no hash matrix.
pub(super) fn layer_hashes(
    prefixes: &[blake3::Hasher],
    layer_count: u32,
) -> impl ExactSizeIterator<Item = [u8; 32]> + '_ {
    let items = LayerItems::all(layer_count, prefixes.len());
    (0..items.len()).map(move |item| {
        let (layer, light) = items.get(item);
        lightmap_layer::LayerKeyContext::layer_hash(&prefixes[light], layer)
    })
}

/// A partition item's charts taken from its light's baseline, by face
/// index, and how many texels its walks re-traced.
#[derive(Default)]
struct ItemDiff {
    charts: HashMap<u32, ChartRecords>,
    retraced: u64,
}

/// The fused walk's partitions: one (layer, light) per item, loaded by its
/// key, rebuilt from the light's baseline, or baked, and written to the
/// per-light partition cache.
pub(super) struct LayerPartitions<'a> {
    args: &'a Args,
    cache: Option<&'a StageCache>,
    control: &'a BakeControl,
    geometry: &'a GeometryResult,
    bvh: &'a Bvh<f32, 3>,
    primitives: &'a [BvhPrimitive],
    shared: &'a SharedAtlas<'a>,
    layer_lights: &'a [&'a StaticBakedEntry<'a>],
    /// Every key of the bake; `None` without a cache.
    keys: Option<&'a StageKeys>,
    /// Per-light baselines and counts, shared by both passes.
    entries: &'a LightEntries,
    /// Each partition's inert verdict, settled as it loads or bakes; `None`
    /// without a cache.
    verdicts: Option<&'a InertVerdicts>,
    items: LayerItems<'a>,
    /// The bake's receiver-footprint switch (`LightmapConfig::penumbra_floor`).
    penumbra_floor: bool,
    /// Lights whose emitter reaches into geometry, by source index; their
    /// charts skip the all-clear probe early-out.
    embedded_emitters: &'a EmbeddedEmitters,
    /// The texel-step detector, on the pass that composes the lightmap; the
    /// re-read pass after a memo hit replays the memo's report.
    steps: Option<&'a StepDetector<'a>>,
    /// The mover light gate, for the lights its memo did not serve; on
    /// either pass.
    gate: Option<&'a MoverGateDetector<'a>>,
    /// Each bake layer's charts in placement order, built once.
    pub(super) layer_charts: Vec<Vec<usize>>,
    /// Each bake layer's shaft-cull tiles over its charts: what one
    /// (layer, light) partition counts in progress units.
    layer_tiles: Vec<usize>,
    /// Padded world bounds of each chart's texels; `None` for a chart with no
    /// texels.
    chart_bounds: Vec<Option<(Vec3, Vec3)>>,
    /// The exact skips this source takes: all of them, outside tests.
    exact_skips: ExactSkips,
    /// The shaft cull's map-wide terms, built inside its permit by the first
    /// chart walk that takes a shaft test and shared read-only by the rest; a
    /// pass of cache hits, or of suns alone, never builds it.
    shaft_scene: OnceLock<ShaftScene>,
    /// The reach cull and its tallies; `None` for a fixture without a tree.
    reach: Option<&'a StageReach<'a>>,
    /// Items rebuilding from a baseline, until they finish.
    diffs: Mutex<HashMap<usize, ItemDiff>>,
    #[cfg(test)]
    hooks: PartitionHooks,
    #[cfg(test)]
    retrace_probe: Option<super::RetraceProbe>,
}

/// The exact skips the stage takes: all of them, outside tests.
pub(super) fn stage_exact_skips(
    #[cfg_attr(not(test), allow(unused_variables))] window: &PartitionWindow,
) -> ExactSkips {
    #[cfg(not(test))]
    let exact_skips = ExactSkips::ON;
    #[cfg(test)]
    let exact_skips = window.exact_skips;
    exact_skips
}

/// Progress units over `charts`: their shaft-cull tiles.
pub(super) fn tiles_of(shared: &SharedAtlas<'_>, charts: impl Iterator<Item = usize>) -> usize {
    charts
        .map(|chart| chart_tile_count(&shared.charts[chart]))
        .sum()
}

/// The empty partition of a layer a light reaches nothing on.
fn empty_partition(shared: &SharedAtlas<'_>, target_layer: u32) -> lightmap_layer::LightmapLayer {
    lightmap_layer::LightmapLayer {
        atlas_width: shared.atlas_width,
        atlas_height: shared.atlas_height,
        layer_count: lightmap_layer::atlas_layer_count(shared),
        target_layer,
        texels: Vec::new(),
    }
}

impl<'a> LayerPartitions<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        args: &'a Args,
        cache: Option<&'a StageCache>,
        control: &'a BakeControl,
        geometry: &'a GeometryResult,
        bvh: &'a Bvh<f32, 3>,
        primitives: &'a [BvhPrimitive],
        shared: &'a SharedAtlas<'a>,
        layer_lights: &'a [&'a StaticBakedEntry<'a>],
        keys: Option<&'a StageKeys>,
        entries: &'a LightEntries,
        verdicts: Option<&'a InertVerdicts>,
        items: LayerItems<'a>,
        penumbra_floor: bool,
        embedded_emitters: &'a EmbeddedEmitters,
        steps: Option<&'a StepDetector<'a>>,
        gate: Option<&'a MoverGateDetector<'a>>,
        reach: Option<&'a StageReach<'a>>,
        window: &PartitionWindow,
    ) -> Self {
        let mut layer_charts = vec![Vec::new(); lightmap_layer::atlas_layer_count(shared) as usize];
        for (face_idx, placement) in shared.placements.iter().enumerate() {
            layer_charts[placement.layer as usize].push(face_idx);
        }
        let layer_tiles = layer_charts
            .iter()
            .map(|charts| tiles_of(shared, charts.iter().copied()))
            .collect();
        let chart_bounds = shared.charts.iter().map(chart_texel_bounds).collect();
        let exact_skips = stage_exact_skips(window);
        Self {
            args,
            cache,
            control,
            geometry,
            bvh,
            primitives,
            shared,
            layer_lights,
            keys: keys.filter(|_| cache.is_some()),
            entries,
            verdicts: verdicts.filter(|_| cache.is_some()),
            items,
            penumbra_floor,
            embedded_emitters,
            steps,
            gate,
            layer_charts,
            layer_tiles,
            chart_bounds,
            exact_skips,
            shaft_scene: OnceLock::new(),
            reach,
            diffs: Mutex::new(HashMap::new()),
            #[cfg(test)]
            hooks: window.hooks.clone(),
            #[cfg(test)]
            retrace_probe: window.retrace_probe.clone(),
        }
    }

    /// Whether this source reads cached partitions and baselines: with a
    /// cache, outside reach verify mode, which re-walks every culled pair.
    fn reads_cache(&self) -> Option<(&'a StageCache, &'a StageKeys)> {
        if self.reach.is_some_and(|reach| reach.verify) {
            return None;
        }
        self.cache.zip(self.keys)
    }

    fn diffs(&self) -> std::sync::MutexGuard<'_, HashMap<usize, ItemDiff>> {
        self.diffs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Run the step detector and the mover light gate over a baked or loaded
    /// partition: the same checks either way, so a cache hit reports what the
    /// bake did. Segment tests make them ray work, so they hold a permit.
    fn inspect(&self, item: usize, partition: &lightmap_layer::LightmapLayer) {
        let (layer, light) = self.items.get(item);
        let gate = self.gate.filter(|gate| gate.wants(light));
        if let Some(gate) = gate {
            gate.note_inspected(light);
        }
        if (self.steps.is_none() && gate.is_none()) || partition.texels.is_empty() {
            return;
        }
        let map_light = self.layer_lights[light].light;
        let reached = || {
            self.layer_charts[layer as usize]
                .iter()
                .copied()
                .filter(move |&chart| light_may_reach(map_light, self.chart_bounds[chart]))
        };
        let _permit = self.control.governor().enter();
        if let Some(steps) = self.steps {
            steps.detect(light, partition, reached());
        }
        if let Some(gate) = gate {
            gate.detect(
                light,
                partition,
                reached().map(|chart| (chart, self.chart_bounds[chart])),
            );
        }
    }

    /// The light's baseline, resolved on its first miss; `None` when it
    /// bakes whole, for want of one, past the dense-change threshold or for
    /// a flipped embedded-emitter flag.
    fn light_baseline(&self, light: usize) -> Option<Arc<LightBaseline>> {
        let (cache, keys) = self.reads_cache()?;
        self.entries
            .baseline(
                light,
                cache,
                keys,
                self.layer_lights[light],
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
    fn take_baseline_charts(&self, item: usize, baseline: &LightBaseline) {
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

impl PartitionSource for LayerPartitions<'_> {
    fn load(&self, item: usize) -> Option<lightmap_layer::LightmapLayer> {
        let (target_layer, light) = self.items.get(item);
        let entry = self.layer_lights[light];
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
        let layer_charts = &self.layer_charts[layer as usize];
        let map_light = self.layer_lights[light].light;
        let chart_cull = self.exact_skips.chart_cull;
        let reached = layer_charts
            .iter()
            .copied()
            .filter(|&chart| light_may_reach(map_light, self.chart_bounds[chart]));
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
        let entry = self.layer_lights[light];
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
        let walk = lightmap_layer::bake_chart_records(
            entry.light,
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
        let entry = self.layer_lights[light];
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
