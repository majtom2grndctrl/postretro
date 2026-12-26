// Per-chart light-layer walk: the clipped `(light, chart)` bake with its tile
// shaft cull, the reach-culled walk and verify mode's re-walk, and the shared
// chart texel iterator.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use std::cell::{Cell, OnceCell};
use std::sync::OnceLock;

use glam::Vec3;

#[cfg(test)]
use super::CoveredChartTexel;
#[cfg(test)]
use super::LayerTexel;
use super::SharedAtlas;
use super::chart_cull::ExactSkips;
#[cfg(test)]
use super::chart_records::remap_chart;
use super::chart_records::{
    ChartRecords, ChartTexel, TILE_BLOCKED, TILE_CLEAR, TILE_UNTESTED, chart_texel_count,
};
use super::reach_walk::{ReachTally, ReachWalk, check_rewalk};
use super::shaft_cull::{SHAFT_TILE_TEXELS, ShaftCull, ShaftScene};
#[cfg(test)]
use super::skip_stats::{ChartTally, ReachPhase, TexelTally, TileTally};
use super::texel_diff::{ChartBaseline, DirtyTexels, mark_crossing_texels, mark_verdict_tiles};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::chart_raster::{chart_interior_dims, chart_texel_seed, chart_texel_world_position};
use crate::geometry::GeometryResult;
#[cfg(test)]
use crate::lightmap_bake::light_texel_is_covered;
use crate::lightmap_bake::light_texel_reached;
use crate::lightmap_reach::ChartReach;
use crate::map_data::{LightType, MapLight};
#[cfg(test)]
use crate::ray_traversal::Occluder;
use crate::ray_traversal::{AtSky, segment_clear_remembering};
use crate::texel_footprint::{
    ClipBand, ClipReach, ProbeEarlyOut, TexelFrame, TexelSampler, TexelSite, lead_in_clear,
};

/// [`bake_light_layer_chart_reached`] without a reach index: the walk the
/// test-only bakes take.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer_chart_controlled(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitter: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    control: &BakeControl,
) -> Vec<LayerTexel> {
    bake_light_layer_chart_reached(
        light,
        atlas,
        face_idx,
        bvh,
        primitives,
        geometry,
        area_sample_count,
        penumbra_floor,
        embedded_emitter,
        exact_skips,
        shaft_scene,
        None,
        control,
    )
}

/// One `(light, chart)` walk's records and how its reached texels came to
/// be: walked this build (`retraced`), or copied from a baseline.
pub(crate) struct ChartWalk {
    pub(crate) records: ChartRecords,
    pub(crate) retraced: u64,
    pub(crate) copied: u64,
    /// Shaft-cull tiles over the chart (`chart_tile_count`) and those this
    /// walk re-derived a texel in: the lightmap stage's progress units. A
    /// tile with every texel copied, unreached or reach-skipped did no work.
    pub(crate) tiles: usize,
    pub(crate) fresh_tiles: usize,
    /// The chart-interior index of every texel walked, in order.
    #[cfg(test)]
    pub(crate) retraced_locals: Vec<u32>,
}

/// Bake one `(light, chart)` contribution's chart-relative records.
///
/// This is the outermost governed unit for every light-layer bake path. Keeping
/// admission here lets callers choose a single Rayon level without nesting a
/// governor entry around the established per-chart work.
///
/// `embedded_emitter` is the light's flag from the stage's
/// [`EmbeddedEmitters`](crate::texel_footprint::EmbeddedEmitters), tested
/// once per light, never per chart. `shaft_scene` holds the bake's map-wide
/// [`ShaftScene`]: the first walk that builds a shaft test (a point or spot
/// light, with the shaft cull on) fills it inside its permit, and later walks
/// share it. A sun, or a walk with the shaft cull off, never builds it.
/// `reach` culls the pair when the stage's reach index rules it out
/// ([`ReachWalk::culled_chart`]). With `baseline`, only the texels the
/// warm diff names re-trace; every other reached texel copies its record.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_chart_records(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitter: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    reach: Option<ReachWalk<'_>>,
    baseline: Option<ChartBaseline<'_>>,
    control: &BakeControl,
) -> ChartWalk {
    chart_records_clipped(
        light,
        atlas,
        face_idx,
        bvh,
        primitives,
        geometry,
        area_sample_count,
        penumbra_floor,
        ProbeEarlyOut::for_light(embedded_emitter),
        true,
        exact_skips,
        shaft_scene,
        reach,
        baseline,
        control,
    )
}

