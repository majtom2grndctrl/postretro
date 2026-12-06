//! Metadata retained or buffered by the fused walk, apart from texel payloads.
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Working-set gate)

use std::mem::size_of;

use super::light_tier::LayerLight;
use crate::light_namespaces::{AlphaLightsNs, StaticBakedLights};
use crate::lightmap_bake::PreparedAtlas;
use crate::map_data::ShadowType;

use super::light_entries::KEY_BATCH_WIDTH;

/// Counts read without allocating, before the gate. Keep them independent of
/// cache mode: uncached and memo-hit builds must have the same admission bound.
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::pipeline) struct MetadataCounts {
    pub(in crate::pipeline) static_lights: usize,
    pub(in crate::pipeline) layer_lights: usize,
    pub(in crate::pipeline) spec_lights: usize,
    pub(in crate::pipeline) eligible_lights: usize,
    pub(in crate::pipeline) primitives: usize,
    largest_light_input: usize,
    /// Every layer light's reach-tier view, priced for each light that may
    /// carry one (`light_tier::tier_view_bytes`).
    tier_view_bytes: u64,
    /// Movers the mover light gate poses; zero leaves the gate out.
    pub(in crate::pipeline) analysed_movers: usize,
}

impl MetadataCounts {
    pub(in crate::pipeline) fn new(
        static_lights: &StaticBakedLights<'_>,
        alpha_lights: &AlphaLightsNs<'_>,
        primitives: usize,
    ) -> Self {
        Self {
            static_lights: static_lights.len(),
            layer_lights: static_lights
                .entries()
                .iter()
                .filter(|entry| entry.light.shadow_type != ShadowType::Sdf)
                .count(),
            spec_lights: crate::shadowmask_bake::static_spec_light_count(alpha_lights),
            eligible_lights: static_lights
                .entries()
                .iter()
                .filter(|entry| {
                    entry.light.shadow_type == ShadowType::StaticLightMap && !entry.light.bake_only
                })
                .count(),
            primitives,
            // Postcard's fixed scalar fields fit inside MapLight's storage;
            // strings add their bytes and at most ten prefix bytes apiece.
            largest_light_input: static_lights
                .entries()
                .iter()
                .map(|entry| {
                    size_of::<crate::map_data::MapLight>()
                        .saturating_add(entry.light.carrier.len())
                        .saturating_add(10)
                        .saturating_add(entry.light.tags.iter().fold(0usize, |sum, tag| {
                            sum.saturating_add(tag.len()).saturating_add(10)
                        }))
                })
                .max()
                .unwrap_or(0),
            tier_view_bytes: static_lights
                .entries()
                .iter()
                .filter(|entry| entry.light.shadow_type != ShadowType::Sdf)
                .map(|entry| super::light_tier::tier_view_bytes(entry.light))
                .sum(),
            analysed_movers: 0,
        }
    }

    /// The counts with the mover light gate's analysed movers.
    pub(in crate::pipeline) fn with_movers(self, analysed_movers: usize) -> Self {
        Self {
            analysed_movers,
            ..self
        }
    }
}

/// Conservative std hash-table storage, including a resize's old table.
/// A 7/8-full, power-of-two table uses <16/7 buckets per live entry; its
/// preceding half-size table raises that to <24/7. Four buckets per entry
/// cover both, small-table rounding, and one control byte per bucket. The
/// fixed allowance covers both trailing control groups and alignment padding.
/// This deliberately prices the existing cache live-entry journal even on an
/// uncached bake; it is not the accepted warm memo payload-decode overhead.
pub(super) fn hash_table_bytes(entries: u64, entry_bytes: usize) -> u64 {
    if entries == 0 {
        return 0;
    }
    entries
        .saturating_mul(4)
        .saturating_mul(entry_bytes as u64 + 1)
        .saturating_add(128)
}

