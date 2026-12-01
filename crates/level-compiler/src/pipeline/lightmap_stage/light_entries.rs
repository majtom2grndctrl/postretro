// Per-light cache state of the lightmap stage: keys, the baseline directory a warm miss
// diffs against, the directory this build files, and the per-light re-trace report.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{EntryIdentity, StageCache};
use crate::geometry::{GeometryResult, StableFaceId};
use crate::light_namespaces::StaticBakedEntry;
use crate::lightmap_bake::light_is_dark;
use crate::lightmap_layer::{
    DirectoryPartition, LayerKeyContext, LightDirectory, LightKeys, SharedAtlas,
    directory_identity, flagged_tile_share, light_identities,
};
use crate::reach_geometry::{ChangedShare, ChangedTriangles, DenseSignal, bakes_whole, extent};
use crate::texel_footprint::EmbeddedEmitters;

/// Every key one bake reads, built once per stage with a cache.
pub(crate) struct StageKeys {
    pub(super) context: LayerKeyContext,
    /// Per layer light, in layer-light order.
    pub(super) lights: Vec<LightKeys>,
    /// Each light's directory identity, in the same order.
    pub(super) identities: Vec<EntryIdentity>,
    /// Each light's derived layer hash prefix, in the same order.
    pub(crate) prefixes: Vec<blake3::Hasher>,
    pub(super) embedded: Vec<bool>,
}

/// Key every layer light. Prefix construction also bounds concurrent
/// reach-geometry scratch by the partition window, independently of the
/// Rayon pool's worker count.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_keys(
    layer_lights: &[&StaticBakedEntry<'_>],
    shared: &SharedAtlas<'_>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitters: &EmbeddedEmitters,
    window: usize,
    control: &BakeControl,
) -> StageKeys {
    use rayon::prelude::*;
    let tracer_epoch = crate::ray_traversal::TRACER_EPOCH;
    let context = LayerKeyContext::new(
        shared,
        geometry,
        density,
        area_sample_count,
        penumbra_floor,
        tracer_epoch,
    );
    let embedded: Vec<bool> = layer_lights
        .iter()
        .map(|entry| embedded_emitters.is_embedded(entry.source_index))
        .collect();
    let identities = light_identities(layer_lights.iter().map(|entry| entry.light))
        .iter()
        .map(|identity| {
            directory_identity(identity, area_sample_count, penumbra_floor, tracer_epoch)
        })
        .collect();
    let mut lights = Vec::with_capacity(layer_lights.len());
    for (chunk, flags) in layer_lights
        .chunks(window.max(1))
        .zip(embedded.chunks(window.max(1)))
    {
        let mut batch: Vec<_> = chunk
            .par_iter()
            .zip(flags)
            .map(|(entry, &flag)| {
                let _permit = control.governor().enter();
                context.light_keys(entry.light, flag, primitives, geometry)
            })
            .collect();
        lights.append(&mut batch);
    }
    let prefixes = lights.iter().map(|keys| keys.prefix.clone()).collect();
    StageKeys {
        context,
        lights,
        identities,
        prefixes,
        embedded,
    }
}

/// A light's baseline in a warm diff: what changed since the build whose
/// directory it is, and where that build kept each chart.
pub(super) struct LightBaseline {
    pub(super) changed: ChangedTriangles,
    /// Set when the changed set passed the dense-change threshold: the
    /// light bakes whole, as cold, and reads no chart of this baseline. The
    /// changed set still names the brushes behind its cost.
    pub(super) dense: Option<ChangedShare>,
    /// The baseline's partition entry key inputs.
    pub(super) partitions: Vec<[u8; 32]>,
    pub(super) chart_partition: HashMap<StableFaceId, u32>,
}

/// One light's per-build state, shared by both of the stage's passes.
#[derive(Default)]
pub(super) struct LightEntry {
    /// Resolved on the light's first partition miss: its baseline, when one
    /// serves. Resolving it also files this build's directory.
    pub(super) baseline: OnceLock<Option<Arc<LightBaseline>>>,
    /// Reached texels walked this build, and copied from a baseline.
    pub(super) retraced: AtomicU64,
    pub(super) copied: AtomicU64,
    /// Partitions served by a cache hit; rebuilt from a baseline with no
    /// texel re-traced; rebuilt with at least one walked texel.
    pub(super) hits: AtomicU64,
    pub(super) copied_partitions: AtomicU64,
    pub(super) walked_partitions: AtomicU64,
    /// Changed triangles in the baseline diff, for the report.
    pub(super) changed: AtomicU64,
    pub(super) diffed: AtomicBool,
    /// The share of its kept charts' tiles the changed set reaches, once
    /// its baseline resolved: the dense-change signal.
    pub(super) tile_share: OnceLock<ChangedShare>,
    /// Set when the light baked whole past the dense-change threshold.
    pub(super) dense: OnceLock<ChangedShare>,
}