/// [`bake_chart_records`] with no baseline, as atlas-layer texels in walk
/// order: the test-only bakes' form.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer_chart_reached(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitter: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    reach: Option<ReachWalk<'_>>,
    control: &BakeControl,
) -> Vec<LayerTexel> {
    bake_light_layer_chart_clipped(
        light,
        atlas,
        face_idx,
        bvh,
        primitives,
        geometry,
        area_sample_count,
        penumbra_floor,
        ProbeEarlyOut::for_light(embedded_emitter),
        true,
        exact_skips,
        shaft_scene,
        reach,
        control,
    )
}

/// [`chart_records_clipped`] with no baseline, remapped to atlas-layer
/// texels through the chart's placement and the light's colour: what the
/// partition fold reads.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn bake_light_layer_chart_clipped(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    early_out: ProbeEarlyOut,
    skip_unreachable_clips: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    reach: Option<ReachWalk<'_>>,
    control: &BakeControl,
) -> Vec<LayerTexel> {
    let walk = chart_records_clipped(
        light,
        atlas,
        face_idx,
        bvh,
        primitives,
        geometry,
        area_sample_count,
        penumbra_floor,
        early_out,
        skip_unreachable_clips,
        exact_skips,
        shaft_scene,
        reach,
        None,
        control,
    );
    let mut texels = Vec::with_capacity(walk.records.texels.len());
    remap_chart(light, atlas, face_idx, &walk.records.texels, &mut texels);
    texels
}

/// [`bake_chart_records`] with the clip pre-pass optional: without it every
/// texel traces its clip segments, the reference the pre-pass must reproduce
/// bit for bit.
///
/// With the shaft cull on, the chart splits into [`SHAFT_TILE_TEXELS`]-square
/// tiles from its first interior texel, and each tile is tested once, on its
/// first covered texel ([`ShaftCull::tile_clear`]). A clear tile's covered
/// texels store the sampler's all-clear value
/// ([`TexelSampler::clear_visibility`]): 1.0, or for an area light 0 where no
/// lattice sample carries weight. They trace nothing: no shadow, clip or
/// lead-in segment. The occluder caches change only on a hit, so they leave a
/// clear tile as the unculled walk would. The direct term and the records are unchanged.
///
/// With `reach` culling the pair, a covered texel whose own slab touches
/// open leaves only stores visibility 0 and traces nothing; every other
/// texel traces as a kept pair's does. With verify on, the pair is then
/// walked again as a kept pair, inside this permit, and every record must
/// match bit for bit; a mismatch is recorded for the stage to fail on.
#[allow(clippy::too_many_arguments)]
fn chart_records_clipped(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    early_out: ProbeEarlyOut,
    skip_unreachable_clips: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    reach: Option<ReachWalk<'_>>,
    baseline: Option<ChartBaseline<'_>>,
    control: &BakeControl,
) -> ChartWalk {
    // One permit covers the clip pre-pass, the shaft scene, the reach
    // index's chart data, the walk and verify mode's re-walk, so pause and
    // the concurrency cap apply to all of them. The re-walk never enters the
    // governor again and never advances progress.
    let _permit = control.governor().enter();
    let culled = reach
        .as_ref()
        .and_then(|walk| walk.culled_chart(face_idx, &atlas.charts[face_idx], exact_skips));
    let walk = |culled: Option<&ChartReach>,
                tally: Option<&ReachTally>,
                baseline: Option<ChartBaseline<'_>>| {
        walk_chart(
            light,
            atlas,
            face_idx,
            (bvh, primitives, geometry),
            TexelSampler::with_early_out(light, area_sample_count, penumbra_floor, early_out),
            skip_unreachable_clips,
            exact_skips,
            shaft_scene,
            culled,
            tally,
            baseline,
        )
    };
    #[cfg(test)]
    let note = |phase| {
        if let Some(stats) = exact_skips.stats {
            stats.note_reach(phase, face_idx);
        }
    };
    #[cfg(test)]
    if culled.is_some() {
        note(ReachPhase::CulledWalk);
    }
    let mut walked = walk(culled, reach.as_ref().map(|reach| reach.tally), baseline);
    if let (Some(reach), Some(_)) = (&reach, culled) {
        ReachTally::add(&reach.tally.pairs_culled, 1);
        if reach.verify {
            #[cfg(test)]
            note(ReachPhase::Rewalk);
            // Fresh occluder caches, every other production skip on.
            let kept = walk(None, None, None);
            ReachTally::add(&reach.tally.pairs_rewalked, 1);
            if check_rewalk(
                reach,
                light.origin,
                atlas,
                face_idx,
                &walked.records.texels,
                &kept.records.texels,
            ) {
                // The stage fails; the layer cache keeps the kept walk's
                // records, so no later build reads the culled ones.
                walked = kept;
            }
        }
    }
    control.advance_fresh(walked.fresh_tiles);
    control.advance_cached(walked.tiles - walked.fresh_tiles);
    walked
}

