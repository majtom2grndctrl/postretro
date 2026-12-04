// Animated lightmap stages: chunks, weight-map bake or cache load, unlit cull, compact layout, block stamping.
// See: context/lib/build_pipeline.md §Build Cache

use std::sync::Arc;
use std::time::Duration;

use bvh::bvh::Bvh;
use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::lightmap::LightmapSection;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::animated_light_weight_maps::{WeightMapBake, WeightMapInputs};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::chart_raster::ChartPlacement;
use crate::governor::Governor;
use crate::light_namespaces::AnimatedBakedLights;
use crate::lightmap_bake::{BlockLayout, Chart, CutParent, LightmapConfig, cut_map_key_bytes};
use crate::lightmap_layer::{SharedAtlas, atlas_layout_fingerprint};
use crate::map_data::MapData;
use crate::reporter::{Reporter, UnitKind};
use crate::texel_footprint::EmbeddedEmitters;
use crate::texel_step_detector::{CutSites, TexelStepReport};
use crate::{
    Args, animated_atlas_layout, animated_block_ids, animated_light_chunks,
    animated_light_weight_maps, cache, geometry,
};

/// What the AnimatedLightChunks and AnimatedWeightMaps stages read: the
/// post-cut world and the static atlas their charts are placed in.
pub(super) struct AnimatedLightInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a MapData,
    pub(super) geo_result: &'a geometry::GeometryResult,
    pub(super) bvh: &'a Bvh<f32, 3>,
    pub(super) bvh_primitives: &'a [BvhPrimitive],
    pub(super) bvh_section: &'a BvhSection,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) animated_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) lightmap_section: &'a LightmapSection,
    pub(super) face_charts: &'a [Chart],
    pub(super) face_placements: &'a [ChartPlacement],
    pub(super) lightmap_layout: &'a BlockLayout,
    pub(super) atlas_width: u32,
    pub(super) atlas_height: u32,
    pub(super) static_atlas_layer_count: u32,
    pub(super) cut_parents: &'a [CutParent],
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) final_lightmap_density: f32,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Vec<(&'static str, Duration)>,
}

/// Ids 24 and 25 after the unlit-chunk cull and compact layout, the BVH
/// leaves' chunk ranges, and each face's animated block for the stamp.
pub(super) struct AnimatedLighting {
    pub(super) animated_light_chunks_section: Option<AnimatedLightChunksSection>,
    pub(super) animated_light_weight_maps_section: Option<AnimatedLightWeightMapsSection>,
    pub(super) bvh_chunk_ranges: Vec<(u32, u32)>,
    pub(super) animated_face_blocks: Option<Vec<Option<u32>>>,
}

