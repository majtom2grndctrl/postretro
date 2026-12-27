// One light's patch-direct layer shaded against an optional baseline: every patch the
// baseline lacks shades, every side whose segment can meet a changed triangle re-traces,
// and every other side copies the baseline's stored radiance. Per-layer locality counts.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// Exact by construction. A side shades from its patch (centroid, normal, seed,
// albedo: the patch digest), the light (the baseline is filed under the
// light's whole content digest, so colour and intensity match too) and the
// any-hit answers of its segments. Equal digests and an unchanged light leave
// the segments unchanged, and a segment that meets no changed triangle's
// padded box keeps its answer under the tracer's locality contract. A copy is
// the stored radiance itself: no visibility or unit transport is kept apart.

use rayon::prelude::*;

use super::layer::{
    LayerEntry, PATCHES_PER_CHUNK, SparseLayer, for_each_side_segment, shade_patch_side,
};
use super::layer_entry::BaselineLayer;
use super::light_reach::PatchKeys;
use super::patches::{PatchSet, Side};
use crate::bake_control::BakeControl;
use crate::geometry::StableFaceId;
use crate::map_data::MapLight;
use crate::ray_traversal::AtSky;
use crate::reach_geometry::{ChangedShare, ChangedTriangles};
use crate::sh_bake::{RaytracingCtx, bounce_contribution, segment_clear};
use crate::texel_footprint::ProbeEarlyOut;

/// Why a layer shaded every patch in its reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WholeReason {
    /// The bake has no cache.
    NoCache,
    /// No baseline is filed under the light's content: a new, moved,
    /// re-tinted or dimmed light, or a cache that never held it.
    NoBaseline,
    /// The light's embedded-emitter flag differs from its baseline's.
    EmbeddedFlip,
    /// The reach geometry's changed set passed the dense-change threshold:
    /// diffing would cost more than the shading it saves.
    Dense(ChangedShare),
}

/// How one layer resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerOutcome {
    /// Its entry served whole.
    Hit,
    /// Shaded against a baseline: only what the diff names re-traced.
    Diffed,
    /// Shaded whole.
    Whole(WholeReason),
}

/// One layer's locality this build. A sample is one side of one patch that
/// the light's Lambert term reaches: the unit soft visibility traces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayerLocality {
    /// Position in the static-light slice of a light with this content.
    pub(crate) static_light: usize,
    pub(crate) outcome: LayerOutcome,
    /// Patches in the light's reach.
    pub(crate) patches: u64,
    /// Patches with at least one sample traced this build: the fresh units.
    pub(crate) retraced_patches: u64,
    /// Of those, patches the baseline lacks: on changed geometry.
    pub(crate) new_patches: u64,
    pub(crate) retraced_samples: u64,
    /// Samples copied from the baseline.
    pub(crate) copied_samples: u64,
    /// Triangles in the reach-geometry diff against the baseline.
    pub(crate) changed_triangles: u64,
    /// Faces holding a changed triangle of the current geometry when the
    /// layer re-traced a sample, sorted: what the Build Summary names.
    pub(crate) changed_faces: Vec<StableFaceId>,
    /// Test only: every sample traced, as (patch, side) over this build's
    /// patch indices, ascending.
    #[cfg(test)]
    pub(crate) retraced: Vec<(u32, Side)>,
}

impl LayerLocality {
    /// A layer served whole from its entry.
    pub(crate) fn hit(static_light: usize, patches: u64) -> Self {
        Self {
            static_light,
            outcome: LayerOutcome::Hit,
            patches,
            retraced_patches: 0,
            new_patches: 0,
            retraced_samples: 0,
            copied_samples: 0,
            changed_triangles: 0,
            changed_faces: Vec::new(),
            #[cfg(test)]
            retraced: Vec::new(),
        }
    }
}

/// The SH base's patch-direct locality: one row per planned layer, in plan
/// order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PatchDirectLocality {
    pub(crate) layers: Vec<LayerLocality>,
}

