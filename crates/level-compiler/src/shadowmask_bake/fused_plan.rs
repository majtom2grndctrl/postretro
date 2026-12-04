// The fused shadowmask plan: section, cut-estimate and per-layer memos resolved before the walk, and the fill it feeds.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use std::collections::HashMap;
use std::time::{Duration, Instant};

use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::shadowmask_atlas::{ShadowmaskAtlasSection, ShadowmaskOwnerBounds};

use super::cut_groups::{CutGroups, bake_cut_groups_with_a_miss, cut_layers};
use super::eligibility::EligibleLight;
use super::fill::{FillParts, OwnershipFill};
use super::layer_memo::{
    self, LayerKeyInputs, LayerOutcome, ShadowmaskLayerKeys, shadowmask_layer_keys,
};
use super::memo::{cache_shadowmask_section, read_shadowmask_memo, shadowmask_atlas_input_hash};
use super::ownership::OwnerReport;
#[cfg(test)]
use super::raw::RawFillProbe;
#[cfg(test)]
use super::{CUT_ESTIMATE_OVERRIDE, apply_cut_estimate_override};
use super::{
    EstimateScene, EstimateStats, SHADOWMASK_ATLAS_STAGE_ID, SHADOWMASK_ATLAS_STAGE_VERSION,
    ShadowmaskBakeError, estimate, estimate_memo, ownership,
};
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::lightmap_bake::CutParent;
#[cfg(test)]
use crate::lightmap_layer::{ConsumeProbe, ConsumeStep};
use crate::lightmap_layer::{LayerCharts, LightmapLayer, SharedAtlas};

/// Shadowmask state prepared before the fused lightmap walk. A memo hit, or a
/// level with nothing to own, carries its finished outcome and requests no
/// partitions. A miss owns a fill that ranks each eligible light's partition
/// while the lightmap fold still has it resident, on every layer its layer
/// memo did not serve.
pub(crate) struct FusedShadowmaskPlan<'a> {
    outcome: Option<(Option<ShadowmaskAtlasSection>, OwnerReport)>,
    fill: Option<OwnershipFill<'a>>,
    eligible_by_source: HashMap<usize, EligibleLight<'a>>,
    cache_write: Option<(&'a StageCache, CacheKey)>,
    /// Each layer's memo key, with a cache, for the layers the fill bakes.
    layer_keys: Option<ShadowmaskLayerKeys>,
    /// The cut faces, for naming a stored drop's cut and a drop's layer.
    cut_parents: Vec<CutParent>,
    control: &'a BakeControl,
    estimate: EstimateStats,
    work_elapsed: Duration,
    #[cfg(test)]
    consume_probe: Option<ConsumeProbe>,
}