/// The AnimatedLightChunks and AnimatedWeightMaps stages, then the
/// unlit-chunk cull and the compact animated atlas layout.
pub(super) fn run_animated_light_stages(
    inputs: AnimatedLightInputs<'_, '_>,
) -> anyhow::Result<AnimatedLighting> {
    let AnimatedLightInputs {
        args,
        map_data,
        geo_result,
        bvh,
        bvh_primitives,
        bvh_section,
        animated_baked_lights,
        animated_embedded_emitters,
        lightmap_section,
        face_charts,
        face_placements,
        lightmap_layout,
        atlas_width,
        atlas_height,
        static_atlas_layer_count,
        cut_parents,
        lightmap_config,
        final_lightmap_density,
        stage_cache,
        governor,
        reporter,
        timings,
    } = inputs;
    let (animated_chunk_lights, _) = animated_baked_lights.to_parallel_vecs();

    let stage_start = begin_stage(reporter.as_ref(), StageId::AnimatedLightChunks);
    // Returns a parallel chunk-range table indexed by BVH leaf slot; pack stamps
    // it onto the on-disk `BvhLeaf` records at serialization time. Empty section
    // signals no animated lights — no placeholder record is emitted.
    let (animated_light_chunks_section, bvh_chunk_ranges) =
        animated_light_chunks::build_placed_animated_light_chunks(
            bvh_section,
            animated_baked_lights,
            face_charts,
            face_placements,
            &geo_result.face_index_ranges,
            final_lightmap_density,
        );
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::AnimatedLightChunks,
        UnitKind::Fresh,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::AnimatedLightChunks,
        stage_start,
        !animated_light_chunks_section.chunks.is_empty(),
    );

    let stage_start = begin_stage(reporter.as_ref(), StageId::AnimatedWeightMaps);
    let animated_weight_progress =
        stage_units::declare(reporter.as_ref(), StageId::AnimatedWeightMaps);
    let animated_weight_control = BakeControl::new(Arc::clone(governor), &animated_weight_progress);
    let animated_light_weight_maps_section = if animated_light_chunks_section.chunks.is_empty() {
        // No weight map to bake, so only the probe-point bakes' flags warn.
        warn_embedded_emitters(
            &crate::texel_footprint::EmbeddedEmitters::default(),
            animated_embedded_emitters,
            animated_baked_lights,
            &map_data.light_source_labels,
        );
        None
    } else {
        let wm_inputs = animated_light_weight_maps::WeightMapInputs {
            bvh,
            primitives: bvh_primitives,
            geometry: geo_result,
            chunk_section: &animated_light_chunks_section,
            lights: &animated_chunk_lights,
            face_charts,
            face_placements,
            layout: lightmap_layout,
            atlas_width,
            atlas_height,
            static_atlas_layer_count,
            area_sample_count: args.soft_shadow_samples,
            cut_parents,
            penumbra_floor: lightmap_config.penumbra_floor,
            step_threshold: crate::texel_step_detector::TEXEL_STEP_THRESHOLD,
        };

        let bake = bake_or_load_weight_maps(
            &wm_inputs,
            final_lightmap_density,
            stage_cache.as_ref(),
            &animated_weight_control,
            animated_baked_lights,
            &map_data.light_source_labels,
            animated_embedded_emitters,
        )?;
        if let Some(dump) = &args.chart_dump {
            crate::chart_dump::capture::dump_animated_weight_maps(dump, &wm_inputs, &bake.section)?;
        }
        Some(bake)
    };
    stage_units::close(&animated_weight_progress);
    let weight_map_step_elapsed = animated_light_weight_maps_section
        .as_ref()
        .map_or(Duration::ZERO, |bake| bake.texel_step_elapsed);
    let animated_light_weight_maps_section =
        animated_light_weight_maps_section.map(|bake| bake.section);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::AnimatedWeightMaps,
        stage_start,
        animated_light_weight_maps_section.is_some(),
    );
    // As under the lightmap bake: the weight-map detector's CPU time summed
    // over workers, so it can exceed the wall time of the line above.
    timings.push(("  TexelSteps", weight_map_step_elapsed));

    // Drop chunks the bake found unlit before sizing the animated atlas: the
    // influence-sphere chunk selection over-includes occluded and back-facing
    // receivers, and each one would otherwise hold atlas texels and compose
    // tiles. The survivors are repacked into the compact paged atlas; the
    // budget is checked on the pages that layout allocates. Both cache paths
    // run this, so warm and cold builds write identical sections.
    let (
        animated_light_chunks_section,
        animated_light_weight_maps_section,
        bvh_chunk_ranges,
        animated_face_blocks,
    ) = match animated_light_weight_maps_section {
        Some(weight_maps) => {
            let culled = animated_light_weight_maps::cull_unlit_chunks(
                &animated_light_chunks_section,
                weight_maps,
                &bvh_chunk_ranges,
                lightmap_layout,
                atlas_width,
            );
            let mut weight_maps = culled.weight_maps;
            let face_blocks = if weight_maps.chunk_rects.is_empty() {
                None
            } else {
                layout_animated_atlas(
                    &mut weight_maps,
                    &culled.chunk_section,
                    geo_result,
                    lightmap_layout,
                    atlas_width,
                    lightmap_section.blocks.is_empty(),
                )?
            };
            (
                culled.chunk_section,
                Some(weight_maps),
                culled.leaf_chunk_ranges,
                face_blocks,
            )
        }
        None => (animated_light_chunks_section, None, bvh_chunk_ranges, None),
    };

    let (animated_light_chunks_section, animated_light_weight_maps_section) =
        if animated_light_chunks_section.chunks.is_empty() {
            // Every candidate culled (or none existed): emit neither section,
            // the same shape as a map without animated lights.
            (None, None)
        } else {
            (
                Some(animated_light_chunks_section),
                animated_light_weight_maps_section,
            )
        };
    Ok(AnimatedLighting {
        animated_light_chunks_section,
        animated_light_weight_maps_section,
        bvh_chunk_ranges,
        animated_face_blocks,
    })
}

