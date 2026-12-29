// Working-set gate boundaries across atlas preparation, memo admission and bake.
// See: context/lib/build_pipeline.md §Compiler pipeline
use super::*;

fn prepare(geometry: &mut GeometryResult, lights: &[MapLight], density: f32) -> PreparedAtlas {
    lightmap_bake::prepare_atlas_within(
        geometry,
        &StaticBakedLights::from_lights(lights),
        density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(2),
        64,
        &BakeControl::unrestricted(),
    )
    .unwrap()
}

#[test]
fn budget_gate_compiles_over_256_layers_and_pre_cut_area_above_the_retired_cap() {
    let mut geometry = quads_in_one_cell(257);
    let lights = vec![point_light(DVec3::new(6.0, 3.0, 6.0), [1.0; 3])];
    let prepared = prepare(&mut geometry, &lights, 0.2);
    assert!(prepared.layer_count > 256, "{}", prepared.layer_count);
    let minimum = lightmap_bake::minimum_working_set_bytes(&geometry, &prepared.charts, 64, false);
    assert!(minimum > 256 * 64 * 64, "{minimum}");
    for uncompressed in [false, true] {
        let minimum =
            lightmap_bake::minimum_working_set_bytes(&geometry, &prepared.charts, 64, uncompressed);
        // The floor bounds the other terms alone, at any budget.
        assert!(
            minimum
                <= predicted_other_terms(
                    &prepared,
                    metadata_counts(&prepared, &lights),
                    uncompressed
                )
                .total()
        );
    }
    let (bvh, primitives, _) = build_bvh(&geometry).unwrap();
    let mut args = test_args();
    args.working_set_max_bytes = peak_at(&prepared, &lights, false, AMPLE_BUDGET).total();
    let out = bake_fused_prepared(
        &args,
        None,
        &BakeControl::unrestricted(),
        &BakeControl::unrestricted(),
        &geometry,
        &StaticBakedLights::from_lights(&lights),
        &AlphaLightsNs::from_lights(&lights),
        None,
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config(false),
        prepared,
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(out.lightmap.layer_count, 257);
    assert_eq!(out.lightmap.section.blocks.len(), 257);
}

// The gate reports, never refuses: at the other terms plus the largest item
// the stage predicts no overrun; one byte under, it reports the overrun from
// the prediction, the same report cold, filling a cache and warm, and every
// build completes, equal to cold, reading its lighting memos as usual.
#[test]
fn budget_gate_one_below_the_boundary_reports_and_completes_equal_to_cold() {
    let lights = vec![point_light(DVec3::new(6.0, 3.0, 6.0), [1.0; 3])];
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let run = |budget, cache: Option<&StageCache>| {
        let mut geometry = quads_in_one_cell(3);
        let prepared = prepare(&mut geometry, &lights, 0.25);
        let (bvh, primitives, _) = build_bvh(&geometry).unwrap();
        let mut args = test_args();
        args.working_set_max_bytes = budget;
        bake_fused_prepared(
            &args,
            cache,
            &BakeControl::unrestricted(),
            &BakeControl::unrestricted(),
            &geometry,
            &StaticBakedLights::from_lights(&lights),
            &AlphaLightsNs::from_lights(&lights),
            None,
            &[],
            &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
            &bvh,
            &primitives,
            &config(false),
            prepared,
            None,
            None,
            None,
        )
        .expect("the lightmap stage never refuses")
    };
    let mut geometry = quads_in_one_cell(3);
    let prepared = prepare(&mut geometry, &lights, 0.25);
    // The stage counts the BVH's primitives.
    let (_, primitives, _) = build_bvh(&geometry).unwrap();
    let counts = MetadataCounts::new(
        &StaticBakedLights::from_lights(&lights),
        &AlphaLightsNs::from_lights(&lights),
        primitives.len(),
    );
    let ample = gate_at(&prepared, &lights, counts, false, AMPLE_BUDGET);
    let boundary = ample.other_terms + ample.largest.expect("one item at least").bytes;
    let at = gate_at(&prepared, &lights, counts, false, boundary);
    assert!(!at.overrun());
    assert_eq!(at.predicted_total(), boundary);
    let under = gate_at(&prepared, &lights, counts, false, boundary - 1);
    assert!(under.overrun());
    assert_eq!(under.predicted_total(), boundary);

    let reference = run(AMPLE_BUDGET, None);
    let cold = run(boundary - 1, None);
    let populated = run(boundary - 1, Some(&cache));
    let warm = run(boundary - 1, Some(&cache));
    for (name, built) in [("cold", &cold), ("populated", &populated), ("warm", &warm)] {
        assert_eq!(
            built.working_set, under,
            "{name}: the report is the prediction's"
        );
        assert_eq!(built.lightmap.section, reference.lightmap.section, "{name}");
        assert_eq!(built.shadowmask, reference.shadowmask, "{name}");
    }
    assert_eq!(reference.working_set, ample);
    assert_eq!(
        cache.test_access("lightmap_section").read_hits,
        1,
        "warm served its section"
    );
}

#[test]
fn budget_gate_no_static_or_no_placed_chart_costs_zero() {
    let mut geometry = quads_in_one_cell(257);
    let no_static = prepare(&mut geometry, &[], 0.001);
    assert!(no_static.placements.is_empty());
    assert!(no_static.layout.blocks.is_empty());
    for budget in [0, AMPLE_BUDGET] {
        assert_eq!(peak_at(&no_static, &[], false, budget).total(), 0);
        assert_eq!(peak_at(&no_static, &[], true, budget).total(), 0);
        let report = gate_at(
            &no_static,
            &[],
            metadata_counts(&no_static, &[]),
            true,
            budget,
        );
        assert_eq!(report.predicted_total(), 0);
        assert!(!report.overrun());
    }
    let lights = vec![point_light(DVec3::new(0.0, 3.0, 0.0), [1.0; 3])];
    let mut empty = geometry.clone();
    empty.geometry.vertices.clear();
    empty.geometry.indices.clear();
    empty.geometry.faces.clear();
    empty.face_index_ranges.clear();
    let prepared = prepare(&mut empty, &lights, 0.25);
    assert_eq!(peak_at(&prepared, &lights, false, 0).total(), 0);
    let report = gate_at(
        &prepared,
        &lights,
        metadata_counts(&prepared, &lights),
        false,
        0,
    );
    assert_eq!(report.predicted_total(), 0);
    assert!(!report.overrun());
}

#[test]
fn budget_gate_shadowmask_term_counts_one_layer_plus_cut_carry_and_encode_scratch() {
    let lights = broad_and_corner();
    let mut prepared = prepare(&mut quads_in_one_cell(3), &lights, 0.25);
    let before = predicted_other_terms(&prepared, metadata_counts(&prepared, &lights), false);
    prepared.layer_count += 100;
    assert_eq!(
        before.shadowmask_fill,
        predicted_other_terms(&prepared, metadata_counts(&prepared, &lights), false)
            .shadowmask_fill
    );
    assert_eq!(
        before.shadowmask_encode_scratch,
        10 * u64::from(prepared.atlas_width) * u64::from(prepared.atlas_height)
    );
    let cut = prepare(&mut horizontal_quads(&[FLOOR]), &lights, 0.25);
    assert!(!cut.cut_parents.is_empty());
    for uncompressed in [false, true] {
        // The uncut parent is the pre-cut input to the lower bound.
        let parent = horizontal_quads(&[FLOOR]);
        let charts = lightmap_bake::plan_cut_charts(
            &mut parent.clone(),
            &StaticBakedLights::from_lights(&lights),
            0.25,
            &[],
            2048,
            u64::MAX,
            uncompressed,
        )
        .unwrap()
        .charts;
        let minimum = lightmap_bake::minimum_working_set_bytes(&parent, &charts, 64, uncompressed);
        let peak = predicted_other_terms(&cut, metadata_counts(&cut, &lights), uncompressed);
        assert!(minimum <= peak.total());
        assert_eq!(
            peak.shadowmask_fill,
            4 * u64::from(cut.atlas_width) * u64::from(cut.atlas_height)
                + shadowmask_bake::maximum_cut_carry_bytes(&cut)
        );
    }
}