/// One `(light, chart)` walk, inside the caller's permit; `culled` is the
/// chart's reach when the pair is culled. A texel is recorded where the
/// light reaches it at some colour ([`light_texel_reached`]); with
/// `baseline`, a texel the diff leaves clean copies the baseline's record.
#[allow(clippy::too_many_arguments)]
fn walk_chart(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    (bvh, primitives, geometry): (&bvh::bvh::Bvh<f32, 3>, &[BvhPrimitive], &GeometryResult),
    sampler: TexelSampler,
    skip_unreachable_clips: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    culled: Option<&ChartReach>,
    tally: Option<&ReachTally>,
    baseline: Option<ChartBaseline<'_>>,
) -> ChartWalk {
    let chart = &atlas.charts[face_idx];
    let capacity = chart_texel_count(chart) as usize;
    let mut texels = Vec::with_capacity(capacity);
    let frame = TexelFrame::for_chart(chart);
    // A culled pair whose every texel skips traces nothing, so it needs
    // neither the clip pre-pass nor a shaft test.
    let traces = culled.is_none_or(|reach| !reach.skips_all());
    let band = ClipBand::for_chart(chart);
    // Light-independent, but partitions bake per light; it costs little
    // beside the light's rays. Built on the first texel that walks.
    let clip_reach = OnceCell::new();
    let clip_reach = || {
        clip_reach
            .get_or_init(|| {
                (traces && skip_unreachable_clips && sampler.is_footprint())
                    .then(|| ClipReach::rasterized(chart, bvh, primitives, geometry))
            })
            .as_ref()
    };
    // `ShaftCull::new` declines a sun; checking first keeps a sun's walk
    // from building the map-wide scene it would never read. Other workers
    // wait on this init while holding their permits, which is safe only
    // because `ShaftScene::new` is serial and takes no lock or permit: keep
    // it that way. Built on the first texel that walks, or by the diff.
    let shaft_cell = OnceCell::new();
    let shaft = || {
        shaft_cell
            .get_or_init(|| {
                if traces && exact_skips.shaft_cull && light.light_type != LightType::Directional {
                    let scene = shaft_scene.get_or_init(|| ShaftScene::new(primitives, geometry));
                    ShaftCull::new(
                        light, chart, &sampler, &frame, scene, bvh, primitives, geometry,
                    )
                } else {
                    None
                }
            })
            .as_ref()
    };
    let (width, height) = chart_interior_dims(chart);
    let tiles_wide = (width + SHAFT_TILE_TEXELS - 1) / SHAFT_TILE_TEXELS;
    let tile_count = (tiles_wide * ((height + SHAFT_TILE_TEXELS - 1) / SHAFT_TILE_TEXELS)) as usize;
    // Each tile's verdict once tested. One thread walks the chart, so the
    // verdicts sit beside the occluder caches with no synchronisation.
    let mut verdicts: Vec<Option<bool>> = vec![None; tile_count];
    let mut fresh_tile = vec![false; tile_count];
    // The warm diff: the texels its edit can reach re-trace.
    let mut dirty = DirtyTexels::new(width, height);
    if let Some(baseline) = baseline.filter(|baseline| !baseline.changed.is_empty()) {
        mark_crossing_texels(light, chart, &sampler, &frame, baseline.changed, &mut dirty);
        if !baseline.records.tiles.is_empty()
            && let Some(shaft) = shaft()
        {
            #[cfg(test)]
            let force_clear = exact_skips.force_clear;
            #[cfg(not(test))]
            let force_clear = false;
            mark_verdict_tiles(
                shaft,
                baseline.records,
                baseline.changed,
                tiles_wide,
                &mut verdicts,
                &mut dirty,
                force_clear,
            );
        }
    }
    let mut stored = baseline.map(|baseline| baseline.records.texels.iter().peekable());
    let (mut retraced, mut copied) = (0u64, 0u64);
    #[cfg(test)]
    let mut retraced_locals = Vec::new();
    #[cfg(test)]
    let mut tallies = exact_skips
        .stats
        .map(|_| vec![TileTally::default(); tile_count]);
    #[cfg(test)]
    let mut texel_tallies = Vec::new();
    // One chart's texels are walked in order on one thread, so the occluder
    // caches stay local to this `(light, chart)` unit. Wall-clip segments keep
    // their own: they run between the light's rays and would otherwise evict
    // the triangle that shadows the next texel. The caches only reorder work;
    // no answer depends on them.
    let last_occluder = Cell::new(None);
    let clip_occluder = Cell::new(None);
    let at_sky = AtSky::for_light(light);
    let (mut skipped, mut traced_in_culled) = (0u64, 0u64);
    for_each_light_layer_chart_texel(atlas, face_idx, |sample| {
        let local = (sample.ty * width + sample.tx) as u32;
        let baseline_record = stored.as_mut().and_then(|stored| {
            while stored.next_if(|texel| texel.local < local).is_some() {}
            stored.next_if(|texel| texel.local == local).copied()
        });
        if !light_texel_reached(light, sample.world_p, sample.surface_normal) {
            return;
        }
        if let Some(record) = baseline_record.filter(|_| !dirty.get(sample.tx, sample.ty)) {
            copied += 1;
            texels.push(record);
            return;
        }
        retraced += 1;
        #[cfg(test)]
        retraced_locals.push(local);
        let site = TexelSite {
            world_p: sample.world_p,
            normal: sample.surface_normal,
            seed: sample.seed,
            frame,
            may_clip: clip_reach().is_none_or(|reach| reach.may_clip(sample.tx, sample.ty)),
        };
        let (tile_x, tile_y) = (sample.tx / SHAFT_TILE_TEXELS, sample.ty / SHAFT_TILE_TEXELS);
        let tile = (tile_y * tiles_wide + tile_x) as usize;
        #[cfg(test)]
        let traced = TracedSegments::default();
        #[cfg(test)]
        let tested = Cell::new(false);
        #[cfg(test)]
        let (occluders, skipped_before) = ([last_occluder.get(), clip_occluder.get()], skipped);
        let trace = |from, to| {
            #[cfg(test)]
            traced.shadow.set(traced.shadow.get() + 1);
            segment_clear_remembering(bvh, primitives, geometry, from, to, at_sky, &last_occluder)
        };
        let reach = |from, to| {
            #[cfg(test)]
            traced.clip.set(traced.clip.get() + 1);
            let wall = AtSky::Blocked;
            segment_clear_remembering(bvh, primitives, geometry, from, to, wall, &clip_occluder)
        };
        let lead_in = |from, to| {
            #[cfg(test)]
            traced.lead_in.set(traced.lead_in.get() + 1);
            lead_in_clear(bvh, primitives, geometry, &band, from, to)
        };
        let visibility = (|| {
            if let Some(reach) = culled {
                // Skipped texels write no occluder; the tracer's answer never
                // depends on the caches (build_pipeline.md §Ray traversal).
                if reach.skips(sample.tx, sample.ty) {
                    skipped += 1;
                    return 0.0;
                }
                traced_in_culled += 1;
            }
            if let Some(shaft) = shaft() {
                let clear = *verdicts[tile].get_or_insert_with(|| {
                    #[cfg(test)]
                    tested.set(true);
                    #[cfg(test)]
                    if exact_skips.force_clear {
                        return true;
                    }
                    shaft.tile_clear(tile_x, tile_y)
                });
                if clear {
                    #[cfg(test)]
                    if exact_skips.verify {
                        verify_clear_texel(
                            light,
                            &site,
                            &sampler,
                            (bvh, primitives, geometry),
                            &band,
                            [&last_occluder, &clip_occluder],
                        );
                        if let Some(stats) = exact_skips.stats {
                            stats.add_verified_texel();
                        }
                    }
                    // 1, or an area light's value with every segment clear.
                    return sampler.clear_visibility(light, &site);
                }
            }
            sampler.visibility(light, &site, trace, reach, lead_in)
        })();
        if !culled.is_some_and(|reach| reach.skips(sample.tx, sample.ty)) {
            fresh_tile[tile] = true;
        }
        // The bake's stored form (`light_texel_contribution_and_visibility_with`):
        // a non-positive visibility stores 0.
        let raw_visibility = if visibility <= 0.0 { 0.0 } else { visibility };
        #[cfg(test)]
        if let Some(tallies) = tallies.as_mut() {
            let tally = &mut tallies[tile];
            tally.covered += 1;
            tally.first_covered.get_or_insert((sample.tx, sample.ty));
            tally.tests += u32::from(tested.get());
            tally.clear = verdicts.get(tile).copied().flatten();
            tally.shadow += traced.shadow.get();
            tally.clip += traced.clip.get();
            tally.lead_in += traced.lead_in.get();
            texel_tallies.push(TexelTally {
                texel: (sample.tx, sample.ty),
                occluders,
                skipped: skipped > skipped_before,
                visibility: Some(raw_visibility),
            });
        }
        texels.push(ChartTexel {
            local,
            raw_visibility,
        });
    });
    #[cfg(test)]
    if let (Some(stats), Some(tiles)) = (exact_skips.stats, tallies) {
        stats.push_chart(ChartTally {
            light_origin: light.origin.as_vec3().to_array(),
            face: face_idx,
            dims: (width, height),
            tiles_wide,
            tiles,
            culled: culled.is_some(),
            texels: texel_tallies,
        });
    }
    if let Some(tally) = tally {
        ReachTally::add(&tally.texels_skipped, skipped);
        ReachTally::add(&tally.texels_traced_in_culled, traced_in_culled);
    }
    // A tile the walk never tested keeps the verdict its copied texels
    // were stored under.
    let carried = baseline
        .map(|baseline| baseline.records.tiles.as_slice())
        .filter(|tiles| tiles.len() == tile_count);
    let tiles = if shaft_cell.get().is_some_and(Option::is_some) || carried.is_some() {
        verdicts
            .iter()
            .enumerate()
            .map(|(tile, verdict)| match verdict {
                Some(true) => TILE_CLEAR,
                Some(false) => TILE_BLOCKED,
                None => carried.map_or(TILE_UNTESTED, |carried| carried[tile]),
            })
            .collect()
    } else {
        Vec::new()
    };
    ChartWalk {
        records: ChartRecords { texels, tiles },
        retraced,
        copied,
        tiles: tile_count,
        fresh_tiles: fresh_tile.iter().filter(|&&fresh| fresh).count(),
        #[cfg(test)]
        retraced_locals,
    }
}

