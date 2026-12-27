// Baked sprite sidecar acceptance and PNG-fallback tests.

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::prm::{
    PORTABLE_MAX_TEXTURE_ARRAY_LAYERS, PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots,
    STAGE_VERSION, bc5_level_count, cache_filename_for_key, expected_level_count,
};
use postretro_level_format::sprite_collection::{SpriteCollection, find_sprite_collection};

use super::super::baked::{SpriteTextureLimits, load_baked_sprite_array, plan_baked_sprite_array};

static NEXT_SPRITE_PRM_FIXTURE_ID: AtomicU64 = AtomicU64::new(0);

fn temp_sprite_prm_fixture_root(test_name: &str) -> std::path::PathBuf {
    let id = NEXT_SPRITE_PRM_FIXTURE_ID.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "postretro_baked_sprite_{test_name}_{}_{}",
        std::process::id(),
        id
    ));
    fs::create_dir_all(root.join("smoke")).expect("fixture collection must be created");
    root
}

fn smoke_collection(texture_root: &std::path::Path) -> SpriteCollection {
    find_sprite_collection(&[texture_root], "smoke").expect("the fixture collection has frames")
}

fn layered_slot(format: PrmFormat, fill: u8) -> PrmSlot {
    sized_slot(format, fill, (4, 4))
}

fn sized_slot(format: PrmFormat, fill: u8, (width, height): (u16, u16)) -> PrmSlot {
    let level_count = match format {
        PrmFormat::Bc5RgUnorm => bc5_level_count(width, height),
        _ => expected_level_count(width, height),
    };
    let mut payload = Vec::new();
    for layer in 0..2 {
        for level in 0..level_count {
            let level_width = ((width as u32) >> level).max(1);
            let level_height = ((height as u32) >> level).max(1);
            let level_size = postretro_render_cpu::loaded_texture::level_byte_size(
                format,
                level_width,
                level_height,
            );
            payload.extend(vec![
                fill.wrapping_add(layer * 0x10).wrapping_add(level);
                level_size
            ]);
        }
    }
    PrmSlot {
        format,
        width,
        height,
        level_count,
        payload,
    }
}

fn companion_bearing_sprite_prm(bundle_hash: [u8; 32]) -> PrmFile {
    PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL,
            bundle_hash,
            total_body_bytes: 0,
            layer_count: 2,
        },
        slots: [
            Some(layered_slot(PrmFormat::Rgba8UnormSrgb, 0x10)),
            Some(layered_slot(PrmFormat::R8Unorm, 0x20)),
            Some(layered_slot(PrmFormat::Bc5RgUnorm, 0x30)),
            None,
        ],
    }
}

fn portable_sprite_texture_limits() -> SpriteTextureLimits {
    SpriteTextureLimits {
        max_texture_array_layers: PORTABLE_MAX_TEXTURE_ARRAY_LAYERS,
        max_texture_dimension_2d: 4096,
    }
}

#[test]
fn companion_sidecar_uses_the_shared_sprite_key_and_baked_plan_values() {
    let texture_root = temp_sprite_prm_fixture_root("companion-plan");
    fs::write(
        texture_root.join("smoke/smoke_00.png"),
        b"diffuse frame zero",
    )
    .expect("diffuse frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_01.png"),
        b"diffuse frame one",
    )
    .expect("diffuse frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_00_spec.png"),
        b"spec frame zero",
    )
    .expect("spec frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_01_spec.png"),
        b"spec frame one",
    )
    .expect("spec frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_00_normal.png"),
        b"normal frame zero",
    )
    .expect("normal frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_01_normal.png"),
        b"normal frame one",
    )
    .expect("normal frame must be written");

    let cache_root = texture_root.join("cache");
    fs::create_dir_all(&cache_root).expect("fixture cache must be created");
    let key = smoke_collection(&texture_root).filename_key();
    let filename = format!("{}.prm", cache_filename_for_key(&key));
    let fixture_path = cache_root.join(&filename);
    fs::write(
        &fixture_path,
        companion_bearing_sprite_prm(key)
            .to_bytes()
            .expect("fixture PRM must serialize"),
    )
    .expect("fixture sidecar must be written");
    assert_eq!(
        fixture_path.file_name().and_then(|name| name.to_str()),
        Some(filename.as_str()),
        "fixture filename must use the shared sprite collection key"
    );

    let (header, slots, plan) = load_baked_sprite_array(
        &smoke_collection(&texture_root),
        &cache_root,
        portable_sprite_texture_limits(),
    )
    .expect("shared key must resolve the companion-bearing sidecar");
    assert_eq!(header.layer_count, 2);
    assert_eq!(
        header.slot_mask,
        PrmSlots::DIFFUSE | PrmSlots::SPECULAR | PrmSlots::NORMAL
    );
    assert!(slots[1].is_ok(), "specular slot must parse");
    assert!(slots[2].is_ok(), "normal slot must parse");
    assert_eq!(plan.array_layer_count, 2);
    assert_eq!(
        plan.mip_level_count, 1,
        "a 4-texel frame has no mip to draw"
    );

    fs::remove_dir_all(&texture_root).expect("fixture root must be removed");
}

