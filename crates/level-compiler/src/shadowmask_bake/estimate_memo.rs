// The cut-face owner estimate memo, one entry per cut parent, keyed over the
// geometry its samples' segments can meet: a local edit re-estimates only the cut
// faces whose reach it touches.
// See: context/lib/build_pipeline.md §Build Cache (ShadowmaskAtlas — per-layer output)

use std::time::Instant;

use bvh::bvh::Bvh;
use glam::DVec3;

use super::eligibility::EligibleLight;
use super::estimate::{ESTIMATE_MODE, ESTIMATE_STRIDE, estimate_cut_owners, parent_bounds};
use super::ownership::{FaceChannels, LIT_TEXEL_FLOOR};
use super::{EstimateScene, EstimateStats, SHADOWMASK_ATLAS_STAGE_VERSION};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::cache::{CacheKey, StageCache};
use crate::geometry::GeometryResult;
use crate::lightmap_bake::CutParent;
use crate::lightmap_layer::{
    self, LayerKeyContext, SegmentCapsule, SharedAtlas, geometric_digest, light_may_reach,
    start_reach,
};
use crate::reach_geometry::{TriangleBox, primitive_boxes, reach_digest};
use crate::texel_footprint::{ClipReach, TexelFrame};

/// Stage id of one cut face's estimate memo.
pub(crate) const CUT_ESTIMATE_STAGE: &str = "shadowmask_cut_estimate";

/// Bump when the entry's layout or the estimate's sampling or ranking
/// changes without its key changing.
///
/// v1: one cut face's ranked owners and offered-candidate count.
pub(crate) const CUT_ESTIMATE_VERSION: u32 = 1;

/// Every cut face's owners, and what this build traced for them.
pub(super) struct CutEstimates {
    pub(super) owners: Vec<FaceChannels>,
    pub(super) stats: EstimateStats,
}

/// Key cut face `cut`'s estimate: its sub-faces by content, the estimate's
/// parameters, and for each eligible light its range reaches (in eligible
/// order) the fields the estimate reads and the triangles its samples'
/// segments toward that light can meet.
pub(super) fn cut_estimate_key(
    cut: &CutParent,
    eligible: &[EligibleLight<'_>],
    shared: &SharedAtlas<'_>,
    scene: &EstimateScene<'_>,
    context: &LayerKeyContext,
) -> CacheKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro shadowmask cut estimate v1\0");
    for word in [
        CUT_ESTIMATE_VERSION,
        SHADOWMASK_ATLAS_STAGE_VERSION,
        lightmap_layer::LAYER_FORMAT_VERSION,
        crate::ray_traversal::TRACER_EPOCH,
        ESTIMATE_STRIDE,
        LIT_TEXEL_FLOOR,
        scene.area_sample_count,
    ] {
        hasher.update(&word.to_le_bytes());
    }
    hasher.update(&[u8::from(scene.penumbra_floor)]);
    hasher.update(&(ESTIMATE_MODE.len() as u32).to_le_bytes());
    hasher.update(ESTIMATE_MODE);
    context.fold_cut(&mut hasher, cut);
    // The footprint clip pre-pass reads each sub-face's own neighbourhood,
    // whatever the light.
    let mut clip = Vec::new();
    for face in cut.faces.clone() {
        let chart = &shared.charts[face];
        if chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
            continue;
        }
        let query = ClipReach::query_box(chart);
        clip.extend(
            scene
                .bvh
                .traverse_iterator(&query, scene.primitives)
                .flat_map(|prim| primitive_boxes(scene.geometry, prim)),
        );
    }
    hasher.update(&sorted_digest(clip));

    let bounds = parent_bounds(cut, shared);
    let reaching: Vec<&EligibleLight<'_>> = eligible
        .iter()
        .filter(|light| light_may_reach(light.light, Some(bounds)))
        .collect();
    hasher.update(&(reaching.len() as u32).to_le_bytes());
    let start = start_ball(cut, shared, bounds);
    for light in reaching {
        hasher.update(&light.spec_index.to_le_bytes());
        hasher.update(&[u8::from(light.promoted)]);
        hasher.update(&geometric_digest(light.light));
        hasher.update(&[u8::from(
            scene.embedded_emitters.is_embedded(light.source_index),
        )]);
        for c in light.light.color {
            hasher.update(&c.to_bits().to_le_bytes());
        }
        hasher.update(&light.light.intensity.to_bits().to_le_bytes());
        hasher.update(&pair_reach_digest(
            light,
            start,
            scene.bvh,
            scene.primitives,
            scene.geometry,
        ));
    }
    CacheKey::new(
        CUT_ESTIMATE_STAGE,
        CUT_ESTIMATE_VERSION,
        hasher.finalize().as_bytes(),
    )
}

