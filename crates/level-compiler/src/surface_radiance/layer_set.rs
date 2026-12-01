// The bake's per-light layers: one per distinct light content, cached or shaded as each finishes.
// See: context/lib/build_pipeline.md §Build Cache

use std::sync::OnceLock;

use rayon::prelude::*;

use super::layer::{
    LayerKeys, LightDigest, SparseLayer, baseline_cap, baseline_entry_cap, layer_cache_key,
    layer_progress_units, shade_light_layer,
};
use super::layer_diff::{
    LayerBaseline, LayerLocality, LayerOutcome, PatchDirectLocality, WholeReason, shade_layer,
};
use super::layer_entry::{BaselineLayer, decode_baseline, decode_hit, entry_len, write_entry};
use super::light_reach::{LightReach, PatchKeys};
use super::patches::PatchSet;
use super::reach::PatchReachIndex;
use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, EntryIdentity, StageCache};
use crate::map_data::MapLight;
use crate::reach_geometry::{ChangedShare, ChangedTriangles, DenseSignal, bakes_whole, extent};
use crate::sh_bake::RaytracingCtx;
use crate::texel_footprint::EmbeddedEmitters;

/// One distinct layer the bake needs and how many static lights share it.
#[derive(Clone, Debug)]
pub(crate) struct PlannedLayer {
    pub(crate) digest: LightDigest,
    /// The effective embedded-emitter flag every sharing light carries.
    pub(crate) embedded: bool,
    /// Position in the static-light slice of a light with this content:
    /// which one does not matter, since shading reads only that content.
    pub(crate) light: usize,
    /// Patches in the light's reach, as the SH base gate counted them.
    pub(crate) reach: u64,
    /// Static lights of this content and flag: how often the sum adds it.
    pub(crate) occurrences: u32,
}

/// Every layer one SH base bake sums, ordered by (digest, flag): an order
/// that follows content alone, so reordering entities changes neither which
/// layers exist nor the order the sum adds them. Lights of equal content
/// and flag share one layer. A light whose reach holds no patch has none.
pub(crate) struct LayerPlan {
    pub(crate) layers: Vec<PlannedLayer>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

/// Marks a plan's drop on this thread, so a test can see the SH base stage
/// free its per-light metadata, the volume-hit path included.
#[cfg(test)]
pub(crate) const LAYER_PLAN_DROPPED: &str = "surface radiance layer plan dropped";

#[cfg(test)]
impl Drop for LayerPlan {
    fn drop(&mut self) {
        super::stage::stage_events::record(LAYER_PLAN_DROPPED);
    }
}

impl LayerPlan {
    /// `light_reach[i]` and `embedded`'s key `i` both describe `lights[i]`,
    /// the static-light slice.
    pub(crate) fn new(
        lights: &[&MapLight],
        light_reach: &[u64],
        embedded: &EmbeddedEmitters,
    ) -> Self {
        assert_eq!(
            lights.len(),
            light_reach.len(),
            "one reach per static light"
        );
        let mut occurrences: Vec<PlannedLayer> = lights
            .iter()
            .zip(light_reach)
            .enumerate()
            .filter(|&(_, (_, &reach))| reach > 0)
            .map(|(light, (map_light, &reach))| PlannedLayer {
                digest: LightDigest::of(map_light),
                embedded: embedded.is_embedded(light),
                light,
                reach,
                occurrences: 1,
            })
            .collect();
        #[cfg(test)]
        let _occurrences = crate::live_bytes::hold_vec("per-light metadata", &occurrences);
        occurrences.sort_by_key(|planned| (planned.digest, planned.embedded));
        let mut layers: Vec<PlannedLayer> = Vec::with_capacity(occurrences.len());
        #[cfg(test)]
        let _held = crate::live_bytes::hold_vec("per-light metadata", &layers);
        for planned in occurrences {
            match layers.last_mut() {
                Some(last)
                    if (last.digest, last.embedded) == (planned.digest, planned.embedded) =>
                {
                    debug_assert_eq!(last.reach, planned.reach, "equal content, equal reach");
                    last.occurrences += 1;
                }
                _ => layers.push(planned),
            }
        }
        Self {
            layers,
            #[cfg(test)]
            _held,
        }
    }

    /// Progress units shading every layer advances: what a fully cold bake
    /// publishes for this phase. A cache hit advances its layer's share.
    pub(crate) fn progress_units(&self) -> usize {
        self.layers
            .iter()
            .map(|planned| layer_progress_units(planned.reach as usize))
            .sum()
    }