impl PatchDirectLocality {
    /// Samples traced this build, over every layer.
    pub(crate) fn retraced_samples(&self) -> u64 {
        self.layers.iter().map(|layer| layer.retraced_samples).sum()
    }

    /// One `[cache]` line per layer that missed, naming its light by
    /// `source_index` of its static position, then one total when any
    /// diffed.
    pub(crate) fn log(&self, source_index: impl Fn(usize) -> usize) {
        let mut diffed = 0usize;
        for layer in &self.layers {
            let light = source_index(layer.static_light);
            match layer.outcome {
                LayerOutcome::Hit => {}
                LayerOutcome::Diffed => {
                    diffed += 1;
                    log::info!(
                        "[cache] sh_patch_layer light {light}: re-traced {} of {} samples on {} of {} patches ({} new patches; {} changed triangles)",
                        layer.retraced_samples,
                        layer.retraced_samples + layer.copied_samples,
                        layer.retraced_patches,
                        layer.patches,
                        layer.new_patches,
                        layer.changed_triangles,
                    );
                }
                LayerOutcome::Whole(reason) => log::info!(
                    "[cache] sh_patch_layer light {light}: shaded {} patches whole ({})",
                    layer.patches,
                    match reason {
                        WholeReason::NoCache => "no cache".to_owned(),
                        WholeReason::NoBaseline =>
                            "no baseline for this light's content".to_owned(),
                        WholeReason::EmbeddedFlip => "embedded-emitter flag changed".to_owned(),
                        WholeReason::Dense(share) => format!(
                            "changed set {}% of reach ({} of {} triangles) past the dense-change threshold",
                            share.percent(),
                            share.changed,
                            share.reach
                        ),
                    }
                ),
            }
        }
        if diffed > 0 {
            log::info!(
                "[cache] sh_patch_layer: {} samples re-traced over {diffed} diffed layer(s)",
                self.retraced_samples()
            );
        }
    }
}

/// The baseline a layer diffs against and the reach geometry's change.
pub(super) struct LayerBaseline<'a> {
    pub(super) layer: &'a BaselineLayer,
    pub(super) changed: &'a ChangedTriangles,
}

/// Host bytes one chunk's bookkeeping holds beside its entries.
pub(super) const CHUNK_BYTES: usize = size_of::<Chunk>();

