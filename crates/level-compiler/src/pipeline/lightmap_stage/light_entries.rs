// Per-light cache state of the lightmap stage: keys, the baseline directory a warm miss
// diffs against, the directory this build files, and the per-light re-trace report.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::light_tier::LayerLight;
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{EntryIdentity, StageCache};
use crate::geometry::{GeometryResult, StableFaceId};
use crate::lightmap_bake::light_is_dark;
use crate::lightmap_layer::{
    DirectoryChart, DirectoryPartition, LayerKeyContext, LightDirectory, LightKeys, SharedAtlas,
    directory_identity, flagged_tile_share, light_identities,
};
use crate::reach_geometry::{
    ChangedShare, ChangedTriangles, DenseSignal, TriangleBox, bakes_whole, extent,
};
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

/// Lights keyed at once: [`stage_keys`] builds prefixes in batches of this
/// width, which bounds concurrent reach-geometry scratch independently of the
/// Rayon pool's worker count and of the partition window. Priced among the
/// stage's other predicted terms (`metadata::predicted_metadata`), so it is
/// the same at every budget.
pub(crate) const KEY_BATCH_WIDTH: usize = 8;

/// Key every layer light, [`KEY_BATCH_WIDTH`] lights at a time.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_keys(
    layer_lights: &[LayerLight<'_>],
    shared: &SharedAtlas<'_>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    density: f32,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitters: &EmbeddedEmitters,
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
    // A light's identity, like its partition keys, reads its reach tier.
    let identities = light_identities(layer_lights.iter().map(LayerLight::tiered))
        .iter()
        .map(|identity| {
            directory_identity(identity, area_sample_count, penumbra_floor, tracer_epoch)
        })
        .collect();
    let mut lights = Vec::with_capacity(layer_lights.len());
    for (chunk, flags) in layer_lights
        .chunks(KEY_BATCH_WIDTH)
        .zip(embedded.chunks(KEY_BATCH_WIDTH))
    {
        let mut batch: Vec<_> = chunk
            .par_iter()
            .zip(flags)
            .map(|(entry, &flag)| {
                let _permit = control.governor().enter();
                context.light_keys(entry.tiered(), entry.light, flag, primitives, geometry)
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
    /// Set when the light's embedded-emitter flag flipped since the
    /// baseline: every texel's footprint changes, so it bakes whole, as a
    /// dense change does.
    pub(super) flipped: bool,
    /// The baseline's partition entry key inputs.
    pub(super) partitions: Vec<[u8; 32]>,
    /// Each chart the baseline holds: the index in `partitions` of the
    /// partition holding it, and the frame its records were walked in.
    pub(super) charts: HashMap<StableFaceId, (u32, u128)>,
}

impl LightBaseline {
    /// A baseline the light bakes whole against: it reads no chart, and its
    /// changed set only names the brushes behind the cost.
    fn whole(changed: ChangedTriangles, dense: Option<ChangedShare>, flipped: bool) -> Self {
        Self {
            changed,
            dense,
            flipped,
            partitions: Vec::new(),
            charts: HashMap::new(),
        }
    }

    /// Whether the light bakes whole rather than diff against this baseline.
    pub(super) fn bakes_whole(&self) -> bool {
        self.dense.is_some() || self.flipped
    }

    /// Whether the baseline holds records of chart `id` walked in `frame`.
    pub(super) fn holds(&self, id: StableFaceId, frame: u128) -> bool {
        self.charts.get(&id).is_some_and(|&(_, held)| held == frame)
    }

    /// Whether the baseline holds chart `id` under another frame: re-framed
    /// with no triangle changed (a `_lightmap_scale` region edit), so its
    /// texels re-trace whole.
    pub(super) fn reframes(&self, id: StableFaceId, frame: u128) -> bool {
        self.charts.get(&id).is_some_and(|&(_, held)| held != frame)
    }
}

/// One light's per-build state, shared by both of the stage's passes.
#[derive(Default)]
pub(super) struct LightEntry {
    /// Resolved on the light's first partition miss: its baseline, when one
    /// serves.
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
    /// Set when the light baked whole for a flipped embedded-emitter flag.
    pub(super) flipped: AtomicBool,
    /// Charts its baseline held under another frame that re-traced texels,
    /// by stable id: what the Build Summary names beside the changed set.
    pub(super) reframed: Mutex<Vec<StableFaceId>>,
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
    /// nearest directory filed under its identity and diff its reach
    /// geometry against the current one. `None` when no directory serves. A
    /// flipped embedded-emitter flag, or a changed set past the dense-change
    /// threshold, resolves to a baseline that bakes whole, which the walks
    /// never diff against. This build's directory is filed by
    /// [`Self::settle`], once every partition it lists is written.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn baseline(
        &self,
        light: usize,
        cache: &StageCache,
        keys: &StageKeys,
        entry: &LayerLight<'_>,
        atlas: &SharedAtlas<'_>,
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
        control: &BakeControl,
    ) -> Option<Arc<LightBaseline>> {
        self.lights[light]
            .baseline
            .get_or_init(|| {
                let found = cache
                    .find_baseline(&keys.identities[light], |bytes| {
                        LightDirectory::decode(&bytes)
                    })?
                    .value;
                let current = keys
                    .context
                    .reach_geometry(entry.tiered(), primitives, geometry);
                let changed = ChangedTriangles::between(
                    &found.reach,
                    &current,
                    extent(&found.reach).max(extent(&current)),
                );
                drop(current);
                let state = &self.lights[light];
                state.changed.store(
                    (changed.added() + changed.removed()) as u64,
                    Ordering::Relaxed,
                );
                // The changed set is taken first, so a flip still names the
                // brushes whose geometry flipped it.
                if found.embedded != keys.embedded[light] {
                    log::info!(
                        "[cache] lightmap_layer: static light {}'s embedded-emitter flag changed; re-baking it whole",
                        entry.source_index
                    );
                    state.flipped.store(true, Ordering::Relaxed);
                    return Some(Arc::new(LightBaseline::whole(changed, None, true)));
                }
                let charts: HashMap<StableFaceId, (u32, u128)> = found
                    .partitions
                    .iter()
                    .enumerate()
                    .flat_map(|(index, partition)| {
                        partition
                            .charts
                            .iter()
                            .map(move |chart| (chart.id, (index as u32, chart.frame)))
                    })
                    .collect();
                let baseline = LightBaseline {
                    changed,
                    dense: None,
                    flipped: false,
                    partitions: found.partitions.iter().map(|p| p.input).collect(),
                    charts,
                };
                // The dense-change signal, before any chart is diffed, over
                // the charts the baseline holds under the same frame: a new
                // or re-framed chart traces whole either way, so only a kept
                // chart's diff can cost more than it saves. An empty change
                // copies everything.
                let flagged = if baseline.changed.is_empty() {
                    ChangedShare::default()
                } else {
                    let context = &keys.context;
                    let charts = keys.lights[light]
                        .partition_keys()
                        .flat_map(|partition| &partition.charts)
                        .filter(|&&face| {
                            baseline.holds(context.chart_id(face), context.chart_frame(face))
                        })
                        .map(|&face| &atlas.charts[face as usize]);
                    let _permit = control.governor().enter();
                    flagged_tile_share(entry.tiered(), charts, &baseline.changed)
                };
                let _ = state.tile_share.set(flagged);
                if let Some(share) = bakes_whole(cache, DenseSignal::LightmapTiles, flagged) {
                    let _ = state.dense.set(share);
                    return Some(Arc::new(LightBaseline::whole(
                        baseline.changed,
                        Some(share),
                        false,
                    )));
                }
                state.diffed.store(true, Ordering::Relaxed);
                Some(Arc::new(baseline))
            })
            .clone()
    }

    /// After both passes, when every partition this build lists is written:
    /// file each light's directory as its identity's nearest baseline,
    /// writing it when it is missing or unreadable, and keep the partitions
    /// of every light whose baseline never resolved (all its partitions hit,
    /// the section memo served it, or it is dark). Filing only now leaves a
    /// light's last complete directory nearest when a build stops mid-stage.
    /// Then report each light that diffed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn settle(
        &self,
        cache: &StageCache,
        keys: &StageKeys,
        layer_lights: &[LayerLight<'_>],
        primitives: &[BvhPrimitive],
        geometry: &GeometryResult,
        control: &BakeControl,
        label: impl Fn(usize) -> String,
    ) -> LightmapLocality {
        use rayon::prelude::*;
        (0..self.lights.len()).into_par_iter().for_each(|light| {
            let light_keys = &keys.lights[light];
            if light_keys.partitions.iter().all(Option::is_none) {
                return;
            }
            if self.lights[light].baseline.get().is_none() {
                for partition in light_keys.partition_keys() {
                    cache.mark_used(&partition.cache_key());
                }
            }
            let present = cache
                .mark_used_identified(&light_keys.directory_cache_key(), &keys.identities[light]);
            let entry = &layer_lights[light];
            if present || light_is_dark(entry.light) {
                return;
            }
            let reach = {
                let _permit = control.governor().enter();
                keys.context
                    .reach_geometry(entry.tiered(), primitives, geometry)
            };
            write_directory(cache, keys, light, reach);
        });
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
    pub(super) fn report(&self, layer_lights: &[LayerLight<'_>]) -> LightmapLocality {
        let mut changed_faces: Vec<StableFaceId> = self
            .lights
            .iter()
            .filter(|state| state.retraced.load(Ordering::Relaxed) > 0)
            .filter_map(|state| state.baseline.get().cloned().flatten())
            .flat_map(|baseline| baseline.changed.added_faces().to_vec())
            .collect();
        changed_faces.sort_unstable();
        changed_faces.dedup();
        let mut reframed_faces: Vec<StableFaceId> = self
            .lights
            .iter()
            .flat_map(|state| {
                state
                    .reframed
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            })
            .collect();
        reframed_faces.sort_unstable();
        reframed_faces.dedup();
        LightmapLocality {
            changed_faces,
            reframed_faces,
            lights: self
                .lights
                .iter()
                .zip(layer_lights)
                .map(|(state, entry)| LightLocality {
                    source_index: entry.source_index,
                    diffed: state.diffed.load(Ordering::Relaxed),
                    dense: state.dense.get().copied(),
                    embedded_flip: state.flipped.load(Ordering::Relaxed),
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

/// Write light `light`'s directory for this build, filed as its identity's
/// nearest baseline: the reach geometry it was baked against, its flag, and
/// each partition's charts with their frames.
fn write_directory(cache: &StageCache, keys: &StageKeys, light: usize, reach: Vec<TriangleBox>) {
    let light_keys = &keys.lights[light];
    let context = &keys.context;
    let mut partitions: Vec<DirectoryPartition> = light_keys
        .partition_keys()
        .map(|partition| DirectoryPartition {
            input: partition.input,
            charts: partition
                .charts
                .iter()
                .map(|&face| DirectoryChart {
                    id: context.chart_id(face),
                    frame: context.chart_frame(face),
                })
                .collect(),
        })
        .collect();
    partitions.sort_unstable_by_key(|partition| partition.input);
    let directory = LightDirectory {
        embedded: keys.embedded[light],
        reach,
        partitions,
    };
    cache.put_identified(
        &light_keys.directory_cache_key(),
        &keys.identities[light],
        &directory.encode(),
    );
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
    /// Whether the light baked whole, as cold, because its embedded-emitter
    /// flag flipped since its baseline.
    pub(crate) embedded_flip: bool,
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
    /// re-traced texels, diffed or baked whole (past the dense-change
    /// threshold or for a flipped embedded-emitter flag), sorted, once each:
    /// the geometry that cost this build its re-trace.
    pub(crate) changed_faces: Vec<StableFaceId>,
    /// Faces of charts a diffed light's baseline held under another frame
    /// that re-traced texels, sorted, once each. A frame changes with no
    /// triangle changing (a `_lightmap_scale` region edit), so the changed
    /// set never names these.
    pub(crate) reframed_faces: Vec<StableFaceId>,
}

impl LightmapLocality {
    /// Reached texels walked this build, over every light.
    pub(crate) fn retraced(&self) -> u64 {
        self.lights.iter().map(|light| light.retraced).sum()
    }
}
