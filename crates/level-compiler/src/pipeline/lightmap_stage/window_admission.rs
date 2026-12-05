// Byte-budgeted admission for the partition window: item costs, the share, the overrun report.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Working-set gate)

use std::mem::size_of;

use glam::Vec3;

use super::light_tier::LayerLight;
use crate::cache::StageCache;
use crate::chart_raster::ChartPlacement;
use crate::lightmap_bake::Chart;
use crate::lightmap_layer::{self, ChartRecords, chart_texel_bounds, light_may_reach};

/// One resident light partition, per padded texel of the charts its light
/// may reach on its layer: two copies of at most 8 bytes per texel. Each
/// copy holds at most one 8-byte record per interior texel: a chart walk
/// reserves its chart's interior texels once, a cache payload and its
/// decoded records are sized exactly, and `assemble_layer` reserves the
/// summed record count, so none grows by doubling. At most two copies are
/// live at once: the walked records beside the encoded payload while a miss
/// is put, the read payload beside its decoded records on a hit, then the
/// records beside the assembled partition on every path, with or without a
/// cache. The padding texels, charged but never recorded, cover each chart's
/// payload header and its tile verdicts held twice; the cache's file buffer
/// and coder are slot costs.
const PARTITION_BYTES_PER_TEXEL: u64 = 2 * size_of::<lightmap_layer::LayerTexel>() as u64;
/// Per planned chart of an item: its in-flight slot and its spawned task.
const CHART_SLOT_BYTES: u64 = (size_of::<Option<(usize, ChartRecords)>>() + 192) as u64;
/// Per item, beside its records: the window's bookkeeping (its ready-set
/// node, in-flight slot list and counter, the partition header, a warm
/// diff's entry).
const ITEM_BOOKKEEPING_BYTES: u64 = 1024;

/// Each bake layer's charts and each chart's padded texel bounds, built once
/// per stage: the range-only reach a partition plans from, which the
/// partition key's chart set reads too, so it never depends on the cache.
pub(super) struct ChartReach<'a> {
    charts: &'a [Chart],
    /// Each bake layer's charts in placement order.
    layer_charts: Vec<Vec<usize>>,
    /// Padded world bounds of each chart's texels; `None` for a chart with
    /// no texels, which no light reaches.
    chart_bounds: Vec<Option<(Vec3, Vec3)>>,
    /// Each layer's charts' bounds joined: a light whose range misses it
    /// reaches none of the layer's charts, since the range test is monotone
    /// in the box.
    layer_bounds: Vec<Option<(Vec3, Vec3)>>,
}

impl<'a> ChartReach<'a> {
    pub(super) fn new(charts: &'a [Chart], placements: &[ChartPlacement], layers: u32) -> Self {
        let mut layer_charts = vec![Vec::new(); layers as usize];
        for (face, placement) in placements.iter().enumerate() {
            layer_charts[placement.layer as usize].push(face);
        }
        let chart_bounds: Vec<_> = charts.iter().map(chart_texel_bounds).collect();
        let layer_bounds = layer_charts
            .iter()
            .map(|charts| {
                charts
                    .iter()
                    .filter_map(|&chart| chart_bounds[chart])
                    .reduce(|(min, max), (chart_min, chart_max)| {
                        (min.min(chart_min), max.max(chart_max))
                    })
            })
            .collect();
        Self {
            charts,
            layer_charts,
            chart_bounds,
            layer_bounds,
        }
    }

    /// Every chart on `layer`, in placement order.
    pub(super) fn layer_charts(&self, layer: u32) -> &[usize] {
        &self.layer_charts[layer as usize]
    }

    pub(super) fn chart_bounds(&self, chart: usize) -> Option<(Vec3, Vec3)> {
        self.chart_bounds[chart]
    }

    /// The charts on `layer` that `light`'s range may reach, in placement
    /// order.
    pub(super) fn reached<'s>(
        &'s self,
        light: &'s crate::map_data::MapLight,
        layer: u32,
    ) -> impl Iterator<Item = usize> + 's {
        let charts: &[usize] = if light_may_reach(light, self.layer_bounds[layer as usize]) {
            &self.layer_charts[layer as usize]
        } else {
            &[]
        };
        charts
            .iter()
            .copied()
            .filter(move |&chart| light_may_reach(light, self.chart_bounds[chart]))
    }
}