/// What one chunk shaded.
struct Chunk {
    entries: Vec<LayerEntry>,
    retraced_patches: u64,
    new_patches: u64,
    retraced_samples: u64,
    copied_samples: u64,
    #[cfg(test)]
    retraced: Vec<(u32, Side)>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

/// Shade `light`'s layer over `stable` (its reach in stable order), against
/// `baseline` when one serves, else every patch whole. Chunks split the
/// reach in a fixed way, each under one governor permit, advancing
/// `control` by one; the layer comes back ascending by (patch, side), as a
/// whole shading leaves it, with its locality counts.
#[allow(clippy::too_many_arguments)]
pub(super) fn shade_layer(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    keys: &PatchKeys,
    stable: &[u32],
    light: &MapLight,
    light_axis: u64,
    embedded: bool,
    baseline: Option<&LayerBaseline<'_>>,
    control: &BakeControl,
) -> (SparseLayer, LayerCounts) {
    let early_out = ProbeEarlyOut::for_probe_point(embedded);
    let at_sky = AtSky::for_light(light);
    let trace = |from, to| segment_clear(ctx, from, to, at_sky);
    #[cfg(test)]
    let _chunks_held = crate::live_bytes::hold(
        "patch layer chunk scratch",
        (super::layer::layer_chunk_count(stable.len()) * size_of::<Chunk>()) as u64,
    );
    let chunks: Vec<Chunk> = stable
        .par_chunks(PATCHES_PER_CHUNK)
        .map(|slice| {
            let _permit = control.governor().enter();
            let mut chunk = Chunk {
                // At most both sides of every patch: exact, so no growth.
                entries: Vec::with_capacity(Side::BOTH.len() * slice.len()),
                retraced_patches: 0,
                new_patches: 0,
                retraced_samples: 0,
                copied_samples: 0,
                #[cfg(test)]
                retraced: Vec::new(),
                #[cfg(test)]
                _held: Default::default(),
            };
            #[cfg(test)]
            {
                chunk._held =
                    crate::live_bytes::hold_vec("patch layer chunk scratch", &chunk.entries);
            }
            for &index in slice {
                let patch = &patches.patches()[index as usize];
                let stored = baseline.and_then(|b| b.layer.patch(keys.digest(index)));
                if stored.is_none() {
                    chunk.new_patches += u64::from(baseline.is_some());
                }
                let mut traced = false;
                for side in Side::BOTH {
                    // No Lambert term: no segment, and no entry cold or warm.
                    if bounce_contribution(light, patch.centroid, side.normal(patch.normal))
                        .is_none()
                    {
                        continue;
                    }
                    let copy = match (stored, baseline) {
                        (Some(stored), Some(baseline)) => {
                            let mut crosses = false;
                            for_each_side_segment(patch, side, light, light_axis, |from, to| {
                                crosses =
                                    crosses || baseline.changed.crosses_segment(from, to, at_sky);
                            });
                            (!crosses).then_some(stored.sides[side as usize])
                        }
                        _ => None,
                    };
                    let radiance = match copy {
                        Some(radiance) => {
                            chunk.copied_samples += 1;
                            radiance
                        }
                        None => {
                            #[cfg(test)]
                            chunk.retraced.push((index, side));
                            traced = true;
                            chunk.retraced_samples += 1;
                            shade_patch_side(ctx, patch, side, light, light_axis, early_out, trace)
                                .map(|radiance| radiance.to_array())
                        }
                    };
                    if let Some(radiance) = radiance {
                        chunk.entries.push(LayerEntry {
                            patch: index,
                            side,
                            radiance,
                        });
                    }
                }
                if traced {
                    chunk.retraced_patches += 1;
                }
                // A whole shading evaluates every patch in reach, as the
                // cold bake counts it; a diff only those it traces.
                #[cfg(test)]
                {
                    if traced || baseline.is_none() {
                        crate::bake_counters::bump(|counts| counts.patch_light_evaluations += 1);
                    }
                }
            }
            // A patch that traced a side is fresh; one whose every side
            // copied, or that has no lit side, did no work.
            let fresh = chunk.retraced_patches as usize;
            control.advance_fresh(fresh);
            control.advance_cached(slice.len() - fresh);
            chunk
        })
        .collect();
    // Exact, so a layer holds no growth slack beside its priced entries.
    let mut entries = Vec::with_capacity(chunks.iter().map(|chunk| chunk.entries.len()).sum());
    #[cfg(test)]
    let held = crate::live_bytes::hold_vec("patch layers", &entries);
    let mut counts = LayerCounts::default();
    for chunk in chunks {
        entries.extend(chunk.entries);
        counts.retraced_patches += chunk.retraced_patches;
        counts.new_patches += chunk.new_patches;
        counts.retraced_samples += chunk.retraced_samples;
        counts.copied_samples += chunk.copied_samples;
        #[cfg(test)]
        counts.retraced.extend(chunk.retraced);
    }
    entries.sort_unstable_by_key(|entry| (entry.patch, entry.side));
    #[cfg(test)]
    counts.retraced.sort_unstable();
    (
        SparseLayer {
            entries,
            #[cfg(test)]
            held,
        },
        counts,
    )
}

/// What [`shade_layer`] traced and copied.
#[derive(Default)]
pub(super) struct LayerCounts {
    pub(super) retraced_patches: u64,
    pub(super) new_patches: u64,
    pub(super) retraced_samples: u64,
    pub(super) copied_samples: u64,
    #[cfg(test)]
    pub(super) retraced: Vec<(u32, Side)>,
}