/// Segments one texel traced, by kind.
#[cfg(test)]
#[derive(Default)]
struct TracedSegments {
    shadow: Cell<u32>,
    clip: Cell<u32>,
    lead_in: Cell<u32>,
}

/// Verify mode: trace a clear tile's covered texel as the unculled walk
/// would, with copies of both occluder caches as the walk holds them here,
/// and require exactly the skip's value (1.0, or an area light's
/// [`TexelSampler::clear_visibility`]) with both copies unchanged, as the
/// skip leaves the caches.
#[cfg(test)]
fn verify_clear_texel(
    light: &MapLight,
    site: &TexelSite,
    sampler: &TexelSampler,
    (bvh, primitives, geometry): (&bvh::bvh::Bvh<f32, 3>, &[BvhPrimitive], &GeometryResult),
    band: &ClipBand,
    [last_occluder, clip_occluder]: [&Cell<Option<Occluder>>; 2],
) {
    let shadow = Cell::new(last_occluder.get());
    let clip = Cell::new(clip_occluder.get());
    let visibility = sampler.visibility(
        light,
        site,
        |from, to| {
            let at_sky = AtSky::for_light(light);
            segment_clear_remembering(bvh, primitives, geometry, from, to, at_sky, &shadow)
        },
        |from, to| {
            let wall = AtSky::Blocked;
            segment_clear_remembering(bvh, primitives, geometry, from, to, wall, &clip)
        },
        |from, to| lead_in_clear(bvh, primitives, geometry, band, from, to),
    );
    let skipped = sampler.clear_visibility(light, site);
    assert!(
        visibility == skipped,
        "shaft cull: a clear tile's texel at {:?} traces visibility {visibility}, not {skipped}, \
         toward a light at {:?}",
        site.world_p,
        light.origin
    );
    assert_eq!(
        (shadow.get(), clip.get()),
        (last_occluder.get(), clip_occluder.get()),
        "shaft cull: tracing a clear tile's texel at {:?} moved an occluder cache",
        site.world_p
    );
}