/// The stage's metadata terms, apart from texel payloads and the window's
/// per-item costs; none reads the budget or the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PredictedMetadata {
    /// Key building's [`KEY_BATCH_WIDTH`] lights in flight: their prefixes
    /// and reach-geometry scratch.
    pub(super) key_building: u64,
    pub(super) stage: u64,
    pub(super) cache: u64,
    pub(super) ownership: u64,
}

pub(super) fn predicted_metadata(
    prepared: &PreparedAtlas,
    counts: MetadataCounts,
) -> PredictedMetadata {
    let lights = counts.layer_lights as u64;
    let faces = prepared.charts.len() as u64;
    let layers = u64::from(prepared.layer_count);
    let blocks = prepared.layout.blocks.len() as u64;
    // Key building runs at its own fixed batch width, whatever the window.
    let key_workers = (KEY_BATCH_WIDTH as u64).min(lights);
    // Key workers gather/sort primitive references; three copies allow Vec
    // growth and the stable sort's scratch, per bounded worker.
    let key_building = key_workers
        .saturating_mul(size_of::<blake3::Hasher>() as u64)
        .saturating_add(
            key_workers
                .saturating_mul(counts.primitives as u64)
                .saturating_mul((3 * size_of::<usize>()) as u64),
        )
        .saturating_add(
            key_workers
                .saturating_mul(counts.largest_light_input as u64)
                .saturating_mul(3),
        );
    // Each layer light's retained prefix.
    let prefixes = lights.saturating_mul(size_of::<blake3::Hasher>() as u64);
    // Layer-light references and the selected-light vector may each grow to
    // twice their length.
    let light_lists = lights
        .saturating_mul((2 * size_of::<LayerLight<'_>>() + 2 * size_of::<usize>()) as u64)
        .saturating_add(counts.tier_view_bytes);
    // Each layer's chart Vec (including minimum capacity and growth), chart
    // bounds (the chart reach table both passes and the window admission
    // read) and per-layer progress tiles. Charts occupy at least one texel,
    // but pricing their descriptors separately avoids relying on pixel slack.
    let chart_lists = layers
        .saturating_mul((size_of::<Vec<usize>>() + 4 * size_of::<usize>()) as u64)
        .saturating_add(faces.saturating_mul(
            (3 * size_of::<usize>() + size_of::<Option<(glam::Vec3, glam::Vec3)>>()) as u64,
        ));
    // Section builders/indices keep records beside block payloads. Include
    // their output descriptors and the streamed index scratch for both sections.
    let section_metadata = blocks.saturating_mul(512).saturating_add(256);
    // Both section writers stream through the cache's 64 KiB BufWriter; each
    // partition's own get or put is charged per item by the window.
    let io_scratch = 2 * 64 * 1024;
    let gate = super::mover_gate::predicted_gate_bytes(lights, counts.analysed_movers as u64);
    let stage = prefixes
        .saturating_add(gate)
        .saturating_add(light_lists)
        .saturating_add(chart_lists)
        .saturating_add(section_metadata)
        .saturating_add(io_scratch);
    // Every Cartesian pair is still touched, including empty partitions. The
    // stage itself stores no such matrix, but StageCache retains one key/length
    // record per touched entry until final journal publication. With a mover,
    // each layer light may touch one gate memo entry too.
    let (gate_entries, stage_maps) = if counts.analysed_movers > 0 {
        (lights, 4)
    } else {
        (0, 3)
    };
    let cache_entries = layers
        .saturating_mul(lights)
        .saturating_add(gate_entries)
        .saturating_add(2);
    let cache = hash_table_bytes(cache_entries, size_of::<([u8; 32], u64)>())
        // StageCache's outer B-tree holds one map per stage the walk touches.
        // Final publication also flattens the per-stage maps and serializes
        // key/length records.
        .saturating_add(cache_entries.saturating_mul(3 * 41 + 40 + 16))
        .saturating_add(stage_maps * 1024);
    let ownership = crate::shadowmask_bake::metadata_bytes(
        prepared,
        counts.spec_lights,
        counts.eligible_lights,
    );
    PredictedMetadata {
        key_building,
        stage,
        cache,
        ownership,
    }
}