    /// Governed work items shading every layer cold takes: a permit per
    /// patch chunk of each layer's reach.
    #[cfg(test)]
    pub(crate) fn work_items(&self) -> usize {
        self.layers
            .iter()
            .map(|planned| super::layer::layer_chunk_count(planned.reach as usize))
            .sum()
    }
}

/// The build cache as the layers read and write it.
pub(crate) struct LayerCache<'a> {
    pub(crate) cache: &'a StageCache,
    pub(crate) keys: LayerKeys,
}

impl LayerCache<'_> {
    /// The cached layer under `key`, or `None` on a miss. An entry that does
    /// not decode as this light's layer over `reach` is a miss and
    /// re-shades. Runs outside any permit.
    fn load(
        &self,
        key: &CacheKey,
        identity: &EntryIdentity,
        planned: &PlannedLayer,
        reach: &LightReach,
        patch_keys: &PatchKeys,
    ) -> Option<SparseLayer> {
        note_cache_io();
        let layer = self.cache.get_identified(key, identity).and_then(|bytes| {
            #[cfg(test)]
            let _payload = crate::live_bytes::hold_vec("patch layer cache payload", &bytes);
            let layer = decode_hit(&bytes, planned.digest, planned.embedded, reach, patch_keys);
            if layer.is_none() {
                log::warn!("[cache] corrupt sh_patch_layer entry, re-shading");
            }
            layer
        });
        log::info!(
            "[cache] sh_patch_layer {}",
            if layer.is_some() { "hit" } else { "miss" }
        );
        layer
    }

    /// The nearest baseline filed under `identity`, decoded, when one serves
    /// within the price of a layer over `reach`: at most
    /// [`baseline_cap`] patches and triangles. Runs outside any permit.
    fn baseline(
        &self,
        identity: &EntryIdentity,
        planned: &PlannedLayer,
        reach: &LightReach,
    ) -> Option<BaselineLayer> {
        let (patches, triangles) = (reach.stable.len() as u64, reach.triangles.len() as u64);
        let found = self.cache.find_baseline_within(
            identity,
            baseline_entry_cap(patches, triangles),
            |bytes| {
                #[cfg(test)]
                let _raw = crate::live_bytes::hold_vec("patch layer baseline payload", &bytes);
                decode_baseline(
                    &bytes,
                    planned.digest,
                    baseline_cap(patches) as usize,
                    baseline_cap(triangles) as usize,
                )
            },
        )?;
        Some(found.value)
    }

    /// Write a layer the moment it is shaded, before the sum, so a build
    /// stopped later keeps it, filed under its light's identity as the
    /// baseline a later miss diffs against. Runs outside any permit.
    #[allow(clippy::too_many_arguments)]
    fn store(
        &self,
        key: &CacheKey,
        identity: &EntryIdentity,
        planned: &PlannedLayer,
        reach: &LightReach,
        patch_keys: &PatchKeys,
        layer: &SparseLayer,
    ) {
        note_cache_io();
        let len = entry_len(reach, layer) as u64;
        #[cfg(test)]
        let _stream = crate::live_bytes::hold(
            "patch layer cache stream buffer",
            StageCache::stream_buffer_bytes(len),
        );
        self.cache
            .put_streamed_identified(key, identity, len, |out| {
                write_entry(
                    out,
                    planned.digest,
                    planned.embedded,
                    reach,
                    patch_keys,
                    layer,
                )
            });
    }
}

/// Count one layer cache read or write, and whether this thread holds a
/// governor permit while making it.
fn note_cache_io() {
    #[cfg(test)]
    {
        let under_permit = crate::governor::permits_held_on_this_thread() > 0;
        crate::bake_counters::bump(|counts| {
            counts.layer_cache_io += 1;
            counts.layer_cache_io_under_permit += u64::from(under_permit);
        });
    }
}

/// The most layers resolve at once: shading's chunk scratch, a cache
/// write's stream buffer or a hit's raw entry is held per layer in flight,
/// so the SH base gate prices the largest this many of those, not every
/// light's. Fixed, not the worker count, so the price is the same on every
/// machine; enough to keep a desktop's workers busy between batches.
pub(crate) const LAYERS_IN_FLIGHT: usize = 16;

/// What resolving a plan's layers hands on.
pub(crate) struct ResolvedLayers {
    /// Index-parallel to the plan's layers.
    pub(crate) layers: Vec<SparseLayer>,
    /// Each layer's cache key input, in plan order, when the bake has a
    /// cache: the gathered volume's entry lists them, so its hit marks the
    /// layers used without keying them again. Empty without a cache.
    pub(crate) inputs: Vec<[u8; 32]>,
    pub(crate) locality: PatchDirectLocality,
}