impl FusedShadowmaskPlan<'_> {
    /// Whether the fill still needs light `source_index`'s partition on
    /// `layer`: an eligible light, on a layer no memo served.
    pub(crate) fn needs(&self, source_index: usize, layer: u32) -> bool {
        self.fill.as_ref().is_some_and(|fill| !fill.serves(layer))
            && self.eligible_by_source.contains_key(&source_index)
    }

    /// `charts` holds the pass's current layer index; an eligible light's
    /// partition walks its layer there at most once, shared with the fold.
    /// Unless `visible` (the partition holds a visible record), it is not
    /// filled: its records quantize to zero, so it ranks into no face, and a
    /// cut owner's writes of zero land on its own channel of a zeroed layer.
    /// Its layer still advances and its progress unit still completes.
    pub(crate) fn consume_partition(
        &mut self,
        source_index: usize,
        partition: &LightmapLayer,
        visible: bool,
        shared: &SharedAtlas<'_>,
        charts: &mut LayerCharts,
    ) {
        let Some(fill) = self.fill.as_mut() else {
            return;
        };
        if fill.serves(partition.target_layer) {
            return;
        }
        let started = Instant::now();
        // Every item advances the layer, including a source that cannot own.
        fill.advance_layer(partition.target_layer, shared);
        let Some(light) = self.eligible_by_source.get(&source_index) else {
            self.work_elapsed += started.elapsed();
            return;
        };
        #[cfg(test)]
        if let Some(probe) = &self.consume_probe {
            let step = if visible {
                ConsumeStep::Filled
            } else {
                ConsumeStep::FillSkipped
            };
            probe.record(step, source_index, partition);
        }
        if visible {
            let index = charts.ensure(partition.target_layer, shared);
            fill.consume(light, partition, shared, index);
        }
        // Ranking a partition into owners is work this build ran, whether
        // the lightmap traced the partition or served it.
        self.control.advance_fresh(1);
        self.work_elapsed += started.elapsed();
    }

    /// `--dump-chart-texels`: record each owned chart's mask texels as its
    /// block is encoded. A memo hit or a level with nothing to own records
    /// nothing.
    pub(crate) fn attach_chart_dump(&mut self, writer: crate::chart_dump::SharedDumpWriter) {
        if let Some(fill) = self.fill.as_mut() {
            fill.chart_dump = Some(crate::chart_dump::capture::MaskCapture::new(writer));
        }
    }

    #[cfg(test)]
    pub(crate) fn set_consume_probe(&mut self, probe: Option<ConsumeProbe>) {
        self.consume_probe = probe;
    }

    #[cfg(test)]
    pub(crate) fn set_raw_fill_probe(&mut self, probe: Option<RawFillProbe>) {
        if let (Some(fill), Some(probe)) = (&mut self.fill, probe) {
            fill.set_raw_fill_probe(probe);
        }
    }

    #[cfg(test)]
    pub(crate) fn raw_fill_live_bytes(&self) -> usize {
        self.fill.as_ref().map_or(0, |fill| fill.probe.live())
    }

    /// Finish the owner section. `live` says whether a light, by source
    /// index, is live on a layer under the verdicts this build settled: each
    /// baked layer's memo files under the key they re-build.
    pub(crate) fn finish(
        mut self,
        shared: &SharedAtlas<'_>,
        live: &dyn Fn(usize, u32) -> bool,
    ) -> FusedShadowmaskOutput {
        let started = Instant::now();
        let (section, report) = match (self.outcome.take(), self.fill.take()) {
            (Some(outcome), _) => outcome,
            (None, Some(fill)) => {
                let served: Vec<bool> = self.layer_keys.as_ref().map_or_else(Vec::new, |keys| {
                    (0..keys.layers.len() as u32)
                        .map(|layer| fill.serves(layer))
                        .collect()
                });
                let parts = fill.finish(shared);
                if let (Some((cache, _)), Some(keys)) = (&self.cache_write, &self.layer_keys) {
                    Self::write_layer_memos(
                        keys,
                        &self.cut_parents,
                        cache,
                        &parts,
                        &served,
                        shared,
                        live,
                    );
                }
                let section = parts.any_owner.then_some(parts.section);
                if let Some((cache, key)) = self.cache_write.take() {
                    cache_shadowmask_section(cache, &key, section.as_ref(), &parts.report);
                }
                self.control.advance_fresh(1);
                (section, parts.report)
            }
            (None, None) => (None, OwnerReport::default()),
        };
        self.work_elapsed += started.elapsed();
        FusedShadowmaskOutput {
            section,
            report,
            estimate: self.estimate,
            elapsed: self.work_elapsed,
        }
    }

    /// Write each baked layer's memo: its faces' owners and offsets, its
    /// blocks, and the drops and demand reported on it, under the key the
    /// settled verdicts re-build.
    fn write_layer_memos(
        keys: &ShadowmaskLayerKeys,
        cut_parents: &[CutParent],
        cache: &StageCache,
        parts: &FillParts,
        served: &[bool],
        shared: &SharedAtlas<'_>,
        live: &dyn Fn(usize, u32) -> bool,
    ) {
        let cut_last: HashMap<u32, u32> = cut_parents
            .iter()
            .map(|cut| {
                (
                    cut.faces.start as u32,
                    *cut_layers(cut, shared)
                        .last()
                        .expect("a cut has a sub-face"),
                )
            })
            .collect();
        let mut drops: Vec<Vec<ownership::OwnerDrop>> = vec![Vec::new(); keys.layers.len()];
        for drop in &parts.report.drops {
            let layer = match drop.site {
                ownership::DropSite::Face(face) => shared.placements[face as usize].layer,
                ownership::DropSite::CutFace { first_face, .. } => cut_last[&first_face],
            };
            drops[layer as usize].push(*drop);
        }
        let settled = keys.keys_with(live);
        for (layer, ((memo, key), drops)) in keys.layers.iter().zip(&settled).zip(drops).enumerate()
        {
            if served[layer] {
                continue;
            }
            memo.write(
                key,
                cache,
                &LayerOutcome {
                    section: &parts.section,
                    identity_blocks: parts.layer_identity[layer],
                    demand: parts.layer_demand[layer],
                    drops,
                },
                cut_parents,
            );
        }
    }
}