/// A ball holding the start of every segment the cut face's samples trace:
/// its texel bounds' sphere, grown by the widest sub-face's start reach.
fn start_ball(
    cut: &CutParent,
    shared: &SharedAtlas<'_>,
    (min, max): (glam::Vec3, glam::Vec3),
) -> (DVec3, f64) {
    let centre = (min + max) * 0.5;
    let reach = cut
        .faces
        .clone()
        .map(|face| start_reach(&TexelFrame::for_chart(&shared.charts[face]), centre))
        .fold(0.0, f64::max);
    (
        centre.as_dvec3(),
        f64::from((max - min).length()) * 0.5 + reach,
    )
}

/// The triangles of every bake-tree primitive a segment from `start` toward
/// `light` can be offered: inside the capsule's query box and not ruled out
/// by the capsule itself.
fn pair_reach_digest(
    light: &EligibleLight<'_>,
    (centre, radius): (DVec3, f64),
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
) -> [u8; 32] {
    let capsule = SegmentCapsule::new(light.light, centre, radius);
    let query = capsule.query_box();
    sorted_digest(
        bvh.traverse_iterator(&query, primitives)
            .filter(|prim| capsule.may_meet(prim.aabb_min, prim.aabb_max))
            .flat_map(|prim| primitive_boxes(geometry, prim))
            .collect(),
    )
}

fn sorted_digest(mut triangles: Vec<TriangleBox>) -> [u8; 32] {
    triangles.sort_unstable_by_key(|t| t.id);
    triangles.dedup_by_key(|t| t.id);
    reach_digest(&triangles)
}

/// Every cut face's owners: each read from its memo when one serves, the
/// rest estimated together and written. Without a cache every cut face is
/// estimated. With `trace` false nothing is estimated: `None` unless every
/// memo serves (a section memo hit only marks what it stands in for).
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_cut_estimates(
    cut_parents: &[CutParent],
    eligible: &[EligibleLight<'_>],
    shared: &SharedAtlas<'_>,
    scene: &EstimateScene<'_>,
    memo: Option<(&StageCache, &LayerKeyContext)>,
    read: bool,
    trace: bool,
    control: &BakeControl,
) -> Option<CutEstimates> {
    let keys: Vec<Option<CacheKey>> = cut_parents
        .iter()
        .map(|cut| memo.map(|(_, context)| cut_estimate_key(cut, eligible, shared, scene, context)))
        .collect();
    let mut owners: Vec<Option<FaceChannels>> = keys
        .iter()
        .map(|key| {
            let (cache, _) = memo.filter(|_| read)?;
            let bytes = cache.get(key.as_ref()?)?;
            let owners = FaceChannels::from_bytes(&bytes);
            if owners.is_none() {
                log::warn!("[Compiler] corrupt cut-face estimate entry, re-estimating");
            }
            owners
        })
        .collect();
    let missing: Vec<usize> = (0..cut_parents.len())
        .filter(|&c| owners[c].is_none())
        .collect();
    if memo.is_some() && !cut_parents.is_empty() {
        log::info!(
            "[cache] shadowmask cut estimate: {} of {} cut face(s) hit",
            cut_parents.len() - missing.len(),
            cut_parents.len()
        );
    }
    let mut stats = EstimateStats::default();
    if !missing.is_empty() {
        if !trace {
            return None;
        }
        let started = Instant::now();
        let subset: Vec<CutParent> = missing.iter().map(|&c| cut_parents[c].clone()).collect();
        let estimate = estimate_cut_owners(
            &subset,
            eligible,
            shared,
            scene.bvh,
            scene.primitives,
            scene.geometry,
            scene.area_sample_count,
            scene.penumbra_floor,
            scene.embedded_emitters,
            control,
        );
        for (&c, channels) in missing.iter().zip(estimate.owners) {
            if let (Some((cache, _)), Some(key)) = (memo, &keys[c]) {
                cache.put(key, &channels.to_bytes());
            }
            owners[c] = Some(channels);
        }
        stats = EstimateStats {
            cut_faces: missing.len(),
            samples: estimate.samples,
            traces: estimate.traces,
            elapsed: started.elapsed(),
        };
    }
    Some(CutEstimates {
        owners: owners
            .into_iter()
            .map(|owners| owners.expect("every cut face is estimated or served"))
            .collect(),
        stats,
    })
}