/// Every planned layer, index-parallel to `plan.layers`: read from `cache`
/// when it holds the layer, else shaded over the light's reach under
/// governor permits, against the light's nearest baseline when one serves,
/// and written back as soon as it finishes. Cache reads and writes take no
/// permit. Layers resolve in parallel, at most [`LAYERS_IN_FLIGHT`] at
/// once; each is a pure function of its keyed inputs, so the result does
/// not depend on worker count, batching, completion order or cache state.
pub(crate) fn resolve_layers(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    lights: &[&MapLight],
    plan: &LayerPlan,
    cache: Option<&LayerCache<'_>>,
    control: &BakeControl,
) -> ResolvedLayers {
    let started = std::time::Instant::now();
    let resolved =
        resolve_layers_capped(ctx, patches, lights, plan, cache, control, LAYERS_IN_FLIGHT);
    log_resolved(plan, started);
    resolved
}

/// One line per resolution: how many layers and how long, the SH base
/// stage's layer time reported apart.
fn log_resolved(plan: &LayerPlan, started: std::time::Instant) {
    log::info!(
        "[Compiler] SH base layers: {} layer(s) resolved in {:.2} s, at most {LAYERS_IN_FLIGHT} in flight",
        plan.layers.len(),
        started.elapsed().as_secs_f64()
    );
}

/// [`resolve_layers`] with at most `cap` layers in flight. The plan
/// resolves in batches of `cap`, each batch in parallel and the next only
/// once it finishes: no permit per layer and no wait inside a rayon task,
/// which could hold a permit a layer's own chunks wait on, or deadlock
/// through work stealing. Batches keep plan order.
pub(crate) fn resolve_layers_capped(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    lights: &[&MapLight],
    plan: &LayerPlan,
    cache: Option<&LayerCache<'_>>,
    control: &BakeControl,
    cap: usize,
) -> ResolvedLayers {
    let reach_index: OnceLock<PatchReachIndex<'_>> = OnceLock::new();
    // Every cached layer keys its reach by patch digest. Built here, before
    // any layer task: built lazily inside one, a worker waiting on it could
    // steal another layer's task that waits on it too.
    let patch_keys = cache
        .filter(|_| !plan.layers.is_empty())
        .map(|_| PatchKeys::new(patches, ctx.geometry, ctx.bounce_materials, control));
    let mut resolved = Vec::with_capacity(plan.layers.len());
    for batch in plan.layers.chunks(cap.max(1)) {
        resolved.par_extend(batch.par_iter().map(|planned| {
            #[cfg(test)]
            let _in_flight = crate::live_bytes::hold(LAYERS_IN_FLIGHT_KIND, 1);
            let light = lights[planned.light];
            let in_reach = reach_index
                .get_or_init(|| PatchReachIndex::new(patches.patches()))
                .in_reach(light);
            #[cfg(test)]
            let _in_reach_held = crate::live_bytes::hold_vec("in-reach lists", &in_reach);
            // A consistency check, not an independent proof: the gate counted
            // `planned.reach` by this same walk over this same patch set. The
            // bake shades the set the gate priced because the gate's
            // `PatchSet` and reach move whole into it.
            #[cfg(any(test, debug_assertions))]
            assert_eq!(
                in_reach.len() as u64,
                planned.reach,
                "the bake shades the patches the SH base gate priced"
            );
            let Some(cache) = cache else {
                let layer = shade_light_layer(
                    ctx,
                    patches,
                    &in_reach,
                    light,
                    planned.digest.seed_axis(),
                    planned.embedded,
                    control,
                );
                #[cfg(test)]
                crate::bake_counters::bump(|counts| counts.layers_shaded += 1);
                let locality = shaded_cold(planned);
                return (layer, None, locality);
            };
            let patch_keys = patch_keys.as_ref().expect("a cached bake keys its patches");
            let reach = {
                let _permit = control.governor().enter();
                patch_keys.light_reach(light, in_reach, ctx.geometry, ctx.primitives)
            };
            #[cfg(test)]
            let _reach_held =
                crate::live_bytes::hold_vec("patch layer reach geometry", &reach.triangles);
            let input = cache.keys.input(planned.digest, planned.embedded, &reach);
            let key = layer_cache_key(&input);
            let identity = cache.keys.identity(planned.digest);
            if let Some(layer) = cache.load(&key, &identity, planned, &reach, patch_keys) {
                control.advance_cached(layer_progress_units(planned.reach as usize));
                #[cfg(test)]
                crate::bake_counters::bump(|counts| counts.layers_cached += 1);
                let locality = LayerLocality::hit(planned.light, planned.reach);
                return (layer, Some(input), locality);
            }
            let (layer, locality) = shade_missed(
                ctx, patches, patch_keys, &reach, light, planned, cache, &identity, control,
            );
            #[cfg(test)]
            crate::bake_counters::bump(|counts| counts.layers_shaded += 1);
            cache.store(&key, &identity, planned, &reach, patch_keys, &layer);
            (layer, Some(input), locality)
        }));
    }
    let mut out = ResolvedLayers {
        layers: Vec::with_capacity(resolved.len()),
        inputs: Vec::new(),
        locality: PatchDirectLocality::default(),
    };
    for (layer, input, locality) in resolved {
        out.layers.push(layer);
        out.inputs.extend(input);
        out.locality.layers.push(locality);
    }
    out
}