/// Every layer light's state for one stage.
pub(super) struct LightEntries {
    pub(super) lights: Vec<LightEntry>,
}

impl LightEntries {
    pub(super) fn new(lights: usize) -> Self {
        Self {
            lights: (0..lights).map(|_| LightEntry::default()).collect(),
        }
    }

    /// Light `light`'s baseline, resolving it on the first call: find the
    /// nearest directory filed under its identity (before this build files
    /// its own), diff its reach geometry against the current one, and file
    /// this build's directory. `None` when no directory serves, or the
    /// embedded-emitter flag flipped, which re-bakes the light whole. A
    /// changed set past the dense-change threshold resolves to a baseline
    /// marked `dense`, which the walks never diff against.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn baseline(
        &self,
        light: usize,
        cache: &StageCache,
        keys: &StageKeys,
        entry: &StaticBakedEntry<'_>,
        atlas: &SharedAtlas<'_>,
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
        control: &BakeControl,
    ) -> Option<Arc<LightBaseline>> {
        self.lights[light]
            .baseline
            .get_or_init(|| {
                let identity = &keys.identities[light];
                let found = cache.find_baseline(identity, |bytes| LightDirectory::decode(&bytes));
                let current = keys
                    .context
                    .reach_geometry(entry.light, primitives, geometry);
                file_directory(cache, keys, light, &current);
                let found = found?.value;
                if found.embedded != keys.embedded[light] {
                    log::info!(
                        "[cache] lightmap_layer: static light {}'s embedded-emitter flag changed; re-baking it whole",
                        entry.source_index
                    );
                    return None;
                }
                let changed = ChangedTriangles::between(
                    &found.reach,
                    &current,
                    extent(&found.reach).max(extent(&current)),
                );
                let state = &self.lights[light];
                state.changed.store(
                    (changed.added() + changed.removed()) as u64,
                    Ordering::Relaxed,
                );
                // The dense-change signal, before any chart is diffed, over
                // the charts the baseline holds: a new chart traces whole
                // either way, so only a kept chart's diff can cost more than
                // it saves. An empty change copies everything.
                let flagged = if changed.is_empty() {
                    ChangedShare::default()
                } else {
                    let kept: HashSet<StableFaceId> = found
                        .partitions
                        .iter()
                        .flat_map(|partition| partition.charts.iter().copied())
                        .collect();
                    let charts = keys.lights[light]
                        .partition_keys()
                        .flat_map(|partition| &partition.charts)
                        .filter(|&&face| kept.contains(&keys.context.chart_id(face)))
                        .map(|&face| &atlas.charts[face as usize]);
                    let _permit = control.governor().enter();
                    flagged_tile_share(entry.light, charts, &changed)
                };
                let _ = state.tile_share.set(flagged);
                if let Some(share) = bakes_whole(cache, DenseSignal::LightmapTiles, flagged) {
                    let _ = state.dense.set(share);
                    return Some(Arc::new(LightBaseline {
                        changed,
                        dense: Some(share),
                        partitions: Vec::new(),
                        chart_partition: HashMap::new(),
                    }));
                }
                state.diffed.store(true, Ordering::Relaxed);
                let mut chart_partition = HashMap::new();
                for (index, partition) in found.partitions.iter().enumerate() {
                    for &id in &partition.charts {
                        chart_partition.insert(id, index as u32);
                    }
                }
                Some(Arc::new(LightBaseline {
                    changed,
                    dense: None,
                    partitions: found.partitions.iter().map(|p| p.input).collect(),
                    chart_partition,
                }))
            })
            .clone()
    }

    /// After both passes: keep every entry of a light whose baseline never
    /// resolved (all its partitions hit, the section memo served it, or it
    /// is dark), filing its directory as this build's, or writing it when
    /// it is missing. Then report each light that diffed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settle(
        &self,
        cache: &StageCache,
        keys: &StageKeys,
        layer_lights: &[&StaticBakedEntry<'_>],
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
        label: impl Fn(usize) -> String,
    ) -> LightmapLocality {
        for (light, state) in self.lights.iter().enumerate() {
            if state.baseline.get().is_some() {
                continue;
            }
            let light_keys = &keys.lights[light];
            if light_keys.partitions.iter().all(Option::is_none) {
                continue;
            }
            for partition in light_keys.partition_keys() {
                cache.mark_used(&partition.cache_key());
            }
            let present = cache
                .mark_used_identified(&light_keys.directory_cache_key(), &keys.identities[light]);
            if !present && !light_is_dark(layer_lights[light].light) {
                let current =
                    keys.context
                        .reach_geometry(layer_lights[light].light, primitives, geometry);
                file_directory(cache, keys, light, &current);
            }
        }
        let report = self.report(layer_lights);
        for light in &report.lights {
            if let Some(share) = light.dense {
                log::info!(
                    "[cache] lightmap_layer {}: baked whole, changed set reaches {}% of its tiles ({} of {}) past the dense-change threshold; traced {} texels",
                    label(light.source_index),
                    share.percent(),
                    share.changed,
                    share.reach,
                    light.retraced,
                );
            }
        }
        for light in report.lights.iter().filter(|light| light.diffed) {
            log::info!(
                "[cache] lightmap_layer {}: re-traced {} of {} texels ({} changed triangles reaching {}% of its tiles; {} partitions hit, {} copied, {} re-traced)",
                label(light.source_index),
                light.retraced,
                light.retraced + light.copied,
                light.changed_triangles,
                light.tile_share.percent(),
                light.hits,
                light.copied_partitions,
                light.walked_partitions,
            );
        }
        report
    }

    /// The counts so far, per layer light.
    pub(super) fn report(&self, layer_lights: &[&StaticBakedEntry<'_>]) -> LightmapLocality {
        let mut changed_faces: Vec<StableFaceId> = self
            .lights
            .iter()
            .filter(|state| state.retraced.load(Ordering::Relaxed) > 0)
            .filter_map(|state| state.baseline.get().cloned().flatten())
            .flat_map(|baseline| baseline.changed.added_faces().to_vec())
            .collect();
        changed_faces.sort_unstable();
        changed_faces.dedup();
        LightmapLocality {
            changed_faces,
            lights: self
                .lights
                .iter()
                .zip(layer_lights)
                .map(|(state, entry)| LightLocality {
                    source_index: entry.source_index,
                    diffed: state.diffed.load(Ordering::Relaxed),
                    dense: state.dense.get().copied(),
                    tile_share: state.tile_share.get().copied().unwrap_or_default(),
                    changed_triangles: state.changed.load(Ordering::Relaxed),
                    retraced: state.retraced.load(Ordering::Relaxed),
                    copied: state.copied.load(Ordering::Relaxed),
                    hits: state.hits.load(Ordering::Relaxed),
                    copied_partitions: state.copied_partitions.load(Ordering::Relaxed),
                    walked_partitions: state.walked_partitions.load(Ordering::Relaxed),
                })
                .collect(),
        }
    }
}