/// The largest predicted item: its cost, layer and layer-light position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LargestItem {
    pub(crate) bytes: u64,
    pub(crate) layer: u32,
    /// The light's position in the stage's layer-light list.
    pub(crate) light: usize,
    /// The light's entity source index, for its name.
    pub(crate) source_index: usize,
}

/// What the gate predicted, from allocation-free counts and the layout, the
/// same with or without a cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct WindowReport {
    pub(crate) budget: u64,
    /// The stage's other predicted terms: every term but the window.
    pub(crate) other_terms: u64,
    /// The window's share: the budget less the other terms, zero when they
    /// reach or pass it.
    pub(crate) share: u64,
    /// Every (layer, light) item's predicted cost, summed.
    pub(crate) total_item_bytes: u64,
    pub(crate) largest: Option<LargestItem>,
    /// Items whose predicted cost alone passes the share; each is admitted
    /// alone.
    pub(crate) over_share_items: u64,
}

impl WindowReport {
    /// The most the window may charge at once: its share, never more than
    /// every item, or its largest item where that alone passes the share.
    pub(crate) fn predicted_window(&self) -> u64 {
        let largest = self.largest.map_or(0, |largest| largest.bytes);
        largest.max(self.share.min(self.total_item_bytes))
    }

    pub(crate) fn predicted_total(&self) -> u64 {
        self.other_terms.saturating_add(self.predicted_window())
    }

    /// Whether the stage predicts to pass its budget: an item larger than the
    /// share, every item when the other terms alone reach the budget.
    pub(crate) fn overrun(&self) -> bool {
        self.predicted_total() > self.budget
    }
}

/// How the fused walk admits partitions: in fold order while the admitted
/// items' predicted costs fit the share, and always when none is admitted.
pub(crate) struct WindowAdmission<'a> {
    /// `None` when the stage bakes no texel: no item is ever admitted.
    reach: Option<ChartReach<'a>>,
    lights: &'a [LayerLight<'a>],
    /// Movers the mover light gate poses; each charges its in-flight tally
    /// per item.
    movers: u64,
    pub(crate) report: WindowReport,
}

impl<'a> WindowAdmission<'a> {
    /// Nothing to admit: the stage bakes no texel and predicts zero.
    pub(super) fn idle(budget: u64) -> Self {
        Self {
            reach: None,
            lights: &[],
            movers: 0,
            report: WindowReport {
                budget,
                share: budget,
                ..WindowReport::default()
            },
        }
    }

    /// Predict every (layer, light) item's cost and the window's share of
    /// `budget` beside `other_terms`. Surveys every item once, serially on
    /// the caller before the stage's first governed work: bookkeeping over
    /// the reached layers' charts, like listing the items. Keeps only the
    /// sum and the largest item, never a layer-by-light table.
    pub(super) fn new(
        reach: ChartReach<'a>,
        lights: &'a [LayerLight<'a>],
        movers: u64,
        other_terms: u64,
        budget: u64,
    ) -> Self {
        let share = budget.saturating_sub(other_terms);
        let mut admission = Self {
            reach: Some(reach),
            lights,
            movers,
            report: WindowReport {
                budget,
                other_terms,
                share,
                ..WindowReport::default()
            },
        };
        let mut survey = Survey::default();
        // Fold order: layer-major, lights in order within a layer.
        for layer in 0..admission.layer_count() {
            for (light, entry) in lights.iter().enumerate() {
                survey.add(
                    LargestItem {
                        bytes: admission.cost(layer, light),
                        layer,
                        light,
                        source_index: entry.source_index,
                    },
                    share,
                );
            }
        }
        admission.report.total_item_bytes = survey.total;
        admission.report.largest = survey.largest;
        admission.report.over_share_items = survey.over_share;
        admission
    }

    fn layer_count(&self) -> u32 {
        self.reach
            .as_ref()
            .map_or(0, |reach| reach.layer_charts.len() as u32)
    }

    /// The range-only chart reach, built when the stage bakes a texel.
    pub(super) fn chart_reach(&self) -> &ChartReach<'a> {
        self.reach
            .as_ref()
            .expect("a stage that walks partitions has a chart reach")
    }

    /// The window's share of the stage budget.
    pub(super) fn share(&self) -> u64 {
        self.report.share
    }

    /// Item `(layer, light)`'s predicted cost: its resident partition bytes
    /// over the charts its light's range may reach on the layer, and its
    /// per-slot costs. Reads only the light and the layout, so it is the
    /// same with or without a cache, and a partition that ends up empty or
    /// tiny still pays its slots.
    pub(super) fn cost(&self, layer: u32, light: usize) -> u64 {
        let reach = self.chart_reach();
        // The partition the walk plans, at the light's reach tier.
        let (texels, charts) = reach.reached(self.lights[light].tiered(), layer).fold(
            (0u64, 0u64),
            |(texels, charts), chart| {
                let shape = &reach.charts[chart];
                (
                    texels.saturating_add(
                        u64::from(shape.width_texels) * u64::from(shape.height_texels),
                    ),
                    charts + 1,
                )
            },
        );
        item_cost(
            texels,
            charts,
            self.movers,
            reach.layer_charts(layer).len() as u64,
        )
    }
}