#[test]
fn mismatched_baked_header_layer_count_declines_to_the_png_fallback_plan() {
    let file = companion_bearing_sprite_prm([0xA5; 32]);
    let bytes = file.to_bytes().expect("fixture PRM must serialize");
    let (header, slots) = PrmFile::from_bytes_partial(&bytes);
    let header = header.expect("fixture header must parse");

    assert!(
        plan_baked_sprite_array(&header, &slots, 3, portable_sprite_texture_limits()).is_none(),
        "a sidecar whose layer count differs from the collection frame count must fall back"
    );
}

/// Slot 1 accepts both specular forms a sprite sidecar can carry. Pinning the
/// single-channel one here declined an otherwise valid surface-map sidecar
/// and dropped the collection to its PNG fallback; a two-channel specular
/// must plan exactly like the single-channel one, since the sprite path
/// reads only `.r` and both bind through the same D2-array entry.
#[test]
fn baked_sprite_plan_accepts_either_specular_slot_format() {
    let single_channel = companion_bearing_sprite_prm([0xA5; 32]);
    let mut surface_map = companion_bearing_sprite_prm([0xA5; 32]);
    surface_map.slots[1] = Some(layered_slot(PrmFormat::Rg8Unorm, 0x20));

    let plan_for = |file: &PrmFile| {
        let bytes = file.to_bytes().expect("fixture PRM must serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("fixture header must parse");
        assert!(slots[1].is_ok(), "specular slot must parse");
        plan_baked_sprite_array(&header, &slots, 2, portable_sprite_texture_limits())
    };

    let baseline = plan_for(&single_channel).expect("R8Unorm specular must plan");
    let widened =
        plan_for(&surface_map).expect("an Rg8Unorm surface map on slot 1 must plan, not fall back");
    assert_eq!(
        widened, baseline,
        "the surface map must produce the same upload plan as the single-channel specular"
    );
}

// Regression: a normal map of any other size panicked as its texture was made.
#[test]
fn baked_sprite_plan_declines_a_normal_map_that_is_not_whole_blocks() {
    for (size, plans) in [((8, 12), true), ((8, 6), false), ((6, 8), false)] {
        let mut file = companion_bearing_sprite_prm([0xA5; 32]);
        file.slots[0] = Some(sized_slot(PrmFormat::Rgba8UnormSrgb, 0x10, size));
        file.slots[1] = Some(sized_slot(PrmFormat::R8Unorm, 0x20, size));
        file.slots[2] = Some(sized_slot(PrmFormat::Bc5RgUnorm, 0x30, size));
        let bytes = file.to_bytes().expect("fixture PRM must serialize");
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("fixture header must parse");
        assert!(slots[2].is_ok(), "{size:?}: the slot itself is sound");
        let plan = plan_baked_sprite_array(&header, &slots, 2, portable_sprite_texture_limits());
        assert_eq!(plan.is_some(), plans, "{size:?}");
    }
}

/// The other slots keep their exact format contracts: widening slot 1 must
/// not widen slot 0 or slot 2.
#[test]
fn baked_sprite_plan_still_rejects_a_surface_map_on_other_slots() {
    for slot_index in [0usize, 2] {
        let mut file = companion_bearing_sprite_prm([0xA5; 32]);
        file.slots[slot_index] = Some(layered_slot(PrmFormat::Rg8Unorm, 0x40));
        // Slot 0/2 reject tag 4 at the wire level, so the slot itself must
        // not parse — the sidecar can never reach the plan as valid.
        let Ok(bytes) = file.to_bytes() else {
            continue;
        };
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let declined = match header {
            Ok(header) => {
                plan_baked_sprite_array(&header, &slots, 2, portable_sprite_texture_limits())
                    .is_none()
            }
            Err(_) => true,
        };
        assert!(
            declined,
            "slot {slot_index} must not accept the surface-map format"
        );
    }
}

#[test]
fn incompatible_sprite_slot_schema_declines_to_png_fallback() {
    // Regression: generic PRM validation admitted the legacy RGBA normal
    // format even though sprite sidecars require BC5 normal arrays.
    let texture_root = temp_sprite_prm_fixture_root("incompatible-schema");
    fs::write(
        texture_root.join("smoke/smoke_00.png"),
        b"diffuse frame zero",
    )
    .unwrap();
    fs::write(
        texture_root.join("smoke/smoke_01.png"),
        b"diffuse frame one",
    )
    .unwrap();
    let cache_root = texture_root.join("cache");
    fs::create_dir_all(&cache_root).unwrap();
    let key = smoke_collection(&texture_root).filename_key();
    let mut file = companion_bearing_sprite_prm(key);
    file.slots[2] = Some(layered_slot(PrmFormat::Rgba8Unorm, 0x30));
    fs::write(
        cache_root.join(format!("{}.prm", cache_filename_for_key(&key))),
        file.to_bytes()
            .expect("generic PRM schema remains serializable"),
    )
    .unwrap();

    assert!(
        load_baked_sprite_array(
            &smoke_collection(&texture_root),
            &cache_root,
            portable_sprite_texture_limits(),
        )
        .is_none(),
        "an incompatible sprite schema must use the PNG fallback"
    );

    fs::remove_dir_all(texture_root).unwrap();
}

#[test]
fn baked_sprite_plan_declines_device_layer_and_dimension_limit_overruns() {
    let file = companion_bearing_sprite_prm([0xA5; 32]);
    let bytes = file.to_bytes().expect("fixture PRM must serialize");
    let (header, slots) = PrmFile::from_bytes_partial(&bytes);
    let header = header.expect("fixture header must parse");

    assert!(
        plan_baked_sprite_array(
            &header,
            &slots,
            2,
            SpriteTextureLimits {
                max_texture_array_layers: 1,
                max_texture_dimension_2d: 4096,
            },
        )
        .is_none(),
        "a portable sidecar must still fit the active device layer cap"
    );
    assert!(
        plan_baked_sprite_array(
            &header,
            &slots,
            2,
            SpriteTextureLimits {
                max_texture_array_layers: 2,
                max_texture_dimension_2d: 2,
            },
        )
        .is_none(),
        "a portable sidecar must still fit the active device dimension cap"
    );
}

#[test]
fn mismatched_baked_bundle_hash_declines_to_png_fallback() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let texture_root = temp_sprite_prm_fixture_root("bundle-hash-mismatch");
    fs::write(
        texture_root.join("smoke/smoke_00.png"),
        b"diffuse frame zero",
    )
    .expect("diffuse frame must be written");
    fs::write(
        texture_root.join("smoke/smoke_01.png"),
        b"diffuse frame one",
    )
    .expect("diffuse frame must be written");
    let cache_root = texture_root.join("cache");
    fs::create_dir_all(&cache_root).expect("fixture cache must be created");
    let lookup_key = smoke_collection(&texture_root).filename_key();
    let fixture_path = cache_root.join(format!("{}.prm", cache_filename_for_key(&lookup_key)));
    fs::write(
        &fixture_path,
        companion_bearing_sprite_prm([0x5A; 32])
            .to_bytes()
            .expect("fixture PRM must serialize"),
    )
    .expect("fixture sidecar must be written");

    let capture = LogCapture::start();
    assert!(
        load_baked_sprite_array(
            &smoke_collection(&texture_root),
            &cache_root,
            portable_sprite_texture_limits(),
        )
        .is_none(),
        "a sidecar stored under the lookup filename must still carry that key"
    );
    capture.assert_logged_once(Level::Warn, "does not match its lookup key");

    fs::remove_dir_all(&texture_root).expect("fixture root must be removed");
}

#[test]
fn a_collection_with_no_baked_file_warns_and_leaves_its_pngs_to_be_decoded() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let texture_root = temp_sprite_prm_fixture_root("missing-sidecar");
    fs::write(texture_root.join("smoke/smoke_00.png"), b"diffuse frame").unwrap();

    let capture = LogCapture::start();
    assert!(
        load_baked_sprite_array(
            &smoke_collection(&texture_root),
            &texture_root.join("cache"),
            portable_sprite_texture_limits(),
        )
        .is_none()
    );
    capture.assert_logged_once(Level::Warn, "Collection 'smoke' has no baked file");

    fs::remove_dir_all(&texture_root).unwrap();
}