/// [`bake_light_layer_chart_controlled`], floored, tracing every texel's clip
/// segments: the reference the clip pre-pass is checked against, with the
/// light's `embedded_emitter` flag as the stage would pass it. It is free of
/// the pre-pass only; `exact_skips` still sets the shaft cull.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer_chart_without_clip_prepass(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    embedded_emitter: bool,
    exact_skips: ExactSkips,
    shaft_scene: &OnceLock<ShaftScene>,
    control: &BakeControl,
) -> Vec<LayerTexel> {
    bake_light_layer_chart_clipped(
        light,
        atlas,
        face_idx,
        bvh,
        primitives,
        geometry,
        area_sample_count,
        true,
        ProbeEarlyOut::for_light(embedded_emitter),
        false,
        exact_skips,
        shaft_scene,
        None,
        control,
    )
}

/// Walk one `(light, chart)` using the exact lightmap raster path, retaining
/// only texels with a direct contribution before visibility is sampled.
#[cfg(test)]
pub(crate) fn visit_light_chart_coverage_controlled(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    control: &BakeControl,
    mut visit_covered: impl FnMut(CoveredChartTexel),
) {
    let _permit = control.governor().enter();
    for_each_light_layer_chart_texel(atlas, face_idx, |sample| {
        if light_texel_is_covered(light, sample.world_p, sample.surface_normal) {
            visit_covered(CoveredChartTexel {
                idx: sample.idx,
                layer: atlas.placements[face_idx].layer,
            });
        }
    });
    control.advance_fresh(1);
}