/// A missed layer shaded: against the light's nearest baseline when one
/// serves and its embedded-emitter flag matches, else whole.
#[allow(clippy::too_many_arguments)]
fn shade_missed(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    patch_keys: &PatchKeys,
    reach: &LightReach,
    light: &MapLight,
    planned: &PlannedLayer,
    cache: &LayerCache<'_>,
    identity: &EntryIdentity,
    control: &BakeControl,
) -> (SparseLayer, LayerLocality) {
    let baseline = cache.baseline(identity, planned, reach);
    let reason = match &baseline {
        None => Some(WholeReason::NoBaseline),
        Some(found) if found.embedded != planned.embedded => {
            log::info!(
                "[cache] sh_patch_layer: static light {}'s embedded-emitter flag changed; re-shading its layer whole",
                planned.light
            );
            Some(WholeReason::EmbeddedFlip)
        }
        Some(_) => None,
    };
    let changed = baseline.as_ref().filter(|_| reason.is_none()).map(|found| {
        ChangedTriangles::between(
            &found.triangles,
            &reach.triangles,
            extent(&found.triangles).max(extent(&reach.triangles)),
        )
    });
    // Past the dense-change threshold the layer shades whole, as cold; its
    // changed set still names the brushes behind the cost.
    let dense = baseline
        .as_ref()
        .zip(changed.as_ref())
        .and_then(|(found, changed)| {
            bakes_whole(
                cache.cache,
                DenseSignal::PatchLayerReach,
                ChangedShare::of(changed, found.triangles.len()),
            )
        });
    let reason = reason.or(dense.map(WholeReason::Dense));
    #[cfg(test)]
    let _changed_held = baseline
        .as_ref()
        .filter(|_| changed.is_some())
        .map(|found| {
            crate::live_bytes::hold(
                "patch layer reach diff",
                super::layer::changed_triangle_bytes(
                    (found.triangles.len() + reach.triangles.len()) as u64,
                )
                .unwrap_or(u64::MAX),
            )
        });
    let diff = baseline
        .as_ref()
        .zip(changed.as_ref())
        .filter(|_| dense.is_none())
        .map(|(layer, changed)| LayerBaseline { layer, changed });
    let (layer, counts) = shade_layer(
        ctx,
        patches,
        patch_keys,
        &reach.stable,
        light,
        planned.digest.seed_axis(),
        planned.embedded,
        diff.as_ref(),
        control,
    );
    let locality = LayerLocality {
        static_light: planned.light,
        outcome: reason.map_or(LayerOutcome::Diffed, LayerOutcome::Whole),
        patches: planned.reach,
        retraced_patches: counts.retraced_patches,
        new_patches: counts.new_patches,
        retraced_samples: counts.retraced_samples,
        copied_samples: counts.copied_samples,
        changed_triangles: changed
            .as_ref()
            .map_or(0, |changed| (changed.added() + changed.removed()) as u64),
        changed_faces: changed
            .as_ref()
            .filter(|_| counts.retraced_samples > 0)
            .map_or_else(Vec::new, |changed| changed.added_faces().to_vec()),
        #[cfg(test)]
        retraced: counts.retraced,
    };
    (layer, locality)
}

/// The locality of a layer a bake with no cache shaded whole.
fn shaded_cold(planned: &PlannedLayer) -> LayerLocality {
    LayerLocality {
        static_light: planned.light,
        outcome: LayerOutcome::Whole(WholeReason::NoCache),
        patches: planned.reach,
        retraced_patches: planned.reach,
        new_patches: 0,
        retraced_samples: 0,
        copied_samples: 0,
        changed_triangles: 0,
        changed_faces: Vec::new(),
        #[cfg(test)]
        retraced: Vec::new(),
    }
}

/// Test only: the ledger kind holding one byte per layer in flight, so its
/// high-water mark is the most layers that resolved at once.
#[cfg(test)]
pub(crate) const LAYERS_IN_FLIGHT_KIND: &str = "layers in flight";
