// Bakes sprite collections into layered `.prm` sidecars.
// See: context/lib/build_pipeline.md §Baked texture mips

use postretro_level_format::sprite_collection::{
    CaseClash, SpriteCollection, list_sprite_root, sprite_collection_key_from_frame_bytes,
};

use postretro_level_format::sprite_mips::sprite_diffuse_mips;

use super::*;

/// Bakes every collection of the mod's texture root and of the engine's,
/// whether or not the map names it: scripts name most of them. An engine
/// collection bakes even where the mod replaces it, so taking the mod's folder
/// away needs no rebuild.
pub fn bake_sprite_roots(
    mod_textures: &Path,
    engine_textures: &Path,
    cache_root: &Path,
    byte_summary: &mut StageTextureBytes,
) -> TextureUnits {
    let mut units = TextureUnits::default();
    for (root, report_prefix) in [
        (mod_textures, "sprite:"),
        (engine_textures, "engine sprite:"),
    ] {
        let listing = list_sprite_root(root);
        warn_clashes(&listing.folder_clashes);
        for collection in &listing.collections {
            warn_clashes(&collection.clashes);
            let baked = bake_sprite_collection(collection, cache_root);
            match baked {
                Some((_, true)) => units.served += 1,
                _ => units.baked += 1,
            }
            if let Some((key, _)) = baked {
                byte_summary.account_baked_sidecar(
                    format!("{report_prefix}{}", collection.name),
                    cache_root,
                    &key,
                );
            }
        }
    }
    units
}

fn warn_clashes(clashes: &[CaseClash]) {
    for CaseClash { used, ignored } in clashes {
        log::warn!(
            "[prl-build] {} and {} differ by letter case alone — using the first",
            used.display(),
            ignored.display()
        );
    }
}

struct SpriteFrameSource {
    path: std::path::PathBuf,
    bytes: Vec<u8>,
}

struct DecodedSpriteFrame {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

fn read_sprite_frame_sources(
    paths: &[std::path::PathBuf],
) -> anyhow::Result<Vec<SpriteFrameSource>> {
    paths
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path)
                .map_err(|error| anyhow::anyhow!("reading PNG {}: {error}", path.display()))?;
            Ok(SpriteFrameSource {
                path: path.clone(),
                bytes,
            })
        })
        .collect()
}

fn sprite_collection_key_for_sources(
    diffuse_sources: &[SpriteFrameSource],
    spec_sources: &[SpriteFrameSource],
    normal_sources: &[SpriteFrameSource],
) -> [u8; 32] {
    let diffuse_bytes = diffuse_sources
        .iter()
        .map(|source| source.bytes.as_slice())
        .collect::<Vec<_>>();
    let spec_bytes = spec_sources
        .iter()
        .map(|source| source.bytes.as_slice())
        .collect::<Vec<_>>();
    let normal_bytes = normal_sources
        .iter()
        .map(|source| source.bytes.as_slice())
        .collect::<Vec<_>>();
    sprite_collection_key_from_frame_bytes(&diffuse_bytes, &spec_bytes, &normal_bytes)
}

fn decode_sprite_frames(sources: &[SpriteFrameSource]) -> anyhow::Result<Vec<DecodedSpriteFrame>> {
    sources
        .iter()
        .map(|source| {
            let (rgba, width, height) = decode_png_rgba(&source.bytes, &source.path)?;
            Ok(DecodedSpriteFrame {
                rgba,
                width,
                height,
            })
        })
        .collect()
}

fn frames_share_dimensions(frames: &[DecodedSpriteFrame], width: u32, height: u32) -> bool {
    frames
        .iter()
        .all(|frame| (frame.width, frame.height) == (width, height))
}

/// The companion frames of one slot, when there is one for every diffuse frame.
fn matched_companions<'a>(
    collection: &SpriteCollection,
    paths: &[std::path::PathBuf],
    sources: &'a [SpriteFrameSource],
    suffix: &str,
    slot_name: &str,
) -> Option<&'a [SpriteFrameSource]> {
    if paths.is_empty() {
        return None;
    }
    let stem = |path: &Path| path.file_stem()?.to_str().map(str::to_lowercase);
    let matched = paths.len() == collection.diffuse.len()
        && collection
            .diffuse
            .iter()
            .zip(paths)
            .all(|(diffuse, companion)| {
                stem(diffuse).is_some_and(|diffuse| {
                    stem(companion).as_deref() == Some(format!("{diffuse}_{suffix}").as_str())
                })
            });
    if !matched {
        log::warn!(
            "[prl-build] sprite collection '{}' has incomplete {slot_name} companion frames — omitting the {slot_name} slot",
            collection.name
        );
    }
    matched.then_some(sources)
}

