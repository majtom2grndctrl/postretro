// Per-face owner shadowmask bake for owner-eligible static lights, fused into the lightmap walk.
// See: context/lib/build_pipeline.md §PRL (ShadowmaskAtlas ownership)

use std::collections::HashMap;
use std::time::{Duration, Instant};

use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_level_format::shadowmask_atlas::{
    SHADOWMASK_GROUP_COUNT, ShadowmaskAtlasSection, ShadowmaskOwnerBounds,
};

use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{CacheKey, StageCache};
use crate::geometry::GeometryResult;
use crate::lightmap_bake::{self, CutParent};
use crate::lightmap_layer::{LightmapLayer, SharedAtlas};

mod carry;
mod eligibility;
mod encode;
mod estimate;
mod estimate_memo;
mod fill;
mod layer_memo;
mod mask_layout;
mod memo;
mod metadata;
mod ownership;
mod raw;

pub(crate) use carry::{encode_scratch_bytes, maximum_cut_carry_bytes};
pub(crate) use eligibility::{
    EligibleLight, MAX_STATIC_SPEC_LIGHTS, owner_eligible_lights, static_spec_light_count,
};
use fill::*;
pub(crate) use layer_memo::LayerKeyInputs;
use layer_memo::{LayerOutcome, ShadowmaskLayerKey, cut_layers, shadowmask_layer_keys};
pub(crate) use memo::shadowmask_atlas_input_hash;
use memo::{cache_shadowmask_section, read_shadowmask_memo};
pub(crate) use metadata::metadata_bytes;
pub(crate) use ownership::{OwnerReport, log_owner_report};
use raw::RawFillBuffer;
pub(crate) use raw::RawFillProbe;

/// What the cut-face estimate traced on a miss; zero on a memo hit or with no
/// cut face.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct EstimateStats {
    pub(crate) cut_faces: usize,
    pub(crate) samples: usize,
    pub(crate) traces: usize,
    pub(crate) elapsed: Duration,
}

pub const SHADOWMASK_ATLAS_STAGE_ID: &str = "shadowmask_atlas";

/// Bump when the cached `ShadowmaskAtlas` bytes can change without a layer input
/// hash change: owner admission or ranking, raw-visibility quantization,
/// payload encoding (BC5 groups, per-block BC4 mode choice), chart-padding
/// fill, memo entry layout (the drop-report prefix), or
/// `ShadowmaskAtlasSection::to_bytes` payload semantics.
///
/// v5: `SMB6`, one pair of BC5 group planes per lightmap cell block.
///
/// v6: raw visibility follows the chart-local soft-visibility seeds.
///
/// v7: `SMB7` per-face owners ranked in the walk; the entry carries the drop
/// report.
///
/// v8: each owned channel's chart padding repeats its owner's dilated edge.
///
/// v9: `SMB8`, an all-zero plane has no blob.
///
/// v10: `SMB9`, each block's mask block holds only its owned charts, with
/// plane B a sub-rect and each owned face's mask offset in its owner entry.
///
/// v11: a chart may be stored transposed; its mask chart is copied turned
/// with it, and its padding dilates in the chart's own coordinates.
///
/// v12: each present plane is stored coded; the entry holds the stored form
/// and the key folds the codec identity.
pub const SHADOWMASK_ATLAS_STAGE_VERSION: u32 = 12;

/// The widest texture the two mask groups may span side by side: the pinned
/// device texture dimension. The residency dry run prices its rival layouts
/// against it (`SHADOWMASK_GROUP_COUNT` groups of one pool edge each); no
/// runtime pool layer is doubled. The bake's own 2W×H encode image is bounded
/// by the atlas dimension, not by this constant. The oversize-face cut and cell
/// packing bound every block by the pool layer edge, so the doubled width fits
/// by construction.
pub(crate) const MAX_SHADOWMASK_TEXTURE_WIDTH: u32 = lightmap_bake::MAX_ATLAS_DIMENSION;

const _: () =
    assert!(LIGHTMAP_POOL_LAYER_EDGE * SHADOWMASK_GROUP_COUNT <= MAX_SHADOWMASK_TEXTURE_WIDTH);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ShadowmaskBakeError {
    #[error(
        "shadowmask atlas dimensions {width}x{height} are not multiples of 4; \
         BC5 encodes 4x4 blocks and would truncate the payload"
    )]
    MisalignedAtlas { width: u32, height: u32 },
    #[error(
        "the level has {count} static spec lights, more than the {max} a shadowmask owner \
         index can name; make some of them dynamic or remove them"
    )]
    TooManyStaticSpecLights { count: usize, max: usize },
}