#[derive(Clone, Copy)]
pub(crate) struct ChartWalkSample {
    /// Within-layer atlas index. Only tests read it from a light walk: the
    /// stage's layer coverage comes from `LayerChartIndex`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub idx: u32,
    /// Interior texel coordinates within the chart.
    pub tx: i32,
    pub ty: i32,
    pub world_p: Vec3,
    pub surface_normal: Vec3,
    pub seed: u64,
}

/// Walk one chart without acquiring a governor permit. Parallel bake work
/// enters once at its outermost boundary, so pause and the shared concurrency
/// cap apply to every chart: callers acquire the permit around this walk and
/// any setup in the same parallel item, then advance by one.
pub(crate) fn for_each_light_layer_chart_texel(
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    mut sample_texel: impl FnMut(ChartWalkSample),
) {
    let chart = &atlas.charts[face_idx];
    for_each_chart_interior_texel(atlas, face_idx, |tx, ty, idx| {
        sample_texel(ChartWalkSample {
            idx,
            tx,
            ty,
            world_p: chart_texel_world_position(chart, tx, ty),
            surface_normal: chart.normal,
            seed: chart_texel_seed(chart, tx, ty),
        });
    });
}

/// The chart-interior texels of one chart, `(tx, ty, within-layer index)`,
/// in chart row-major order whatever the placement's orientation, so every
/// sequential per-chart state sees the same texel order. A degenerate chart
/// has none. Both the light walk above and the layer's coverage-only walk
/// (`LayerChartIndex::walk`) iterate through here, so they cover the same
/// texels.
pub(crate) fn for_each_chart_interior_texel(
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    mut texel: impl FnMut(i32, i32, u32),
) {
    let placement = &atlas.placements[face_idx];
    let chart = &atlas.charts[face_idx];
    if chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
        return;
    }
    let (interior_w, interior_h) = chart_interior_dims(chart);
    for ty in 0..interior_h {
        for tx in 0..interior_w {
            let (atlas_x, atlas_y) = placement.interior_texel(tx, ty);
            // Within-layer index — the atlas layer lives in the enclosing
            // `LightmapLayer.target_layer`, not folded into `idx`.
            texel(tx, ty, atlas_y as u32 * atlas.atlas_width + atlas_x as u32);
        }
    }
}