pub(crate) struct FusedShadowmaskOutput {
    pub(crate) section: Option<ShadowmaskAtlasSection>,
    pub(crate) report: OwnerReport,
    pub(crate) estimate: EstimateStats,
    pub(crate) elapsed: Duration,
}

/// Probe the whole shadowmask memo and, on a miss, set up the owner fill the
/// fused walk ranks partitions into. A miss resolves the cut-face estimate
/// here (each cut face from its memo or traced), then probes each layer's
/// memo; the fill bakes only the layers none served. Nothing else is traced.
///
/// `layer_input_hash` derives a partition hash from its source index and layer
/// for the whole-section key. It is called only when caching, without
/// retaining a light-by-layer matrix. `layer_inputs` keys the per-layer and
/// estimate memos; present with a cache. `read_memo` false skips the section
/// memo probe and `read_layers` the per-layer and estimate probes, keeping
/// every write: a chart dump composes the section so it can read the
/// encoder's input.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_fused_shadowmask<'a>(
    eligible: Vec<EligibleLight<'a>>,
    layer_input_hash: &impl Fn(usize, u32) -> [u8; 32],
    layer_inputs: Option<&LayerKeyInputs<'_>>,
    static_spec_light_count: usize,
    layer_count: u32,
    shared: &SharedAtlas<'_>,
    scene: &EstimateScene<'_>,
    codec: BlockCodec,
    cache: Option<&'a StageCache>,
    read_memo: bool,
    read_layers: bool,
    control: &'a BakeControl,
) -> Result<FusedShadowmaskPlan<'a>, ShadowmaskBakeError> {
    let started = Instant::now();
    let finished = |outcome, eligible_by_source| FusedShadowmaskPlan {
        outcome: Some(outcome),
        fill: None,
        eligible_by_source,
        cache_write: None,
        layer_keys: None,
        cut_parents: Vec::new(),
        control,
        estimate: EstimateStats::default(),
        work_elapsed: started.elapsed(),
        #[cfg(test)]
        consume_probe: None,
    };
    // No eligible light, or no placed chart, means nothing to own. The empty-
    // geometry atlas is 1×1 and would otherwise fail the alignment check.
    if eligible.is_empty() || shared.placements.is_empty() {
        control.publish_total(0);
        return Ok(finished((None, OwnerReport::default()), HashMap::new()));
    }
    if !shared.atlas_width.is_multiple_of(4) || !shared.atlas_height.is_multiple_of(4) {
        return Err(ShadowmaskBakeError::MisalignedAtlas {
            width: shared.atlas_width,
            height: shared.atlas_height,
        });
    }
    let bounds = ShadowmaskOwnerBounds {
        face_count: shared.charts.len() as u32,
        static_spec_light_count: static_spec_light_count as u32,
    };
    let section_key = cache.map(|_| {
        let input_hash = shadowmask_atlas_input_hash(
            &eligible,
            layer_input_hash,
            shared.charts.len(),
            shared.atlas_width,
            shared.atlas_height,
            layer_count,
            &estimate::estimate_params(scene.cut_parents),
            crate::ray_traversal::TRACER_EPOCH,
            CodecIdentity::current(codec),
        );
        // A test's estimate override is an input the section holds.
        #[cfg(test)]
        let input_hash = match CUT_ESTIMATE_OVERRIDE.with(std::cell::Cell::get) {
            Some((cut, channel)) => *blake3::Hasher::new()
                .update(&input_hash)
                .update(&(cut as u64).to_le_bytes())
                .update(&(channel as u64).to_le_bytes())
                .finalize()
                .as_bytes(),
            None => input_hash,
        };
        CacheKey::new(
            SHADOWMASK_ATLAS_STAGE_ID,
            SHADOWMASK_ATLAS_STAGE_VERSION,
            &input_hash,
        )
    });
    // One unit per eligible partition the walk ranks, one per cut face's
    // owner estimate (the grain its memo re-traces at), plus the encode.
    let total = eligible
        .len()
        .saturating_mul(layer_count as usize)
        .saturating_add(scene.cut_parents.len())
        .saturating_add(1);
    control.publish_total(total);
    let eligible_by_source: HashMap<usize, EligibleLight<'a>> = eligible
        .iter()
        .map(|light| (light.source_index, *light))
        .collect();
    let memo = cache.zip(layer_inputs);
    let layer_keys = |owners: &[ownership::FaceChannels], inputs: &LayerKeyInputs<'_>| {
        shadowmask_layer_keys(
            &eligible,
            inputs,
            shared,
            scene.cut_parents,
            owners,
            CutGroups::new(scene.cut_parents, shared, layer_count),
            layer_count,
            codec,
        )
    };

    if let (Some(cache), Some(key)) = (cache, section_key.as_ref()) {
        if let Some(section_memo) = read_memo
            .then(|| read_shadowmask_memo(cache, key, shared, bounds))
            .flatten()
        {
            log::info!("[cache] shadowmask_atlas hit");
            // The memo stands in for the per-layer and cut-face estimate
            // memos and the eligible partitions it summarizes; the next prune
            // must keep them as the fallback for an edit. An estimate memo
            // gone missing leaves its layers' keys unknown, and nothing is
            // traced to recover them.
            if let Some((cache, inputs)) = memo
                && let Some(estimates) = estimate_memo::resolve_cut_estimates(
                    scene.cut_parents,
                    &eligible,
                    shared,
                    scene,
                    Some((cache, inputs.context)),
                    true,
                    false,
                    control,
                )
            {
                #[cfg(test)]
                let mut estimates = estimates;
                #[cfg(test)]
                apply_cut_estimate_override(&mut estimates.owners);
                let keys = layer_keys(&estimates.owners, inputs);
                for (layer, key) in keys.probe.iter().enumerate() {
                    cache.mark_used(key);
                    keys.mark_partitions_used(cache, layer as u32);
                }
            }
            control.governor().checkpoint();
            control.advance_cached(total);
            return Ok(finished(
                (section_memo.section, section_memo.report),
                eligible_by_source,
            ));
        }
        log::info!("[cache] shadowmask_atlas miss");
    }

    let estimates = estimate_memo::resolve_cut_estimates(
        scene.cut_parents,
        &eligible,
        shared,
        scene,
        memo.map(|(cache, inputs)| (cache, inputs.context)),
        read_layers,
        true,
        control,
    )
    .expect("a traced estimate resolves every cut face");
    control.advance_fresh(estimates.stats.cut_faces);
    control.advance_cached(scene.cut_parents.len() - estimates.stats.cut_faces);
    #[cfg(test)]
    let mut estimates = estimates;
    #[cfg(test)]
    apply_cut_estimate_override(&mut estimates.owners);
    let layer_keys: Option<ShadowmaskLayerKeys> =
        memo.map(|(_, inputs)| layer_keys(&estimates.owners, inputs));
    // Probe each layer's memo. A cut face's exact counts sum over every
    // layer it spans, so a layer that misses re-bakes its whole cut group:
    // no cut is ever split between a memo and the fill.
    let mut hits: Vec<Option<layer_memo::ShadowmaskLayerHit>> =
        layer_keys.as_ref().map_or_else(Vec::new, |keys| {
            keys.layers
                .iter()
                .zip(&keys.probe)
                .map(|(layer, key)| {
                    let (cache, _) = memo.filter(|_| read_layers)?;
                    layer.read(key, cache, scene.cut_parents)
                })
                .collect()
        });
    if let Some(keys) = &layer_keys {
        bake_cut_groups_with_a_miss(&mut hits, keys.groups());
    }
    let mut fill = OwnershipFill::new(
        shared,
        layer_count,
        scene.cut_parents,
        estimates.owners,
        Some(control),
    )
    .with_codec(codec);
    for (layer, hit) in hits.into_iter().enumerate() {
        let Some(hit) = hit else {
            continue;
        };
        if let (Some((cache, _)), Some(keys)) = (memo, &layer_keys) {
            keys.mark_partitions_used(cache, layer as u32);
        }
        fill.serve_layer(layer as u32, hit);
        control.advance_cached(eligible.len());
    }
    Ok(FusedShadowmaskPlan {
        outcome: None,
        fill: Some(fill),
        eligible_by_source,
        cache_write: cache.zip(section_key),
        layer_keys,
        cut_parents: scene.cut_parents.to_vec(),
        control,
        estimate: estimates.stats,
        work_elapsed: started.elapsed(),
        #[cfg(test)]
        consume_probe: None,
    })
}
