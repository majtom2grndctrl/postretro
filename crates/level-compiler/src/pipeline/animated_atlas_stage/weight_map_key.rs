// The animated weight maps' whole-section cache key, over digests the build takes once.
// See: context/lib/build_pipeline.md §Build Cache (Animated weight maps)

use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;

use crate::animated_light_weight_maps::{self, WeightMapInputs};
use crate::cache;
use crate::digest::{Digested, GeometryDigests, GeometryState, fold};
use crate::lightmap_bake::cut_map_key_bytes;
use crate::lightmap_layer::{SharedAtlas, atlas_layout_fingerprint};

/// The build cache as the weight-map section memo keys it: the cache, and
/// the digests of the prepared geometry the bake reads, taken once per build.
#[derive(Clone, Copy)]
pub(in crate::pipeline) struct WeightMapCache<'a> {
    pub(in crate::pipeline) cache: &'a cache::StageCache,
    pub(in crate::pipeline) geometry: &'a GeometryDigests,
}

/// The `animated_lm_weight_maps` cache key.
///
/// Build the input hash from owned/serializable data. Charts, placements,
/// and the chunk section don't derive `Serialize`, so the hash folds the
/// chunk section's digest (`chunks`, over `wm_inputs.chunk_section`) as a
/// proxy. That proxy is a valid fingerprint for charts AND placements
/// because `build_animated_light_chunks` (and the upstream chart/placement
/// construction) are deterministic given geometry + lights + density — the
/// section bytes faithfully capture those derived inputs.
///
/// Weight maps run after atlas preparation and consume the geometry with
/// split vertices and assigned atlas UVs: `geometry` is that prepared
/// state's digests, so the cache key matches the bake inputs. The
/// chunk-section proxy does not see where charts landed, and the cached
/// blocks carry cell-block keys and block-local texels, so the layout
/// fingerprint (placements and the cell-block table) is folded too. The
/// stored report names a cut face by its pre-cut index and owns pairs by
/// cut segment, so the cut map is folded as well. Last comes `tracer_epoch`
/// (`ray_traversal::TRACER_EPOCH`): the face bake and the stored report's
/// texel-step check both trace.
pub(super) fn weight_map_cache_key(
    wm_inputs: &WeightMapInputs<'_>,
    geometry: &GeometryDigests,
    chunks: &Digested<'_, AnimatedLightChunksSection>,
    final_lightmap_density: f32,
    tracer_epoch: u32,
) -> anyhow::Result<cache::CacheKey> {
    debug_assert_eq!(geometry.state, GeometryState::Prepared);
    debug_assert!(std::ptr::eq(&**chunks, wm_inputs.chunk_section));
    let layout_fingerprint = atlas_layout_fingerprint(&SharedAtlas {
        charts: wm_inputs.face_charts,
        placements: wm_inputs.face_placements,
        atlas_width: wm_inputs.atlas_width,
        atlas_height: wm_inputs.atlas_height,
        layout: wm_inputs.layout,
    });
    let mut hasher = blake3::Hasher::new();
    hasher.update(
        &postcard::to_allocvec(&wm_inputs.lights)
            .expect("postcard serialize animated_chunk_lights"),
    );
    fold(&mut hasher, "geometry", geometry.whole());
    hasher.update(&final_lightmap_density.to_le_bytes());
    hasher.update(&wm_inputs.atlas_width.to_le_bytes());
    hasher.update(&wm_inputs.atlas_height.to_le_bytes());
    hasher.update(&wm_inputs.static_atlas_layer_count.to_le_bytes());
    fold(&mut hasher, "chunks", chunks.digest()?);
    hasher.update(&wm_inputs.area_sample_count.to_le_bytes());
    hasher.update(&layout_fingerprint);
    hasher.update(&[u8::from(wm_inputs.penumbra_floor)]);
    hasher.update(&wm_inputs.step_threshold.to_bits().to_le_bytes());
    hasher.update(&cut_map_key_bytes(wm_inputs.cut_parents));
    hasher.update(&tracer_epoch.to_le_bytes());
    Ok(cache::CacheKey::new(
        "animated_lm_weight_maps",
        animated_light_weight_maps::STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// [`weight_map_cache_key`], digesting `wm_inputs`' geometry and chunks
/// here.
#[cfg(test)]
pub(super) fn weight_map_cache_key_of(
    wm_inputs: &WeightMapInputs<'_>,
    final_lightmap_density: f32,
    tracer_epoch: u32,
) -> cache::CacheKey {
    let geometry = GeometryDigests::of(wm_inputs.geometry, GeometryState::Prepared)
        .expect("the geometry digests");
    weight_map_cache_key(
        wm_inputs,
        &geometry,
        &Digested::new(wm_inputs.chunk_section),
        final_lightmap_density,
        tracer_epoch,
    )
    .expect("the chunks digest")
}
