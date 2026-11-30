// The diffuse-only sidecar a model's base-color texture bakes into.
// See: context/lib/build_pipeline.md §Baked texture mips

use super::*;

/// Bake one base-color PNG as a diffuse-only `.prm` under `cache_root`.
/// Returns the 32-byte filename key used for the cache sidecar.
pub fn bake_diffuse_texture(diffuse_path: &Path, cache_root: &Path) -> anyhow::Result<[u8; 32]> {
    bake_diffuse_texture_served(diffuse_path, cache_root).map(|(key, _)| key)
}

/// [`bake_diffuse_texture`], and whether a stored sidecar served it: `true`
/// when the bake read a valid sidecar already at its address and baked
/// nothing.
pub fn bake_diffuse_texture_served(
    diffuse_path: &Path,
    cache_root: &Path,
) -> anyhow::Result<([u8; 32], bool)> {
    let diffuse_bytes = std::fs::read(diffuse_path).map_err(|e| {
        anyhow::anyhow!(
            "failed to read diffuse texture {}: {e}",
            diffuse_path.display()
        )
    })?;
    let sources = BundleSources {
        diffuse: Some(&diffuse_bytes),
        ..Default::default()
    };
    let filename_key = filename_key_for(&sources);
    let bundle_hash = bundle_hash_for(&sources);
    let prm_path = cache_root.join(format!("{}.prm", cache_filename_for_key(&filename_key)));

    // A legacy richer world bundle may still occupy this pre-change
    // diffuse-addressed filename. Keep a structurally valid one intact because
    // model loading consumes only its diffuse slot.
    if prm_path.exists()
        && let Ok(bytes) = std::fs::read(&prm_path)
    {
        let (hdr_result, slots) = PrmFile::from_bytes_partial(&bytes);
        if let Ok(hdr) = hdr_result {
            let valid_slots =
                hdr.layer_count == 1 && cache_entry_has_valid_declared_slots(&hdr, &slots);
            let matching_diffuse_only =
                hdr.slot_mask == PrmSlots::DIFFUSE && hdr.bundle_hash == bundle_hash && valid_slots;
            let valid_richer_world_bundle = hdr.slot_mask.contains(PrmSlots::DIFFUSE)
                && hdr.slot_mask != PrmSlots::DIFFUSE
                && valid_slots;
            if matching_diffuse_only || valid_richer_world_bundle {
                return Ok((filename_key, true));
            }
        }
    }

    let (rgba, width, height) = decode_png_rgba(&diffuse_bytes, diffuse_path)?;
    let lut = build_srgb_to_linear_lut();
    let payload = build_diffuse_chain(&rgba, width, height, &lut);
    let prm = PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE,
            bundle_hash,
            total_body_bytes: 0,
            layer_count: 1,
        },
        slots: [
            Some(PrmSlot {
                format: PrmFormat::Rgba8UnormSrgb,
                width: width as u16,
                height: height as u16,
                level_count: expected_level_count(width as u16, height as u16),
                payload,
            }),
            None,
            None,
            None,
        ],
    };

    let encoded = prm.to_bytes().map_err(|e| {
        anyhow::anyhow!(
            "encoding diffuse-only .prm for {}: {e}",
            diffuse_path.display()
        )
    })?;
    atomic_write(&prm_path, &encoded)?;

    Ok((filename_key, false))
}
