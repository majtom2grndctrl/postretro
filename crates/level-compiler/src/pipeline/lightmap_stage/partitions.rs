// The fused walk's partition source: each (layer, light) partition loaded by its
// key, rebuilt from the light's baseline by the warm diff, or baked, with chart culls.
// See: context/lib/build_pipeline.md §Build Cache

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use bvh::bvh::Bvh;
use glam::Vec3;

use crate::Args;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_layer::{
    self, ExactSkips, ShaftScene, SharedAtlas, chart_texel_bounds, chart_tile_count,
    light_may_reach,
};
use crate::texel_footprint::EmbeddedEmitters;

#[cfg(test)]
use super::PartitionHooks;
use super::PartitionWindow;
use super::inert_verdicts::InertVerdicts;
use super::layer_items::LayerItems;
use super::light_entries::{LightEntries, StageKeys};
use super::mover_gate::MoverGateDetector;
use super::reach::StageReach;
use super::texel_steps::StepDetector;

mod baseline;
mod source;

use baseline::ItemDiff;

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
}
