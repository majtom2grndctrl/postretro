// Baked sprite-collection `.prm` sidecar: parsing and the upload plan it must
// satisfy.
// See: context/lib/rendering_pipeline.md §7.4

use std::path::Path;

use postretro_level_format::prm::{
    PORTABLE_MAX_TEXTURE_ARRAY_LAYERS, PrmFile, PrmFormat, PrmHeader, PrmReadError, PrmSlot,
    PrmSlots, cache_filename_for_key,
};
use postretro_level_format::sprite_collection::SpriteCollection;
use postretro_level_format::sprite_mips::sprite_level_count;

/// CPU-only description of a parsed layered sprite `.prm` upload.
///
/// `array_layer_count` is checked against the collection's frame files before
/// this plan is accepted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BakedSpriteArrayPlan {
    pub(super) array_layer_count: u32,
    /// Levels every slot uploads: those that draw, where the sidecar's own
    /// chains go on to one texel.
    pub(super) mip_level_count: u32,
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
/// describe its D2-array textures.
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
        // A compressed texture's sides must be whole blocks.
        let is_cut_block = slot.format == PrmFormat::Bc5RgUnorm
            && !(slot.width.is_multiple_of(4) && slot.height.is_multiple_of(4));
        if !allowed_formats.contains(&slot.format)
            || is_cut_block
            || (slot.width, slot.height) != (diffuse.width, diffuse.height)
            || u32::from(slot.width) > limits.max_texture_dimension_2d
            || u32::from(slot.height) > limits.max_texture_dimension_2d
        {
            return None;
        }
    }

    Some(BakedSpriteArrayPlan {
        array_layer_count: u32::from(header.layer_count),
        mip_level_count: sprite_level_count(u32::from(diffuse.width), u32::from(diffuse.height)),
    })
}

/// Read a collection's content-addressed sidecar and accept it only when it
/// still describes the collection's frame count. Any failure warns, and the
/// caller decodes the PNGs.
pub(super) fn load_baked_sprite_array(
    sprite: &SpriteCollection,
    prm_cache_root: &Path,
    limits: SpriteTextureLimits,
) -> Option<ParsedBakedSpriteArray> {
    let collection = &sprite.name;
    let key = sprite.filename_key();
    let prm_path = prm_cache_root.join(format!("{}.prm", cache_filename_for_key(&key)));
    let Ok(bytes) = std::fs::read(&prm_path) else {
        log::warn!(
            "[Smoke] Collection '{collection}' has no baked file for its images as they are now; using PNG fallback. Building a map bakes it"
        );
        return None;
    };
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
    let Some(plan) = plan_baked_sprite_array(&header, &slots, sprite.diffuse.len(), limits) else {
        log::warn!(
            "[Smoke] Collection '{collection}' sidecar {} is incompatible with its collection or device limits; using PNG fallback",
            prm_path.display()
        );
        return None;
    };
    Some((header, slots, plan))
}