/// Load the animated-light weight maps from the stage cache, or bake them and
/// store the result with the texel-step report the bake found. Either way the
/// report logs once, here, on the caller's thread, naming each light by its
/// source label: `animated_lights` is the list `wm_inputs.lights` was taken
/// from, in order. `probe_embedded_emitters` are the probe-point bakes'
/// emitter flags, keyed alike ([`crate::animated_direct_sh_bake::embedded_emitters`]);
/// each light either set flags warns once, here. Fails when an animated
/// face's chart leaves its lightmap cell block.
pub(super) fn bake_or_load_weight_maps(
    wm_inputs: &WeightMapInputs<'_>,
    final_lightmap_density: f32,
    stage_cache: Option<&cache::StageCache>,
    animated_weight_control: &BakeControl,
    animated_lights: &AnimatedBakedLights<'_>,
    light_source_labels: &[String],
    probe_embedded_emitters: &EmbeddedEmitters,
) -> anyhow::Result<WeightMapBake> {
    debug_assert_eq!(animated_lights.len(), wm_inputs.lights.len());
    let wm_key = weight_map_cache_key(
        wm_inputs,
        final_lightmap_density,
        crate::ray_traversal::TRACER_EPOCH,
    );
    // Tested every compile, warm or cold, on the cut geometry the stage
    // bakes, and warned here once per light: the flags read only the keyed
    // lights and geometry, so a cached entry was baked under the same ones.
    let embedded_emitters =
        animated_light_weight_maps::embedded_emitters(wm_inputs, animated_weight_control);
    warn_embedded_emitters(
        &embedded_emitters,
        probe_embedded_emitters,
        animated_lights,
        light_source_labels,
    );

    let cached = stage_cache.and_then(|c| c.get(&wm_key)).and_then(|bytes| {
        let sites = CutSites::new(wm_inputs.cut_parents, wm_inputs.face_charts);
        let Some((report, rest)) = TexelStepReport::parse(&bytes, wm_inputs.lights.len(), &sites)
        else {
            log::warn!(
                "[cache] corrupt animated_lm_weight_maps entry, re-baking: malformed texel-step report"
            );
            return None;
        };
        let Some((entry_keys, section_bytes)) = split_entry_keys(rest) else {
            log::warn!(
                "[cache] corrupt animated_lm_weight_maps entry, re-baking: malformed entry key list"
            );
            return None;
        };
        AnimatedLightWeightMapsSection::from_bytes(section_bytes)
            .map_err(|e| e.to_string())
            .and_then(|section| match section.consistency_error() {
                None => Ok(section),
                Some(error) => Err(error),
            })
            .map_err(|e| {
                log::warn!("[cache] corrupt animated_lm_weight_maps entry, re-baking: {e}")
            })
            .ok()
            .map(|section| (section, report, entry_keys))
    });

    let bake = if let Some((section, texel_steps, entry_keys)) = cached {
        log::info!("[cache] animated_lm_weight_maps hit");
        // The hit stands in for every (face, light) entry it was assembled
        // from: they stay live for the next edit.
        if let Some(cache) = stage_cache {
            for input in &entry_keys {
                cache.mark_used(&animated_light_weight_maps::weight_map_entry_cache_key(
                    input,
                ));
            }
        }
        // The miss path's unit: one (face, light) entry, each listed by the hit.
        animated_weight_control.publish_total(entry_keys.len());
        // Cache-hit fast-advance on the orchestrator thread: honor pause only,
        // no permit (the parallel bake path is what needs a permit).
        animated_weight_control.governor().checkpoint();
        animated_weight_control.advance_cached(entry_keys.len());
        WeightMapBake {
            section,
            texel_steps,
            texel_step_elapsed: Duration::ZERO,
            entries: None,
            entry_keys,
        }
    } else {
        log::info!("[cache] animated_lm_weight_maps miss");
        let bake = animated_light_weight_maps::bake_animated_light_weight_maps_memoized(
            wm_inputs,
            &embedded_emitters,
            stage_cache,
            animated_weight_control,
        )
        .map_err(|e| anyhow::anyhow!("Animated weight-map bake failed: {e}"))?;
        if let Some(entries) = &bake.entries {
            log_entry_counts(entries, animated_lights, light_source_labels);
        }
        if let Some(c) = stage_cache {
            // The report leads the entry, so a hit never has the section
            // without the warnings its bake found; the (face, light) entry
            // keys follow it.
            c.put(
                &wm_key,
                &[
                    bake.texel_steps.to_bytes(),
                    entry_key_bytes(&bake.entry_keys),
                    bake.section.to_bytes(),
                ]
                .concat(),
            );
        }
        bake
    };
    bake.texel_steps.log("animated", |light| {
        let entry = animated_lights.entries().get(light as usize)?;
        light_source_labels
            .get(entry.source_index)
            .map(String::as_str)
    });
    Ok(bake)
}

