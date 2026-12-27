// Baked sprite-collection `.prm` sidecar: eligibility, parsing and the upload
// plan it must satisfy.
// See: context/lib/rendering_pipeline.md §7.4

use std::path::Path;

use postretro_level_format::prm::{
    PORTABLE_MAX_TEXTURE_ARRAY_LAYERS, PrmFile, PrmFormat, PrmHeader, PrmReadError, PrmSlot,
    PrmSlots, cache_filename_for_key,
};
use postretro_level_format::sprite_collection::sprite_collection_filename_key;
use postretro_render_cpu::loaded_texture::header_mip_count;

/// CPU-only description of a parsed layered sprite `.prm` upload.
///
/// `array_layer_count` is checked against the shared collection directory scan
/// before this plan is accepted. The lifecycle's draw contract independently
/// keeps its existing decoded-PNG frame-count source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BakedSpriteArrayPlan {
    pub(super) array_layer_count: u32,
    pub(super) mip_level_count: u32,
    pub(super) lod_max_clamp: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SpriteTextureLimits {
    pub(super) max_texture_array_layers: u32,
    pub(super) max_texture_dimension_2d: u32,
}

/// Parsed layered sidecar data accepted for the baked sprite upload path.
pub(super) type ParsedBakedSpriteArray = (
    PrmHeader,
    [Result<PrmSlot, PrmReadError>; 4],
    BakedSpriteArrayPlan,
);

/// Validate the parts of a parsed `.prm` required by the baked sprite path and
/// describe its D2-array texture/sampler configuration.
///
/// Missing or malformed declared slots decline the baked path so the caller can
/// retain the PNG decode fallback. The PRM reader already validates the
/// layer-major payload byte lengths; this plan pins the separate runtime frame
/// count contract before any GPU upload starts.
pub(super) fn plan_baked_sprite_array(
    header: &PrmHeader,
    slots: &[Result<PrmSlot, PrmReadError>; 4],
    collection_frame_count: usize,
    limits: SpriteTextureLimits,
) -> Option<BakedSpriteArrayPlan> {
    if usize::from(header.layer_count) != collection_frame_count
        || u32::from(header.layer_count) > PORTABLE_MAX_TEXTURE_ARRAY_LAYERS
        || u32::from(header.layer_count) > limits.max_texture_array_layers
        || !header.slot_mask.contains(PrmSlots::DIFFUSE)
        || header.slot_mask.contains(PrmSlots::EMISSIVE)
    {
        return None;
    }

    let diffuse = slots[0].as_ref().ok()?;
    if diffuse.format != PrmFormat::Rgba8UnormSrgb
        || u32::from(diffuse.width) > limits.max_texture_dimension_2d
        || u32::from(diffuse.height) > limits.max_texture_dimension_2d
    {
        return None;
    }
    for (slot_index, slot_flag, allowed_formats) in [
        // Slot 1 is the specular slot in the two forms a sprite sidecar can
        // carry: single-channel `R8Unorm`, and the two-channel `Rg8Unorm`
        // surface map (R specular, G inverted height) that a bundle with an `_h.png`
        // height sibling bakes to. Pinning one of them here declined an
        // otherwise valid sidecar and silently dropped the collection to its
        // PNG fallback. The sprite path reads only `.r`, and both formats are
        // filterable floats behind the same D2-array binding, so accepting the
        // wider form changes nothing about how the slot is sampled.
        // `format_allowed_for_slot` also admits the four-channel `Rgba8Unorm` a
        // world `_p.png` or `_t.png` bakes; sprite sidecars never carry `_p` or `_t`
        // (sprites bake their own slot and never go through `bake_specular_slot`),
        // so this list does not mirror it.
        (
            1,
            PrmSlots::SPECULAR,
            &[PrmFormat::R8Unorm, PrmFormat::Rg8Unorm][..],
        ),
        (2, PrmSlots::NORMAL, &[PrmFormat::Bc5RgUnorm][..]),
    ] {
        if !header.slot_mask.contains(slot_flag) {
            continue;
        }
        let slot = slots[slot_index].as_ref().ok()?;
        if !allowed_formats.contains(&slot.format)
            || (slot.width, slot.height) != (diffuse.width, diffuse.height)
            || u32::from(slot.width) > limits.max_texture_dimension_2d
            || u32::from(slot.height) > limits.max_texture_dimension_2d
        {
            return None;
        }
    }

    let mip_level_count = header_mip_count(slots);
    Some(BakedSpriteArrayPlan {
        array_layer_count: u32::from(header.layer_count),
        mip_level_count,
        lod_max_clamp: mip_level_count.saturating_sub(1) as f32,
    })
}

/// Parse a collection's content-addressed sidecar and accept it only when it
/// still describes the shared collection directory's frame count. Any failure
/// is a normal cache miss: callers continue through the PNG fallback path.
pub(super) fn load_baked_sprite_array(
    texture_root: &Path,
    prm_cache_root: &Path,
    collection: &str,
    collection_frame_count: usize,
    limits: SpriteTextureLimits,
) -> Option<ParsedBakedSpriteArray> {
    let key = sprite_collection_filename_key(texture_root, collection);
    let prm_path = prm_cache_root.join(format!("{}.prm", cache_filename_for_key(&key)));
    let bytes = std::fs::read(&prm_path).ok()?;
    let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
    let header = match header_result {
        Ok(header) => header,
        Err(error) => {
            log::warn!(
                "[Smoke] Collection '{collection}' sidecar {} failed to parse: {error}; using PNG fallback",
                prm_path.display()
            );
            return None;
        }
    };
    if header.bundle_hash != key {
        log::warn!(
            "[Smoke] Collection '{collection}' sidecar {} does not match its lookup key; using PNG fallback",
            prm_path.display()
        );
        return None;
    }
    let Some(plan) = plan_baked_sprite_array(&header, &slots, collection_frame_count, limits)
    else {
        log::warn!(
            "[Smoke] Collection '{collection}' sidecar {} is incompatible with its collection or device limits; using PNG fallback",
            prm_path.display()
        );
        return None;
    };
    Some((header, slots, plan))
}

pub(super) fn is_direct_sprite_reference(collection: &str) -> bool {
    Path::new(collection)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
}

pub(super) fn should_attempt_baked_sprite_load(
    baked_sidecar_eligible: bool,
    collection: &str,
    collection_frame_count: usize,
) -> bool {
    baked_sidecar_eligible && collection_frame_count > 0 && !is_direct_sprite_reference(collection)
}
