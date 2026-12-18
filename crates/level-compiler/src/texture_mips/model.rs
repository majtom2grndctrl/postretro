// The material bundle a model's base-color texture bakes into, siblings beside it.
// See: context/lib/build_pipeline.md §Baked texture mips

use postretro_level_format::bundle_key::BUNDLE_SIBLING_SUFFIXES;
use postretro_level_format::model_bundle::ModelBundle;

use super::bundle::{BundleInputs, encode_bundle, require_bundle_dimensions};
use super::cache::stored_sidecar_matches;
use super::specular_slot::SourcePng;
use super::*;

/// Bake the bundle whose base color is `base_color` — the PNG and every
/// sibling beside it — as a `.prm` under `cache_root`, with the validation and
/// slot encodings a world bundle gets. Returns the 32-byte filename key.
pub fn bake_model_texture(base_color: &Path, cache_root: &Path) -> anyhow::Result<[u8; 32]> {
    bake_model_texture_served(base_color, cache_root).map(|(key, _)| key)
}

/// [`bake_model_texture`], and whether a stored sidecar served it: `true`
/// when the bake read a valid sidecar already at its address and baked
/// nothing.
pub fn bake_model_texture_served(
    base_color: &Path,
    cache_root: &Path,
) -> anyhow::Result<([u8; 32], bool)> {
    let bundle = ModelBundle::read(base_color)?;
    for (slot, suffix) in BUNDLE_SIBLING_SUFFIXES.iter().enumerate() {
        if let Some((path, _)) = bundle.input(slot + 1) {
            crate::texture_validation::require_sibling_color_space(path, suffix)?;
        }
    }
    let input = |index: usize| {
        bundle
            .input(index)
            .map(|(path, bytes)| SourcePng { bytes, path })
    };
    let inputs = BundleInputs {
        diffuse: input(0),
        specular: input(1),
        normal: input(2),
        emissive: input(3),
        height: input(4),
        smoothness: input(5),
        tint: input(6),
    };
    let name = base_color.display().to_string();
    require_bundle_dimensions(&name, &inputs)?;

    let filename_key = bundle.key();
    let bundle_hash = bundle.bundle_hash();
    let prm_path = cache_root.join(format!("{}.prm", cache_filename_for_key(&filename_key)));

    if prm_path.exists()
        && let Ok(bytes) = std::fs::read(&prm_path)
    {
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        if let Ok(header) = header {
            // A legacy richer world bundle may still occupy the diffuse-only
            // address, from before complete-bundle addressing. Keep a
            // structurally valid one intact.
            let legacy_richer_bundle = !bundle.has_siblings()
                && header.layer_count == 1
                && header.slot_mask.contains(PrmSlots::DIFFUSE)
                && header.slot_mask != PrmSlots::DIFFUSE
                && cache_entry_has_valid_declared_slots(&header, &slots);
            if stored_sidecar_matches(&header, &slots, &bundle_hash) || legacy_richer_bundle {
                return Ok((filename_key, true));
            }
        }
    }

    let prm = encode_bundle(&name, &inputs, bundle_hash, &build_srgb_to_linear_lut())?;
    let encoded = prm
        .to_bytes()
        .map_err(|e| anyhow::anyhow!("encoding .prm for model texture {name}: {e}"))?;
    atomic_write(&prm_path, &encoded)?;

    Ok((filename_key, false))
}
