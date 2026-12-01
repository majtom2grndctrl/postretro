//! Cold section goldens captured before changing the shadowmask fill lifetime.
use super::*;

// Captured cold at 7e7614d36, before production edits: default map density,
// four soft-shadow samples, compressed irradiance, empty stage cache. The
// gate-heavily-lit, soft_shadow_test and test_animated_weight_maps_mixed rows
// were recaptured when the fixture pipeline moved to the occluder partition,
// whose cells regroup their lightmap blocks, and gate-heavily-lit and
// soft_shadow_test again for the watertight tracer, whose shadow answers
// move their texels; four-layer-cut is synthetic. The id 42 digests were
// recaptured for `SMB8`, after these same rows passed with the old tag and
// every plane stored, and again for `SMB9`'s per-block mask layout with every
// id 22 digest, owner table and drop report unchanged; the mask copy's byte
// identity is pinned by `assert_masks_are_translations` and the chart-dump
// comparator.
fn expected_sections(name: &str) -> (&'static str, &'static str) {
    match name {
        "gate-heavily-lit" => (
            "9e5b6e23b38dcfa82468762518706e2a80976f759e9357d42869c5cf5c30a644",
            "9f79911a555d0943fda8f4767203a74261c43ce8e5822a18ca9b84ae6ac73469",
        ),
        "soft_shadow_test" => (
            "045753ebd02fff2c71287156b9549275888fcdae4e7074358868225b01724acb",
            "16a5df65d37aae78af50c63414154bbf72c78de67c7b40d9c6c1992728ae72a0",
        ),
        "test_animated_weight_maps_cap" => (
            "fe87dcb8396cfeee8452cce791c76eb38bec190c3741746950c7fb629c8a114d",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "test_animated_weight_maps_mixed" => (
            "97c932ecf437223b7a636298e9b98f9e6c3c9fa16184fe8cc0faa51c81b884ed",
            "c18b17ee0158e3285d000be3e2746f23402eb0d9f51992e402d6ab6d41e92ca0",
        ),
        "test_animated_weight_maps_occluded" => (
            "fe87dcb8396cfeee8452cce791c76eb38bec190c3741746950c7fb629c8a114d",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "test_animated_weight_maps_single" => (
            "fe87dcb8396cfeee8452cce791c76eb38bec190c3741746950c7fb629c8a114d",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        // Captured cold on the area-lights branch when the fixture joined
        // `GATE_FIXTURES`. An area light owns no shadowmask channel, so its
        // id 42 matches the animated fixtures', which have no owner either.
        "area-light-panel" => (
            "1bb40221e4b08a979107ff622724382bb004e83eae947d7b98cd0c97b0d93633",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "four-layer-cut" => (
            "a6faca302b8c39846d56eddc3924eadbc5fc082b55fbddb976ddd25d9c510b12",
            "ec9dc8314d83445d9d2426b5476a72061c4b4da0f57887d214642da0cb4dadb1",
        ),
        _ => panic!("missing pre-change section baseline: {name}"),
    }
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn entries(dir: &std::path::Path) -> Vec<Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| crate::cache::decode_entry_file_for_test(&entry.unwrap().path()))
        .collect()
}

fn assert_cache_contains(dir: &std::path::Path, section: &[u8]) {
    assert!(
        entries(dir).iter().any(|entry| entry.ends_with(section)),
        "id-22 cache entry must carry the exact section"
    );
}

/// One fixture loop checks both sections and the id-22 memo together.
#[test]
#[ignore = "cold gate-fixture baseline; run explicitly"]
fn layer_budget_sections_match_pre_change_cold_and_warm() {
    use crate::fixture_pipeline::{GATE_FIXTURES, load_fixture};
    for &name in GATE_FIXTURES {
        let fx = load_fixture(name);
        let dir = fresh_cache_dir(name);
        let cache = StageCache::new(&dir).unwrap();
        // The digests guard the layer budget, not the lighting; floor-off
        // bakes the pre-change bytes they were recorded from.
        let cfg = LightmapConfig {
            lightmap_density: lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS,
            penumbra_floor: false,
            ..config(false)
        };
        let bake = || {
            run_fused_with_geometry(
                &test_args(),
                Some(&cache),
                &fx.lights,
                None,
                &cfg,
                &BakeControl::unrestricted(),
                &BakeControl::unrestricted(),
                fx.geometry.clone(),
            )
        };
        let cold = bake();
        let id22 = cold.lightmap.section.to_bytes();
        let id42 = cold
            .shadowmask
            .as_ref()
            .map_or_else(Vec::new, ShadowmaskAtlasSection::to_bytes);
        let expected = expected_sections(name);
        assert_eq!(digest(&id22), expected.0, "{name}: cold id 22");
        assert_eq!(digest(&id42), expected.1, "{name}: cold id 42");
        println!(
            "BASELINE {name} layers={} id22={} id42={}",
            cold.lightmap.layer_count,
            digest(&id22),
            digest(&id42)
        );
        let has_blocks = !cold.lightmap.section.blocks.is_empty();
        if has_blocks {
            assert_cache_contains(&dir, &id22);
            assert_eq!(cache.test_access("lightmap_section").writes, 1);
        } else {
            assert_eq!(cache.test_access("lightmap_section").writes, 0);
        }
        cache.clear_test_accesses();
        let warm = bake();
        assert_eq!(
            cache.test_access("lightmap_section").read_hits,
            usize::from(has_blocks)
        );
        assert_eq!(warm.lightmap.section.to_bytes(), id22, "{name}: warm id 22");
        assert_eq!(
            warm.shadowmask
                .as_ref()
                .map_or_else(Vec::new, ShadowmaskAtlasSection::to_bytes),
            id42,
            "{name}: warm id 42"
        );
        drop(cache);
        std::fs::remove_dir_all(dir).unwrap();
    }
    let lights = broad_and_corner();
    let dir = fresh_cache_dir("baseline_four_layer_cut");
    let cache = StageCache::new(&dir).unwrap();
    // Reuse the established 24 m floor and 64-texel pool edge, unchanged.
    let mut geo = horizontal_quads(&[FLOOR]);
    let static_lights = StaticBakedLights::from_lights(&lights);
    let prepared = lightmap_bake::prepare_atlas_within(
        &mut geo,
        &static_lights,
        0.25,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(2),
        CUT_POOL_EDGE,
        &BakeControl::unrestricted(),
    )
    .unwrap();
    assert_eq!(prepared.layer_count, 4);
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let out = bake_fused_prepared(
        &test_args(),
        Some(&cache),
        &BakeControl::unrestricted(),
        &BakeControl::unrestricted(),
        &mut geo,
        &static_lights,
        &AlphaLightsNs::from_lights(&lights),
        None,
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &prims,
        &config(false),
        prepared,
        None,
        None,
    )
    .unwrap();
    let id22 = out.lightmap.section.to_bytes();
    let section = out.shadowmask.unwrap();
    let id42 = section.to_bytes();
    // The decoded memo payload is the report prefix, then the section.
    let memo = entries(&dir)
        .into_iter()
        .find(|entry| entry.ends_with(&id42))
        .unwrap();
    let prefix_len = memo.len() - id42.len() - 1;
    let report = &memo[..prefix_len];
    println!(
        "BASELINE four-layer-cut layers=4 id22={} id42={} owners={:?} report={:?} report_digest={}",
        digest(&id22),
        digest(&id42),
        section.owners,
        report,
        digest(report)
    );
    let expected = expected_sections("four-layer-cut");
    assert_eq!(digest(&id22), expected.0, "four-layer cut: cold id 22");
    assert_eq!(digest(&id42), expected.1, "four-layer cut: cold id 42");
    assert_eq!(section.owners, vec![[0, 1, 2, 3]; 4]);
    assert_eq!(
        report,
        [
            5, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0,
            200, 0, 0, 0
        ]
    );
    assert_cache_contains(&dir, &id22);
    drop(cache);
    std::fs::remove_dir_all(dir).unwrap();
}
