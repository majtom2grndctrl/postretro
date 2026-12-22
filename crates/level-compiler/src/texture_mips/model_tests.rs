// Model bundle bake: siblings beside the base color bake as the world's bundle.
// See: context/lib/build_pipeline.md §Baked texture mips

use super::*;
use postretro_level_format::bundle_key::BUNDLE_SIBLING_SUFFIXES;
use postretro_level_format::model_bundle::ModelBundle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "prl-build-model-bundle-{label}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            (x * 37 + y * 11 + seed) as u8,
            (x * 13 + y * 29 + seed * 3) as u8,
            (x * 7 + y * 43 + seed * 5) as u8,
            255,
        ])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// `stem.png` plus one PNG per suffix in `siblings`, all `size`×`size`.
fn write_bundle(dir: &Path, stem: &str, siblings: &[&str], size: u32) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let base = dir.join(format!("{stem}.png"));
    std::fs::write(&base, png(size, size, 0)).unwrap();
    for (index, suffix) in siblings.iter().enumerate() {
        std::fs::write(
            dir.join(format!("{stem}{suffix}.png")),
            png(size, size, index as u32 + 1),
        )
        .unwrap();
    }
    base
}

fn sidecar(cache: &Path, key: &[u8; 32]) -> PathBuf {
    cache.join(format!("{}.prm", cache_filename_for_key(key)))
}

/// One bundle, one address, one sidecar: a model texture with every sibling
/// bakes to the bytes a world texture with the same files bakes to.
#[test]
fn model_bundle_with_every_sibling_bakes_the_world_bundle() {
    let root = scratch("full");
    let model_dir = root.join("models/rifle");
    let base = write_bundle(&model_dir, "rifle", &BUNDLE_SIBLING_SUFFIXES, 8);
    let textures = root.join("textures");
    std::fs::create_dir_all(textures.join("weapons")).unwrap();
    for name in std::fs::read_dir(&model_dir).unwrap().flatten() {
        std::fs::copy(name.path(), textures.join("weapons").join(name.file_name())).unwrap();
    }

    let model_cache = root.join("model-cache");
    let (key, served) = bake_model_texture_served(&base, &model_cache).unwrap();
    assert!(!served);
    assert_eq!(key, ModelBundle::read(&base).unwrap().key());
    assert_ne!(
        key,
        *blake3::hash(&std::fs::read(&base).unwrap()).as_bytes(),
        "siblings move the bundle off the diffuse-only address"
    );
    let model_bytes = std::fs::read(sidecar(&model_cache, &key)).unwrap();
    let (header, slots) = PrmFile::from_bytes_partial(&model_bytes);
    assert_eq!(
        header.unwrap().slot_mask,
        PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL | PrmSlots::EMISSIVE
    );
    assert!(slots.iter().all(Result::is_ok));
    assert_eq!(slots[1].as_ref().unwrap().format, PrmFormat::Rgba8Unorm);

    let world_cache = root.join("world-cache");
    let (world_keys, _) =
        bake_world_texture_mips(&["weapons/rifle".to_string()], &textures, &world_cache).unwrap();
    assert_eq!(world_keys["weapons/rifle"], key);
    assert_eq!(
        std::fs::read(sidecar(&world_cache, &key)).unwrap(),
        model_bytes,
        "the model bake encodes exactly as the world bake"
    );

    let (again, served) = bake_model_texture_served(&base, &model_cache).unwrap();
    assert_eq!(again, key);
    assert!(served, "a second bake is a cache hit");
    let _ = std::fs::remove_dir_all(&root);
}

/// Without siblings a model texture keeps `blake3(PNG)` and the sidecar a
/// diffuse-only world bake writes.
#[test]
fn model_bundle_without_siblings_keeps_the_diffuse_address() {
    let root = scratch("diffuse");
    let base = write_bundle(&root.join("models"), "crate", &[], 4);
    let cache = root.join("cache");
    let key = bake_model_texture(&base, &cache).unwrap();
    assert_eq!(
        key,
        *blake3::hash(&std::fs::read(&base).unwrap()).as_bytes()
    );
    let (header, _) = PrmFile::from_bytes_partial(&std::fs::read(sidecar(&cache, &key)).unwrap());
    assert_eq!(header.unwrap().slot_mask, PrmSlots::DIFFUSE);
    let _ = std::fs::remove_dir_all(&root);
}

/// A model bundle takes the world's dimension bails.
#[test]
fn model_bundle_rejects_mismatched_sibling_dimensions() {
    let root = scratch("dimensions");
    let dir = root.join("models");
    let base = write_bundle(&dir, "panel", &["_s"], 8);
    std::fs::write(dir.join("panel_h.png"), png(4, 4, 9)).unwrap();
    let error = bake_model_texture(&base, &root.join("cache")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("_h.png dimensions must match diffuse"),
        "{error}"
    );

    std::fs::remove_file(dir.join("panel_h.png")).unwrap();
    std::fs::write(dir.join("panel_e.png"), png(4, 4, 9)).unwrap();
    let error = bake_model_texture(&base, &root.join("cache")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("_e.png dimensions must match diffuse"),
        "{error}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// An edited sibling is a different bundle: a new address, and the old
/// sidecar left alone.
#[test]
fn model_bundle_moves_when_a_sibling_changes() {
    let root = scratch("edit");
    let dir = root.join("models");
    let base = write_bundle(&dir, "door", &["_n"], 8);
    let cache = root.join("cache");
    let before = bake_model_texture(&base, &cache).unwrap();
    std::fs::write(dir.join("door_n.png"), png(8, 8, 42)).unwrap();
    let after = bake_model_texture(&base, &cache).unwrap();
    assert_ne!(before, after);
    assert!(sidecar(&cache, &before).is_file());
    assert!(sidecar(&cache, &after).is_file());
    let _ = std::fs::remove_dir_all(&root);
}