/// Write light `light`'s directory for this build unless it already
/// exists, and file it as the identity's nearest baseline either way.
fn file_directory(
    cache: &StageCache,
    keys: &StageKeys,
    light: usize,
    reach: &[crate::reach_geometry::TriangleBox],
) {
    let light_keys = &keys.lights[light];
    if light_keys.partitions.iter().all(Option::is_none) {
        return;
    }
    let key = light_keys.directory_cache_key();
    let identity = &keys.identities[light];
    if cache.mark_used_identified(&key, identity) {
        return;
    }
    let mut partitions: Vec<DirectoryPartition> = light_keys
        .partition_keys()
        .map(|partition| DirectoryPartition {
            input: partition.input,
            charts: partition
                .charts
                .iter()
                .map(|&face| keys.context.chart_id(face))
                .collect(),
        })
        .collect();
    partitions.sort_unstable_by_key(|partition| partition.input);
    let directory = LightDirectory {
        embedded: keys.embedded[light],
        reach: reach.to_vec(),
        partitions,
    };
    cache.put_identified(&key, identity, &directory.encode());
}

/// One layer light's partition outcomes this build. A partition hit or one
/// rebuilt by copy alone traced nothing; `retraced` texels are the fresh
/// work, `copied` the cached.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightLocality {
    pub(crate) source_index: usize,
    /// Whether a baseline directory served this light's misses.
    pub(crate) diffed: bool,
    /// The share of the light's kept charts' shaft-cull tiles its changed
    /// set reaches, when that passed the dense-change threshold: the light baked whole,
    /// as cold, and every reached texel it walked counts re-traced.
    pub(crate) dense: Option<ChangedShare>,
    /// The dense-change signal of a light whose baseline resolved: its
    /// kept charts' tiles the changed set reaches, of all of them.
    pub(crate) tile_share: ChangedShare,
    pub(crate) changed_triangles: u64,
    pub(crate) retraced: u64,
    pub(crate) copied: u64,
    pub(crate) hits: u64,
    pub(crate) copied_partitions: u64,
    pub(crate) walked_partitions: u64,
}

/// The lightmap stage's per-light re-trace accounting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LightmapLocality {
    pub(crate) lights: Vec<LightLocality>,
    /// Faces holding a changed triangle in the reach diff of a light that
    /// re-traced texels, diffed or baked whole past the dense-change
    /// threshold, sorted, once each: the geometry that cost this build its
    /// re-trace.
    pub(crate) changed_faces: Vec<StableFaceId>,
}

impl LightmapLocality {
    /// Reached texels walked this build, over every light.
    pub(crate) fn retraced(&self) -> u64 {
        self.lights.iter().map(|light| light.retraced).sum()
    }
}