/// The whole-section entry's list of (face, light) entry key inputs: a
/// count, then 32 bytes each.
fn entry_key_bytes(keys: &[[u8; 32]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + keys.len() * 32);
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for key in keys {
        out.extend_from_slice(key);
    }
    out
}

/// [`entry_key_bytes`] read off the front of `bytes`, and the bytes after.
fn split_entry_keys(bytes: &[u8]) -> Option<(Vec<[u8; 32]>, &[u8])> {
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let end = count.checked_mul(32)?.checked_add(4)?;
    let keys = bytes.get(4..end)?.as_chunks::<32>().0.to_vec();
    Some((keys, &bytes[end..]))
}

/// One `[cache]` line for the (face, light) entries in all, then one per
/// light that baked on some face, named by its source label.
fn log_entry_counts(
    entries: &animated_light_weight_maps::WeightMapEntryCounts,
    animated_lights: &AnimatedBakedLights<'_>,
    light_source_labels: &[String],
) {
    let total = entries.total();
    log::info!(
        "[cache] {} {} of {} (face, light) entr(y/ies) served, {} baked",
        animated_light_weight_maps::WEIGHT_MAP_ENTRY_STAGE_ID,
        total.served,
        total.served + total.baked,
        total.baked,
    );
    let animated = animated_lights.entries();
    for (light, tally) in entries.per_light.iter().enumerate() {
        if tally.served + tally.baked == 0 {
            continue;
        }
        let label = animated
            .get(light)
            .and_then(|entry| light_source_labels.get(entry.source_index))
            .map_or_else(|| format!("#{light}"), String::clone);
        log::info!(
            "[cache] {} light {label}: {} served, {} baked",
            animated_light_weight_maps::WEIGHT_MAP_ENTRY_STAGE_ID,
            tally.served,
            tally.baked,
        );
    }
}

/// Warn each animated light flagged by the weight-map stage's emitter test
/// (`weight_maps`) or by the probe-point bakes' (`probes`), once, on the
/// caller thread; both are keyed by position in `animated_lights`. The
/// pipeline calls this with no weight-map flags when the stage has no chunk
/// to bake, so a light only the probe stages flag still warns.
pub(super) fn warn_embedded_emitters(
    weight_maps: &EmbeddedEmitters,
    probes: &EmbeddedEmitters,
    animated_lights: &AnimatedBakedLights<'_>,
    light_source_labels: &[String],
) {
    let entries = animated_lights.entries();
    EmbeddedEmitters::warn(
        "animated",
        weight_maps,
        probes,
        |light| entries.get(light).map(|entry| entry.light),
        |light| {
            let entry = entries.get(light)?;
            light_source_labels
                .get(entry.source_index)
                .map(String::as_str)
        },
    );
}

/// The `animated_lm_weight_maps` cache key.
///
/// Build the input hash from owned/serializable data. Charts, placements,
/// and the chunk section don't derive `Serialize`, so the hash folds
/// `chunk_section.to_bytes()` as a proxy. That proxy is a valid fingerprint
/// for charts AND placements because `build_animated_light_chunks` (and the
/// upstream chart/placement construction) are deterministic given geometry +
/// lights + density — the section bytes faithfully capture those derived
/// inputs.
///
/// Weight maps run after atlas preparation and consume the geometry with
/// split vertices and assigned atlas UVs. Hash that same prepared geometry so
/// the cache key matches the bake inputs. The chunk-section proxy does not
/// see where charts landed, and the cached blocks carry cell-block keys and
/// block-local texels, so the layout fingerprint (placements and the
/// cell-block table) is folded too. The stored report names a cut face by its
/// pre-cut index and owns pairs by cut segment, so the cut map is folded as
/// well. Last comes `tracer_epoch` (`ray_traversal::TRACER_EPOCH`): the face
/// bake and the stored report's texel-step check both trace.
fn weight_map_cache_key(
    wm_inputs: &WeightMapInputs<'_>,
    final_lightmap_density: f32,
    tracer_epoch: u32,
) -> cache::CacheKey {
    let layout_fingerprint = atlas_layout_fingerprint(&SharedAtlas {
        charts: wm_inputs.face_charts,
        placements: wm_inputs.face_placements,
        atlas_width: wm_inputs.atlas_width,
        atlas_height: wm_inputs.atlas_height,
        layout: wm_inputs.layout,
    });
    let mut buf =
        postcard::to_allocvec(&wm_inputs.lights).expect("postcard serialize animated_chunk_lights");
    buf.extend_from_slice(
        &postcard::to_allocvec(&wm_inputs.geometry).expect("postcard serialize geo_result"),
    );
    buf.extend_from_slice(&final_lightmap_density.to_le_bytes());
    buf.extend_from_slice(&wm_inputs.atlas_width.to_le_bytes());
    buf.extend_from_slice(&wm_inputs.atlas_height.to_le_bytes());
    buf.extend_from_slice(&wm_inputs.static_atlas_layer_count.to_le_bytes());
    buf.extend_from_slice(&wm_inputs.chunk_section.to_bytes());
    buf.extend_from_slice(&wm_inputs.area_sample_count.to_le_bytes());
    buf.extend_from_slice(&layout_fingerprint);
    buf.push(u8::from(wm_inputs.penumbra_floor));
    buf.extend_from_slice(&wm_inputs.step_threshold.to_bits().to_le_bytes());
    buf.extend_from_slice(&cut_map_key_bytes(wm_inputs.cut_parents));
    buf.extend_from_slice(&tracer_epoch.to_le_bytes());
    cache::CacheKey::new(
        "animated_lm_weight_maps",
        animated_light_weight_maps::STAGE_VERSION,
        blake3::hash(&buf).as_bytes(),
    )
}