/// Fails before any lightmap bake work when the level's compact static
/// spec-light count overflows the u16 owner index.
pub(crate) fn check_owner_index_capacity(
    static_spec_light_count: usize,
) -> Result<(), ShadowmaskBakeError> {
    if static_spec_light_count > MAX_STATIC_SPEC_LIGHTS {
        return Err(ShadowmaskBakeError::TooManyStaticSpecLights {
            count: static_spec_light_count,
            max: MAX_STATIC_SPEC_LIGHTS,
        });
    }
    Ok(())
}

/// Fill checks the cooperative pause gate at this cadence without consuming a
/// governor permit; chart work and the cut-face estimate are the governed
/// parallel levels.
const SHADOWMASK_FILL_CHECKPOINT_TEXELS: usize = 1024;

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
    layer_keys: Vec<ShadowmaskLayerKey>,
    /// The cut faces, for naming a stored drop's cut and a drop's layer.
    cut_parents: Vec<CutParent>,
    control: &'a BakeControl,
    estimate: EstimateStats,
    work_elapsed: Duration,
}

impl FusedShadowmaskPlan<'_> {
    /// Whether the fill still needs light `source_index`'s partition on
    /// `layer`: an eligible light, on a layer no memo served.
    pub(crate) fn needs(&self, source_index: usize, layer: u32) -> bool {
        self.fill.as_ref().is_some_and(|fill| !fill.serves(layer))
            && self.eligible_by_source.contains_key(&source_index)
    }

    pub(crate) fn consume_partition(
        &mut self,
        source_index: usize,
        partition: &LightmapLayer,
        shared: &SharedAtlas<'_>,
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
        fill.consume(light, partition, shared);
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
    pub(crate) fn set_raw_fill_probe(&mut self, probe: Option<RawFillProbe>) {
        if let (Some(fill), Some(probe)) = (&mut self.fill, probe) {
            fill.set_raw_fill_probe(probe);
        }
    }

    #[cfg(test)]
    pub(crate) fn raw_fill_live_bytes(&self) -> usize {
        self.fill.as_ref().map_or(0, |fill| fill.probe.live())
    }

    pub(crate) fn finish(mut self, shared: &SharedAtlas<'_>) -> FusedShadowmaskOutput {
        let started = Instant::now();
        let (section, report) = match (self.outcome.take(), self.fill.take()) {
            (Some(outcome), _) => outcome,
            (None, Some(fill)) => {
                let served: Vec<bool> = (0..self.layer_keys.len() as u32)
                    .map(|layer| fill.serves(layer))
                    .collect();
                let parts = fill.finish(shared);
                if let Some((cache, _)) = self.cache_write {
                    self.write_layer_memos(cache, &parts, &served, shared);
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
    /// blocks, and the drops and demand reported on it.
    fn write_layer_memos(
        &self,
        cache: &StageCache,
        parts: &FillParts,
        served: &[bool],
        shared: &SharedAtlas<'_>,
    ) {
        let cut_last: HashMap<u32, u32> = self
            .cut_parents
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
        let mut drops: Vec<Vec<ownership::OwnerDrop>> = vec![Vec::new(); self.layer_keys.len()];
        for drop in &parts.report.drops {
            let layer = match drop.site {
                ownership::DropSite::Face(face) => shared.placements[face as usize].layer,
                ownership::DropSite::CutFace { first_face, .. } => cut_last[&first_face],
            };
            drops[layer as usize].push(*drop);
        }
        for (layer, (key, drops)) in self.layer_keys.iter().zip(drops).enumerate() {
            if served[layer] {
                continue;
            }
            key.write(
                cache,
                &LayerOutcome {
                    section: &parts.section,
                    identity_blocks: parts.layer_identity[layer],
                    demand: parts.layer_demand[layer],
                    drops,
                },
                &self.cut_parents,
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

/// What the cut-face estimate traces against: the walk's BVH, geometry and
/// area-sample count.
pub(crate) struct EstimateScene<'a> {
    pub(crate) cut_parents: &'a [CutParent],
    pub(crate) bvh: &'a bvh::bvh::Bvh<f32, 3>,
    pub(crate) primitives: &'a [BvhPrimitive],
    pub(crate) geometry: &'a GeometryResult,
    pub(crate) area_sample_count: u32,
    /// The walk's receiver-footprint switch (`LightmapConfig::penumbra_floor`).
    pub(crate) penumbra_floor: bool,
    /// The walk's embedded-emitter flags, by source index, so the estimate
    /// traces each light's texels as the walk does.
    pub(crate) embedded_emitters: &'a crate::texel_footprint::EmbeddedEmitters,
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
        layer_keys: Vec::new(),
        cut_parents: Vec::new(),
        control,
        estimate: EstimateStats::default(),
        work_elapsed: started.elapsed(),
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
                for layer in layer_keys(&estimates.owners, inputs) {
                    cache.mark_used(&layer.key);
                    layer.mark_partitions_used(cache);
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
    let layer_keys: Vec<ShadowmaskLayerKey> = memo
        .map(|(_, inputs)| layer_keys(&estimates.owners, inputs))
        .unwrap_or_default();
    // Probe each layer's memo. A cut face's exact counts sum over every
    // layer it spans, so a layer that misses re-bakes every layer sharing a
    // cut face with it: no cut is ever split between a memo and the fill.
    let mut hits: Vec<Option<layer_memo::ShadowmaskLayerHit>> = layer_keys
        .iter()
        .map(|layer| {
            let (cache, _) = memo.filter(|_| read_layers)?;
            layer.read(cache, scene.cut_parents)
        })
        .collect();
    if !hits.is_empty() {
        let mut baked: Vec<bool> = hits.iter().map(Option::is_none).collect();
        let spans: Vec<Vec<u32>> = scene
            .cut_parents
            .iter()
            .map(|cut| cut_layers(cut, shared))
            .collect();
        loop {
            let mut grew = false;
            for span in &spans {
                if span.iter().any(|&layer| baked[layer as usize])
                    && span.iter().any(|&layer| !baked[layer as usize])
                {
                    for &layer in span {
                        baked[layer as usize] = true;
                    }
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        for (hit, baked) in hits.iter_mut().zip(&baked) {
            if *baked {
                *hit = None;
            }
        }
        log::info!(
            "[cache] shadowmask layer: {} of {} layer(s) hit",
            hits.iter().filter(|hit| hit.is_some()).count(),
            hits.len()
        );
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
        if let Some((cache, _)) = memo {
            layer_keys[layer].mark_partitions_used(cache);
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
    })
}

/// Clear one channel of one cut face's resolved estimate on this thread's
/// bakes, after its memo: a test's way to change only the estimate.
#[cfg(test)]
pub(crate) fn override_cut_estimate(cut_channel: Option<(usize, usize)>) {
    CUT_ESTIMATE_OVERRIDE.with(|slot| slot.set(cut_channel));
}

#[cfg(test)]
fn apply_cut_estimate_override(owners: &mut [ownership::FaceChannels]) {
    if let Some((cut, channel)) = CUT_ESTIMATE_OVERRIDE.with(std::cell::Cell::get)
        && let Some(owners) = owners.get_mut(cut)
    {
        owners.clear(channel);
    }
}

#[cfg(test)]
thread_local! {
    static CUT_ESTIMATE_OVERRIDE: std::cell::Cell<Option<(usize, usize)>> =
        const { std::cell::Cell::new(None) };
    static LAST_RAW_FILL: std::cell::RefCell<Option<Vec<u8>>> = const {
        std::cell::RefCell::new(None)
    };
    static LAST_RAW_FILL_PROBE: std::cell::RefCell<RawFillProbe> = std::cell::RefCell::new(RawFillProbe::default());
    static RAW_FILL_LIVE_BYTES_AT_CACHE_WRITE: std::cell::Cell<Option<usize>> = const {
        std::cell::Cell::new(None)
    };
    static SHADOWMASK_OUTPUT_ALLOCATION_COUNT: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
    static SHADOWMASK_STREAMED_CACHE_WRITE_COUNT: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
    static ESTIMATE_TRACE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LAST_MASK_LAYOUTS: std::cell::RefCell<Option<Vec<MaskBlockSnapshot>>> = const {
        std::cell::RefCell::new(None)
    };
}

/// One block's mask as it went to BC5: its id, layout and raw RGBA image.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct MaskBlockSnapshot {
    pub(crate) block: u32,
    pub(crate) layout: mask_layout::MaskBlockLayout,
    pub(crate) image: Vec<u8>,
}

#[cfg(test)]
fn record_mask_layouts(snapshots: Vec<MaskBlockSnapshot>) {
    LAST_MASK_LAYOUTS.with(|last| *last.borrow_mut() = Some(snapshots));
}

/// Every block's mask layout and image from the last fill finished on this
/// thread, in block order.
#[cfg(test)]
pub(crate) fn take_last_mask_layouts() -> Vec<MaskBlockSnapshot> {
    let mut snapshots = LAST_MASK_LAYOUTS
        .with(|last| last.borrow_mut().take())
        .expect("a shadowmask fill must have finished on this thread");
    snapshots.sort_by_key(|snapshot| snapshot.block);
    snapshots
}

/// Adds the visibility evaluations one cut-face estimate traced. Called on the
/// thread that ran the estimate, after its workers joined.
#[cfg(test)]
fn record_estimate_traces(traces: usize) {
    ESTIMATE_TRACE_COUNT.with(|count| count.set(count.get() + traces));
}

#[cfg(test)]
pub(crate) fn reset_estimate_trace_count() {
    ESTIMATE_TRACE_COUNT.with(|count| count.set(0));
}

/// Cut-face estimate visibility evaluations on this thread since the last
/// reset: zero when no estimate ran, a memo hit included.
#[cfg(test)]
pub(crate) fn estimate_trace_count() -> usize {
    ESTIMATE_TRACE_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
fn take_raw_fill_live_bytes_at_cache_write() -> Option<usize> {
    RAW_FILL_LIVE_BYTES_AT_CACHE_WRITE.with(std::cell::Cell::take)
}

/// Tests assert exact fill values on the raw masks the encoder consumed; BC4
/// reproduces only block endpoints exactly. The copy lives outside
/// `RawFillBuffer`, so the raw-fill residency counters exclude it.
#[cfg(test)]
fn record_raw_fill(raw: &[u8]) {
    LAST_RAW_FILL.with(|last| *last.borrow_mut() = Some(raw.to_vec()));
}

/// The last raw fill finished on this thread, or empty when a memo hit or an
/// unowned level encoded none.
#[cfg(test)]
pub(crate) fn take_last_raw_fill_if_any() -> Vec<u8> {
    LAST_RAW_FILL
        .with(|last| last.borrow_mut().take())
        .unwrap_or_default()
}

/// The last raw fill finished on this thread, left in place for a later
/// `take`.
#[cfg(test)]
pub(crate) fn peek_last_raw_fill() -> Vec<u8> {
    LAST_RAW_FILL
        .with(|last| last.borrow().clone())
        .expect("a shadowmask fill must have finished on this thread")
}

#[cfg(test)]
pub(crate) fn take_last_raw_fill() -> Vec<u8> {
    LAST_RAW_FILL
        .with(|last| last.borrow_mut().take())
        .expect("a shadowmask fill must have finished on this thread")
}

/// Allocates the pre-encode raw fill, initialized occluded: an owned channel
/// reads zero on every chart-interior texel its owner wrote nothing to, and
/// its padding later repeats that interior's edge.
fn allocate_shadowmask_raw_fill(data_len: usize, probe: &RawFillProbe) -> RawFillBuffer {
    #[cfg(test)]
    SHADOWMASK_OUTPUT_ALLOCATION_COUNT.with(|count| count.set(count.get() + 1));
    RawFillBuffer::new(vec![0; data_len], probe)
}

#[cfg(test)]
fn register_raw_fill_probe(probe: &RawFillProbe) {
    LAST_RAW_FILL_PROBE.with(|last| *last.borrow_mut() = probe.clone());
}

#[cfg(test)]
fn raw_fill_live_bytes() -> usize {
    LAST_RAW_FILL_PROBE.with(|last| last.borrow().live())
}

#[cfg(test)]
pub(crate) fn reset_shadowmask_output_allocation_count() {
    SHADOWMASK_OUTPUT_ALLOCATION_COUNT.with(|count| count.set(0));
}

/// Section payload allocations on this thread: a raw fill, or the encoded
/// payload of an empty section, which has no raw fill.
#[cfg(test)]
pub(crate) fn shadowmask_output_allocation_count() -> usize {
    SHADOWMASK_OUTPUT_ALLOCATION_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
fn reset_shadowmask_streamed_cache_write_count() {
    SHADOWMASK_STREAMED_CACHE_WRITE_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
fn shadowmask_streamed_cache_write_count() -> usize {
    SHADOWMASK_STREAMED_CACHE_WRITE_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