/// An item's predicted cost over `texels` texels of `charts` reached charts,
/// with `movers` analysed movers, on a layer of `layer_charts` charts.
pub(super) fn item_cost(texels: u64, charts: u64, movers: u64, layer_charts: u64) -> u64 {
    PARTITION_BYTES_PER_TEXEL
        .saturating_mul(texels)
        .saturating_add(CHART_SLOT_BYTES.saturating_mul(charts))
        .saturating_add(slot_bytes(movers, layer_charts))
}

/// An item's costs beside its records: its bookkeeping, the cache's file
/// buffer and coder its get or put streams through, and, per analysed
/// mover, the gate's in-flight tally and block lists.
fn slot_bytes(movers: u64, layer_charts: u64) -> u64 {
    ITEM_BOOKKEEPING_BYTES
        .saturating_add(StageCache::stream_buffer_bytes(u64::MAX))
        .saturating_add(super::mover_gate::predicted_gate_item_bytes(
            movers,
            layer_charts,
        ))
}

/// The survey so far: summed cost, the largest item and the over-share
/// count. Items arrive in fold order, and a tie keeps the earlier item.
#[derive(Default)]
struct Survey {
    total: u64,
    largest: Option<LargestItem>,
    over_share: u64,
}

impl Survey {
    fn add(&mut self, item: LargestItem, share: u64) {
        self.total = self.total.saturating_add(item.bytes);
        self.over_share += u64::from(item.bytes > share);
        if self
            .largest
            .is_none_or(|largest| item.bytes > largest.bytes)
        {
            self.largest = Some(item);
        }
    }
}

/// Log the gate's verdict: admitted, or a predicted overrun naming the
/// largest item's light. Never refuses.
pub(super) fn log_window_report(
    report: &WindowReport,
    layer_count: u32,
    label: impl Fn(usize) -> String,
) {
    let total = report.predicted_total();
    let budget = report.budget;
    let other = report.other_terms;
    let share = report.share;
    if !report.overrun() {
        log::info!(
            "[Compiler] Lightmap working-set gate: predicted {total} bytes, budget {budget} bytes, {layer_count} packed bake layers, admitted: other terms {other} bytes, partition window share {share} bytes, largest partition {} bytes (--working-set-max-size)",
            report.largest.map_or(0, |largest| largest.bytes),
        );
        return;
    }
    let largest = report.largest.map_or_else(String::new, |largest| {
        format!(
            "; the largest, {} on bake layer {}, predicts {} bytes",
            label(largest.source_index),
            largest.layer,
            largest.bytes
        )
    });
    if other >= budget {
        log::warn!(
            "[Compiler] Lightmap working-set gate: predicted overrun of {total} bytes, budget {budget} bytes, {layer_count} packed bake layers: other terms {other} bytes reach the budget alone, so partitions are admitted one at a time{largest}; the stage completes (--working-set-max-size)",
        );
    } else {
        log::warn!(
            "[Compiler] Lightmap working-set gate: predicted overrun of {total} bytes, budget {budget} bytes, {layer_count} packed bake layers: other terms {other} bytes leave the partition window a share of {share} bytes, which {} partition(s) pass, each admitted alone{largest}; the stage completes (--working-set-max-size)",
            report.over_share_items,
        );
    }
}