/// Repack the culled animated atlas into its compact layout and enforce what
/// the layout relies on. Returns each face's block for the post-SDF vertex
/// stamp, or `None` when the static lightmap has no blocks: its vertices were
/// never split or given block ids, and the runtime never samples the animated
/// atlas without a static one, so there is nothing to guard or stamp.
pub(super) fn layout_animated_atlas(
    weight_maps: &mut postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection,
    chunk_section: &postretro_level_format::animated_light_chunks::AnimatedLightChunksSection,
    geo_result: &geometry::GeometryResult,
    layout: &BlockLayout,
    bake_layer_size: u32,
    static_lightmap_has_no_blocks: bool,
) -> anyhow::Result<Option<Vec<Option<u32>>>> {
    let identity_pages = weight_maps.compact_layers;
    let chosen = animated_atlas_layout::choose_compact_layout(weight_maps, layout, bake_layer_size);
    if let Some(error) = weight_maps.consistency_error() {
        anyhow::bail!("Animated lightmap atlas layout is inconsistent: {error}");
    }
    animated_light_weight_maps::validate_animated_atlas_budget(
        weight_maps.page_size,
        weight_maps.compact_layers,
    )
    .map_err(|e| anyhow::anyhow!("Animated weight-map bake failed: {e}"))?;
    log::info!(
        "[AnimatedLightWeightMaps] {chosen:?} layout: {} blocks on {} pages of {}² \
         ({} bytes; identity layout {} pages of {}², {} bytes)",
        weight_maps.blocks.len(),
        weight_maps.compact_layers,
        weight_maps.page_size,
        postretro_level_format::animated_lightmap_atlas::animated_atlas_byte_estimate(
            weight_maps.page_size,
            weight_maps.page_size,
            weight_maps.compact_layers,
        ),
        identity_pages,
        bake_layer_size,
        postretro_level_format::animated_lightmap_atlas::animated_atlas_byte_estimate(
            bake_layer_size,
            bake_layer_size,
            identity_pages,
        ),
    );

    // One face, one block holds on every path — it is a compiler invariant,
    // not a vertex guard — so this runs before the no-block early return.
    let face_blocks = animated_block_ids::face_blocks(
        chunk_section,
        weight_maps,
        geo_result.face_index_ranges.len(),
    )
    .map_err(|e| anyhow::anyhow!("Animated lightmap block guard failed: {e}"))?;
    if static_lightmap_has_no_blocks {
        return Ok(None);
    }
    animated_block_ids::validate_block_guards(
        &geo_result.geometry,
        &geo_result.face_index_ranges,
        weight_maps,
        &face_blocks,
        layout,
    )
    .map_err(|e| anyhow::anyhow!("Animated lightmap block guard failed: {e}"))?;
    Ok(Some(face_blocks))
}

/// Stamp each face's animated block id onto its vertices.
pub(super) fn stamp_animated_blocks(
    geo_result: &mut geometry::GeometryResult,
    animated_face_blocks: Option<&Vec<Option<u32>>>,
) {
    if let Some(face_blocks) = animated_face_blocks {
        animated_block_ids::stamp_animated_block_ids(
            &mut geo_result.geometry,
            &geo_result.face_index_ranges,
            face_blocks,
        );
    }
}

#[cfg(test)]
mod tests;
