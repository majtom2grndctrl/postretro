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
// comparator. Every id 22 digest, and the id 42 digest of each row whose
// shadow mask has an owner, was recaptured for local-edit-warm-builds Task 1
// (65d1903ca): canonical corner order moved each chart's frame (origin,
// u-axis) off the parser's first corner, and the chart texel seed folds the
// frame. The rows with no mask owner keep their id 42. The id 22 and id 42
// digests of gate-heavily-lit, soft_shadow_test and
// test_animated_weight_maps_mixed, and area-light-panel's id 22, were
// recaptured for local-edit-warm-builds Task 14c: the BSP splitter breaks
// score ties on the canonical plane, never brush or side order, so these
// fixtures' splits, and the faces and charts cut from them, moved.
// Each passed at the parent (81429ffb2).
fn expected_sections(name: &str) -> (&'static str, &'static str) {
    match name {
        "gate-heavily-lit" => (
            "7d392ee89df879d66545d001af5d67e2b354b7e8db7ca63cba71f908c00262fe",
            "5dd8bcfea1f373a55c28907137a717407db05d058114542f72ba5506accad82a",
        ),
        "soft_shadow_test" => (
            "861c4ebac2caf090a6d4154586e7463a6e79b037d2b7d15002926b68c911d99a",
            "a3c1c9764a5e07d6613a0598838dc4388bfcc1e53b7c7504ad553d41dba75764",
        ),
        "test_animated_weight_maps_cap" => (
            "5419d7fa998d7497a99a3f49f7ec248a47b6b5eb1e417e2240298b3b1b71def0",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "test_animated_weight_maps_mixed" => (
            "2c7d2e14338bd6cda905cbf2b3511787f9cc169a0b26a76d7ec767c0d95f67c7",
            "3e667fcc41852d9fd3c7edd91a915a16cb2e5a4149b0b69507e64119a675accb",
        ),
        "test_animated_weight_maps_occluded" => (
            "5419d7fa998d7497a99a3f49f7ec248a47b6b5eb1e417e2240298b3b1b71def0",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "test_animated_weight_maps_single" => (
            "5419d7fa998d7497a99a3f49f7ec248a47b6b5eb1e417e2240298b3b1b71def0",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        // Captured cold on the area-lights branch when the fixture joined
        // `GATE_FIXTURES`. An area light owns no shadowmask channel, so its
        // id 42 matches the animated fixtures', which have no owner either.
        "area-light-panel" => (
            "ca1efba7f7f977ae9e0f78c65cf1fd961b5a38c9a767fe5034b77821427cf967",
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
        ),
        "four-layer-cut" => (
            "09d3e88b985b9a257cec080ae59d38e6ba2271bb5db3e1554342f9a8583a5fc3",
            "cd7e1c7fb0ae072a87368b4bb30a8b17897157cf9a844cb92dddd6fe3a6153c6",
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
    // Every pin is checked before the test fails, so one run names each
    // moved row.
    let mut moved: Vec<String> = Vec::new();
    let mut check = |what: String, actual: String, expected: &str| {
        if actual != expected {
            moved.push(format!("{what}: {actual} (pinned {expected})"));
        }
    };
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
        check(format!("{name}: cold id 22"), digest(&id22), expected.0);
        check(format!("{name}: cold id 42"), digest(&id42), expected.1);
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
    check(
        "four-layer cut: cold id 22".to_owned(),
        digest(&id22),
        expected.0,
    );
    check(
        "four-layer cut: cold id 42".to_owned(),
        digest(&id42),
        expected.1,
    );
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
    assert!(
        moved.is_empty(),
        "pinned sections moved:\n{}",
        moved.join("\n")
    );
}
