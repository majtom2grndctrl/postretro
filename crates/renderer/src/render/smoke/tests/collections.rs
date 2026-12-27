// Registration contract tests: draw params, shimmer classification and the
// asset cache.

use postretro_level_format::prm::PrmSlots;

use super::super::asset::SpriteAssetCache;
use super::super::draw_params::{build_draw_params, sprite_shimmer_flag};
use super::super::{SPRITE_DRAW_PARAMS_SIZE, sprite_specular_exponent_is_valid};

#[test]
fn draw_params_layout() {
    let bytes = build_draw_params(8, 0.3, 3.0, 2.5, 12.0, PrmSlots::DIFFUSE | PrmSlots::NORMAL);
    assert_eq!(bytes.len(), SPRITE_DRAW_PARAMS_SIZE);
    // `params` retains the former 16-byte layout exactly.
    let count = u32::from_ne_bytes(bytes[0..4].try_into().unwrap());
    assert_eq!(count, 8);
    let spec = f32::from_ne_bytes(bytes[4..8].try_into().unwrap());
    assert!((spec - 0.3).abs() < 1e-6);
    let lifetime = f32::from_ne_bytes(bytes[8..12].try_into().unwrap());
    assert!((lifetime - 3.0).abs() < 1e-6);
    let emissive = f32::from_ne_bytes(bytes[12..16].try_into().unwrap());
    assert!((emissive - 2.5).abs() < 1e-6);
    let shimmer = f32::from_ne_bytes(bytes[16..20].try_into().unwrap());
    assert_eq!(shimmer, 1.0);
    let exponent = f32::from_ne_bytes(bytes[20..24].try_into().unwrap());
    assert!((exponent - 12.0).abs() < 1e-6);
    assert_eq!(bytes[24..32], [0; 8]);
}

#[test]
fn diffuse_only_draw_params_keep_shimmer_clear_and_pack_default_exponent() {
    let bytes = build_draw_params(8, 0.3, 3.0, 0.0, 4.0, PrmSlots::DIFFUSE);
    assert_eq!(bytes.len(), SPRITE_DRAW_PARAMS_SIZE);
    assert_eq!(bytes[12..16], [0; 4]);
    assert_eq!(f32::from_ne_bytes(bytes[16..20].try_into().unwrap()), 0.0);
    assert_eq!(f32::from_ne_bytes(bytes[20..24].try_into().unwrap()), 4.0);
    assert_eq!(bytes[24..32], [0; 8]);
}

#[test]
fn sprite_registration_exponent_contract_accepts_only_finite_positive_values() {
    assert!(sprite_specular_exponent_is_valid(4.0));
    assert!(sprite_specular_exponent_is_valid(f32::MIN_POSITIVE));
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(!sprite_specular_exponent_is_valid(invalid));
    }
}

#[test]
fn asset_cache_uploads_once_and_shares_one_array_across_collection_ids() {
    let mut cache = SpriteAssetCache::new();
    let mut upload_count = 0;
    for collection_id in [
        "smoke|contract=short",
        "smoke|contract=long",
        "smoke|contract=emissive",
    ] {
        let uploaded = cache
            .get_or_try_upload("smoke", || {
                upload_count += 1;
                Some(())
            })
            .expect("the synthetic asset upload must succeed");
        if uploaded {
            assert_eq!(upload_count, 1, "the first id owns the only upload");
        }
        cache.record_collection(collection_id, "smoke");
    }

    assert_eq!(upload_count, 1, "N ids over one asset upload once");
    assert_eq!(cache.uploaded_asset_count(), 1);
    assert!(
        cache.collection_ids_share_uploaded_array("smoke|contract=short", "smoke|contract=long",)
    );
    assert!(
        cache
            .collection_ids_share_uploaded_array("smoke|contract=long", "smoke|contract=emissive",)
    );
    assert!(
        !cache.collection_ids_share_uploaded_array(
            "smoke|contract=short",
            "unregistered|contract=short",
        ),
        "an unregistered id cannot appear to own a shared uploaded array",
    );
}

#[test]
fn normal_slot_is_the_only_shimmer_classification_signal() {
    assert_eq!(
        sprite_shimmer_flag(PrmSlots::DIFFUSE | PrmSlots::NORMAL),
        1.0,
        "NORMAL must opt a collection into shimmer"
    );
    assert_eq!(
        sprite_shimmer_flag(PrmSlots::DIFFUSE),
        0.0,
        "diffuse-only collections stay isotropic"
    );
    assert_eq!(
        sprite_shimmer_flag(PrmSlots::DIFFUSE | PrmSlots::SPECULAR),
        0.0,
        "a specular mask without NORMAL cannot create shimmer"
    );
}
