// The atlas layout fingerprint, the composited-section key, and cached-payload validation.
// See: context/lib/build_pipeline.md §Build Cache

use postretro_level_format::coded_plane::CodecIdentity;

use super::{LAYER_FORMAT_VERSION, LightmapLayer, SharedAtlas, atlas_layer_count};
use crate::chart_raster::chart_interior_dims;
use crate::lightmap_bake::{CutParent, cut_map_key_bytes};

/// The atlas layout descriptor folded into a layer's cache key. Captures atlas
/// dimensions, resolved chart sampling extents/dimensions, per-chart
/// placements, and the cell-block table (order, extents, bake-layer origins,
/// direction scale) so an atlas repack (which shifts every placement), a block
/// reorder, or a per-surface density override invalidates all layers by
/// changing this fingerprint.
///
/// `ChartPlacement` does not derive `Serialize`, so this folds its `x`/`y`/`layer`
/// fields and its `transposed` flag directly into the digest — the deterministically-derived proxy-bytes
/// fingerprint the animated-weight-map stage uses for its non-`Serialize` atlas
/// types. Every resolved per-chart sampling input is folded explicitly because
/// a scale-region edit can change texel world positions or resize a lone chart
/// while its 64² atlas and `(0, 0, 0)` placement remain unchanged. Raw region
/// definitions are intentionally not folded: equivalent resolved chart
/// outcomes share cache identity.
pub(crate) fn atlas_layout_fingerprint(atlas: &SharedAtlas<'_>) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&atlas.atlas_width.to_le_bytes());
    hasher.update(&atlas.atlas_height.to_le_bytes());
    hasher.update(&(atlas.charts.len() as u32).to_le_bytes());
    for chart in atlas.charts {
        for component in [chart.origin.x, chart.origin.y, chart.origin.z] {
            hasher.update(&component.to_le_bytes());
        }
        for component in [chart.u_axis.x, chart.u_axis.y, chart.u_axis.z] {
            hasher.update(&component.to_le_bytes());
        }
        for component in [chart.v_axis.x, chart.v_axis.y, chart.v_axis.z] {
            hasher.update(&component.to_le_bytes());
        }
        for component in chart.uv_min {
            hasher.update(&component.to_le_bytes());
        }
        for component in chart.uv_extent {
            hasher.update(&component.to_le_bytes());
        }
        for component in [chart.normal.x, chart.normal.y, chart.normal.z] {
            hasher.update(&component.to_le_bytes());
        }
        hasher.update(&chart.width_texels.to_le_bytes());
        hasher.update(&chart.height_texels.to_le_bytes());
        // Only sub-charts fold a window, so uncut layouts keep their keys.
        if let Some(window) = chart.window {
            for component in window.grid_uv_min.into_iter().chain(window.grid_uv_extent) {
                hasher.update(&component.to_le_bytes());
            }
            for texels in window.grid_interior.into_iter().chain(window.origin) {
                hasher.update(&texels.to_le_bytes());
            }
        }
    }
    hasher.update(&(atlas.placements.len() as u32).to_le_bytes());
    for p in atlas.placements {
        hasher.update(&p.x.to_le_bytes());
        hasher.update(&p.y.to_le_bytes());
        // Fold the atlas layer so a repack that moves a chart to a different
        // array layer (same x/y) still invalidates the per-light cache.
        hasher.update(&p.layer.to_le_bytes());
        // A chart turned in place moves every texel but its corner.
        hasher.update(&[u8::from(p.transposed)]);
    }
    let layout = atlas.layout;
    hasher.update(&layout.direction_texel_scale.to_le_bytes());
    hasher.update(&(layout.blocks.len() as u32).to_le_bytes());
    for block in &layout.blocks {
        for field in [
            block.cell_id,
            block.width,
            block.height,
            block.layer,
            block.x,
            block.y,
        ] {
            hasher.update(&field.to_le_bytes());
        }
    }
    hasher.update(&(layout.chart_blocks.len() as u32).to_le_bytes());
    for block in &layout.chart_blocks {
        hasher.update(&block.to_le_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

/// Validate a decoded cache partition against the current shared atlas. Cache
/// corruption and stale/mismatched payloads are callers' soft misses, never a
/// PRL-load error.
pub fn validate_layer_partition(
    partition: &LightmapLayer,
    atlas: &SharedAtlas<'_>,
    target_layer: u32,
) -> Result<(), String> {
    if partition.atlas_width != atlas.atlas_width || partition.atlas_height != atlas.atlas_height {
        return Err(format!(
            "dimensions {}x{} != {}x{}",
            partition.atlas_width, partition.atlas_height, atlas.atlas_width, atlas.atlas_height
        ));
    }
    let layer_count = atlas_layer_count(atlas);
    if partition.layer_count != layer_count {
        return Err(format!(
            "layer_count {} != {}",
            partition.layer_count, layer_count
        ));
    }
    if target_layer >= layer_count {
        return Err(format!(
            "target layer {target_layer} out of bounds for {layer_count} layers"
        ));
    }
    if partition.target_layer != target_layer {
        return Err(format!(
            "partition target layer {} != {target_layer}",
            partition.target_layer
        ));
    }
    let Some(plane) = (atlas.atlas_width as usize).checked_mul(atlas.atlas_height as usize) else {
        return Err("atlas dimensions overflow texel plane size".to_string());
    };
    if atlas.charts.len() != atlas.placements.len() {
        return Err(format!(
            "chart count {} != placement count {}",
            atlas.charts.len(),
            atlas.placements.len()
        ));
    }

    let mut covered = vec![false; plane];
    for (chart, placement) in atlas.charts.iter().zip(atlas.placements) {
        if placement.layer != target_layer || chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0
        {
            continue;
        }
        let (interior_width, interior_height) = chart_interior_dims(chart);
        for y in 0..interior_height {
            for x in 0..interior_width {
                let (atlas_x, atlas_y) = placement.interior_texel(x, y);
                let expected_idx = atlas_y as u32 * atlas.atlas_width + atlas_x as u32;
                covered[expected_idx as usize] = true;
            }
        }
    }
    let mut previous = None;
    for (record_index, texel) in partition.texels.iter().enumerate() {
        let idx = texel.idx as usize;
        if idx >= plane {
            return Err(format!(
                "texel {record_index} idx {} out of bounds for {plane} texels",
                texel.idx
            ));
        }
        if !covered[idx] {
            return Err(format!(
                "texel {record_index} idx {} is outside the covered chart interiors on layer {target_layer}",
                texel.idx
            ));
        }
        let visibility = texel.raw_visibility;
        if !visibility.is_nan() && (!visibility.is_finite() || !(0.0..=1.0).contains(&visibility)) {
            return Err(format!(
                "texel {record_index} raw visibility {visibility} is outside 0..=1 or infinite"
            ));
        }
        if previous.is_some_and(|previous| texel.idx <= previous) {
            return Err(format!(
                "texel {record_index} idx {} is not strictly greater than previous idx {}",
                texel.idx,
                previous.unwrap()
            ));
        }
        previous = Some(texel.idx);
    }
    Ok(())
}

/// Validate a decoded composited-section memo against the current block
/// layout and encode configuration. A decodable but stale payload is a soft
/// cache miss.
pub fn validate_cached_lightmap_section(
    section: &postretro_level_format::lightmap::LightmapSection,
    atlas: &SharedAtlas<'_>,
    uncompressed_irradiance: bool,
) -> Result<(), String> {
    use postretro_level_format::lightmap::LightmapMode;

    let layout = atlas.layout;
    if section.direction_texel_scale != layout.direction_texel_scale {
        return Err(format!(
            "direction scale {} != {}",
            section.direction_texel_scale, layout.direction_texel_scale
        ));
    }
    let expected_irradiance_format =
        crate::lightmap_bake::irradiance_format(uncompressed_irradiance);
    if section.irradiance_format != expected_irradiance_format {
        return Err(format!(
            "irradiance format {} != {expected_irradiance_format}",
            section.irradiance_format
        ));
    }
    if section.mode != LightmapMode::Shadowed {
        return Err(format!(
            "lightmap mode {:?} != {:?}",
            section.mode,
            LightmapMode::Shadowed
        ));
    }
    if section.blocks.len() != layout.blocks.len() {
        return Err(format!(
            "block count {} != {}",
            section.blocks.len(),
            layout.blocks.len()
        ));
    }
    for (id, (stored, expected)) in section.blocks.iter().zip(&layout.blocks).enumerate() {
        if stored.cell_id != expected.cell_id
            || u32::from(stored.width) != expected.width
            || u32::from(stored.height) != expected.height
        {
            return Err(format!(
                "block {id} is cell {} {}x{}, expected cell {} {}x{}",
                stored.cell_id,
                stored.width,
                stored.height,
                expected.cell_id,
                expected.width,
                expected.height
            ));
        }
    }
    Ok(())
}

/// Build the cache key for the composited lightmap section — the second-level
/// memo that lets a no-edit rebuild skip the per-light layer reads, composite,
/// dilate, and BC6H encode and instead decode the section bytes directly.
///
/// The entry holds the texel-step report, then the section. The fold covers
/// every input that determines either, under a fixed unambiguous byte layout:
/// 1. `LAYER_FORMAT_VERSION` (u32 LE) — couples this key to the per-light layer
///    format the same way the private per-light `CacheKey.digest`s would; a
///    layer-format bump invalidates the section without reading the layer keys.
/// 2. light count (u32 LE) — so add/remove can never alias a reorder. The
///    fixed-width 32-byte hash records below already make a plain concatenation
///    injective, but folding the count is a cheap belt-and-suspenders guard.
/// 3. each light-layer `layer_input_hash` `[u8; 32]`, in the caller's exact
///    layer-major then global-static-light order (`ShadowType::Sdf` dropped).
///    Folding the input hashes mirrors folding the full cache keys: any
///    per-light input change (light params, geometry slice, density, sample
///    count, footprint switch, atlas layout, tracer epoch, or target layer)
///    flows through here.
/// 4. the complete prepared atlas layout fingerprint. This is required even
///    when the filtered light set is empty, because the all-Sdf fallback bytes
///    still depend on atlas dimensions.
/// 5. `texel_density` (f32 LE) — the `density` passed to `encode_section`.
///    Already folded into every `layer_input_hash` via `lightmap_density`, so
///    this is belt-and-suspenders (same rationale as the light-count fold).
/// 6. `uncompressed_irradiance` (1 byte, 0/1) — selects BC6H vs RGBA16F output.
/// 7. `direction_texel_scale` (u32 LE) — selects the post-composite direction
///    resolution. It also sets the block alignment, which the layout
///    fingerprint already covers, so a scale that changes the alignment
///    re-keys the per-light layers too.
/// 8. `step_threshold` bits (u32 LE) — the texel-step detector's threshold.
///    The entry stores the detector's report beside the section, so a new
///    threshold must not replay warnings found under the old one. Layer keys
///    leave it out: their partitions do not depend on it.
/// 9. the cut map ([`cut_map_key_bytes`]) — the report names a cut face by its
///    pre-cut index and counts each pair in the sub-face that owns it, which
///    the cut geometry in the layer hashes does not pin.
/// 10. `tracer_epoch` (u32 LE) — the stored texel-step report traces the
///     segment between stepped texels (`ray_traversal::TRACER_EPOCH`). Each
///     layer hash folds it too; folding it here keeps the dependency direct.
/// 11. the plane codec's identity ([`CodecIdentity::fold_into`]: codec, zstd
///     library version, level) — the entry holds the stored planes, and zstd
///     output may change across library versions, so a warm hit writes the
///     bytes a cold build would.
///
/// `layer_input_hashes` must be supplied in the same filtered order the warm
/// composite loop uses; the helper does not re-derive or re-sort them.
#[allow(clippy::too_many_arguments)]
pub fn section_input_hash(
    layer_input_hashes: impl ExactSizeIterator<Item = [u8; 32]>,
    atlas: &SharedAtlas<'_>,
    texel_density: f32,
    uncompressed_irradiance: bool,
    direction_texel_scale: u32,
    step_threshold: f32,
    cut_parents: &[CutParent],
    tracer_epoch: u32,
    codec: CodecIdentity,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&LAYER_FORMAT_VERSION.to_le_bytes());
    hasher.update(&(layer_input_hashes.len() as u32).to_le_bytes());
    for hash in layer_input_hashes {
        hasher.update(&hash);
    }
    hasher.update(&atlas_layout_fingerprint(atlas));
    hasher.update(&texel_density.to_le_bytes());
    hasher.update(&[u8::from(uncompressed_irradiance)]);
    hasher.update(&direction_texel_scale.to_le_bytes());
    hasher.update(&step_threshold.to_bits().to_le_bytes());
    hasher.update(&cut_map_key_bytes(cut_parents));
    hasher.update(&tracer_epoch.to_le_bytes());
    codec.fold_into(&mut hasher);
    *hasher.finalize().as_bytes()
}