/// Bake one sprite collection into a layered `.prm` sidecar. Returns its
/// 32-byte filename key, and whether a stored sidecar served it with nothing
/// decoded.
///
/// The layer payload and the filename key derive from one source-byte snapshot.
/// A collection that cannot bake warns and leaves no sidecar.
pub fn bake_sprite_collection(
    collection: &SpriteCollection,
    cache_root: &Path,
) -> Option<([u8; 32], bool)> {
    let name = &collection.name;
    if collection.diffuse.len() > PORTABLE_MAX_TEXTURE_ARRAY_LAYERS as usize {
        log::warn!(
            "[prl-build] sprite collection '{name}' has {} diffuse frames, exceeding the portable array-layer limit of {PORTABLE_MAX_TEXTURE_ARRAY_LAYERS} — skipping .prm bake",
            collection.diffuse.len()
        );
        return None;
    }

    let read = |paths: &[std::path::PathBuf], slot_name: &str| {
        read_sprite_frame_sources(paths)
            .inspect_err(|error| {
                log::warn!(
                    "[prl-build] failed to snapshot {slot_name} frames for sprite collection '{name}' — skipping .prm bake: {error}"
                );
            })
            .ok()
    };
    let diffuse_sources = read(&collection.diffuse, "diffuse")?;
    let spec_sources = read(&collection.spec, "specular")?;
    let normal_sources = read(&collection.normal, "normal")?;
    let filename_key =
        sprite_collection_key_for_sources(&diffuse_sources, &spec_sources, &normal_sources);
    let spec_sources = matched_companions(
        collection,
        &collection.spec,
        &spec_sources,
        "spec",
        "specular",
    );
    let normal_sources = matched_companions(
        collection,
        &collection.normal,
        &normal_sources,
        "normal",
        "normal",
    );

    let layer_count = collection.diffuse.len() as u16;
    let prm_path = cache_root.join(format!("{}.prm", cache_filename_for_key(&filename_key)));
    let mut whole_mask = PrmSlots::DIFFUSE;
    if spec_sources.is_some() {
        whole_mask |= PrmSlots::SPECULAR;
    }
    if normal_sources.is_some() {
        whole_mask |= PrmSlots::NORMAL;
    }
    // A collection that lost a slot in its last bake is not whole, so it bakes
    // again and warns again.
    if stored_sprite_sidecar_matches(&prm_path, &filename_key, layer_count, whole_mask) {
        return Some((filename_key, true));
    }

    let diffuse_frames = match decode_sprite_frames(&diffuse_sources) {
        Ok(frames) => frames,
        Err(error) => {
            log::warn!(
                "[prl-build] failed to decode diffuse frames for sprite collection '{name}' — skipping .prm bake: {error}"
            );
            return None;
        }
    };
    let Some(first_diffuse) = diffuse_frames.first() else {
        log::warn!(
            "[prl-build] sprite collection '{name}' has no decodable diffuse frames — skipping .prm bake"
        );
        return None;
    };
    let (width, height) = (first_diffuse.width, first_diffuse.height);
    if !frames_share_dimensions(&diffuse_frames, width, height) {
        log::warn!(
            "[prl-build] sprite collection '{name}' has ragged diffuse frame dimensions — skipping .prm bake"
        );
        return None;
    }
    let (width_u16, height_u16) = match (u16::try_from(width), u16::try_from(height)) {
        (Ok(width), Ok(height)) => (width, height),
        _ => {
            log::warn!(
                "[prl-build] sprite collection '{name}' frame dimensions {width}x{height} exceed the .prm representation — skipping .prm bake"
            );
            return None;
        }
    };

    let mut slots: [Option<PrmSlot>; 4] = [None, None, None, None];
    let mut slot_mask = PrmSlots::DIFFUSE;
    let lut = build_srgb_to_linear_lut();
    let mut diffuse_payload = Vec::new();
    for frame in &diffuse_frames {
        for mip in sprite_diffuse_mips(&frame.rgba, width, height, &lut) {
            diffuse_payload.extend_from_slice(&mip.rgba);
        }
    }
    slots[0] = Some(PrmSlot {
        format: PrmFormat::Rgba8UnormSrgb,
        width: width_u16,
        height: height_u16,
        level_count: expected_level_count(width_u16, height_u16),
        payload: diffuse_payload,
    });

    if let Some(spec_sources) = spec_sources {
        match decode_sprite_frames(spec_sources) {
            Ok(spec_frames) if frames_share_dimensions(&spec_frames, width, height) => {
                let mut payload = Vec::new();
                for frame in spec_frames {
                    let r8: Vec<u8> = frame
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|pixel| pixel[0])
                        .collect();
                    payload.extend_from_slice(&build_specular_chain(&r8, width, height));
                }
                slots[1] = Some(PrmSlot {
                    format: PrmFormat::R8Unorm,
                    width: width_u16,
                    height: height_u16,
                    level_count: expected_level_count(width_u16, height_u16),
                    payload,
                });
                slot_mask |= PrmSlots::SPECULAR;
            }
            Ok(_) => {
                log::warn!(
                    "[prl-build] sprite collection '{name}' has specular companion dimensions that do not match diffuse — omitting the specular slot"
                );
            }
            Err(error) => {
                log::warn!(
                    "[prl-build] failed to decode specular companion frames for sprite collection '{name}' — omitting the specular slot: {error}"
                );
            }
        }
    }

    if let Some(normal_sources) = normal_sources {
        match decode_sprite_frames(normal_sources) {
            Ok(normal_frames) if !frames_share_dimensions(&normal_frames, width, height) => {
                log::warn!(
                    "[prl-build] sprite collection '{name}' has normal companion dimensions that do not match diffuse — omitting the normal slot"
                );
            }
            Ok(normal_frames) => {
                let level_count = bc5_level_count(width_u16, height_u16);
                // The GPU refuses a compressed texture of any other size.
                let whole_blocks = width % 4 == 0 && height % 4 == 0;
                if level_count == 0 || !whole_blocks {
                    log::warn!(
                        "[prl-build] sprite collection '{name}' normal companion frames are {width}x{height}; each side must be a multiple of 4 — omitting the normal slot"
                    );
                } else {
                    let mut payload = Vec::new();
                    for frame in normal_frames {
                        payload.extend_from_slice(&build_normal_bc5_chain(
                            &frame.rgba,
                            width,
                            height,
                        ));
                    }
                    slots[2] = Some(PrmSlot {
                        format: PrmFormat::Bc5RgUnorm,
                        width: width_u16,
                        height: height_u16,
                        level_count,
                        payload,
                    });
                    slot_mask |= PrmSlots::NORMAL;
                }
            }
            Err(error) => {
                log::warn!(
                    "[prl-build] failed to decode normal companion frames for sprite collection '{name}' — omitting the normal slot: {error}"
                );
            }
        }
    }

    let prm = PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask,
            bundle_hash: filename_key,
            total_body_bytes: 0,
            layer_count,
        },
        slots,
    };
    let encoded = match prm.to_bytes() {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!(
                "[prl-build] failed to encode sprite collection '{name}' .prm — skipping bake: {error}"
            );
            return None;
        }
    };
    if let Err(error) = atomic_write(&prm_path, &encoded) {
        log::warn!(
            "[prl-build] failed to write sprite collection '{name}' .prm — skipping bake: {error}"
        );
        return None;
    }

    Some((filename_key, false))
}

/// Whether the sidecar at `prm_path` is the bake of `key`'s sources: its layer
/// count, exactly the slots of `slot_mask`, and every one of them parsing.
fn stored_sprite_sidecar_matches(
    prm_path: &Path,
    key: &[u8; 32],
    layer_count: u16,
    slot_mask: PrmSlots,
) -> bool {
    let Ok(bytes) = std::fs::read(prm_path) else {
        return false;
    };
    let (header, slots) = PrmFile::from_bytes_partial(&bytes);
    header.is_ok_and(|header| {
        header.bundle_hash == *key
            && header.layer_count == layer_count
            && header.slot_mask == slot_mask
            && cache_entry_has_valid_declared_slots(&header, &slots)
    })
}

#[cfg(test)]
#[path = "sprites_tests.rs"]
mod tests;
