// Pre-cut lower-bound proof against the packed stage's actual prediction.
use super::*;
use crate::lightmap_bake::{BlockOrdering, minimum_working_set_bytes};

// The floor reports, never refuses: at the minimum nothing is reported; one
// byte under, the overrun is reported by name and the same cut follows.
#[test]
fn pre_cut_budget_one_below_the_minimum_reports_and_cuts_the_same() {
    let (geometry, _) = three_leaf_fixture();
    let lights = lit();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let charts = lightmap_bake::plan_cut_charts(
        &mut geometry.clone(),
        &static_lights,
        0.1,
        &[],
        2048,
        u64::MAX,
        false,
    )
    .unwrap()
    .charts;
    for uncompressed in [false, true] {
        let minimum = minimum_working_set_bytes(&geometry, &charts, 64, uncompressed);
        let cut_at = |budget| {
            let mut cut_geometry = geometry.clone();
            let cut = lightmap_bake::plan_cut_charts(
                &mut cut_geometry,
                &static_lights,
                0.1,
                &[],
                64,
                budget,
                uncompressed,
            )
            .expect("the floor never refuses");
            (cut_geometry, cut)
        };
        let (at_geometry, at) = cut_at(minimum);
        assert_eq!(at.floor_overrun, None);
        assert!(at.face_remap.is_some(), "equality must reach the cut");
        let (under_geometry, under) = cut_at(minimum - 1);
        assert_eq!(
            under.floor_overrun,
            Some(lightmap_bake::FloorOverrun {
                minimum,
                budget: minimum - 1
            })
        );
        assert_eq!(under.face_remap, at.face_remap);
        assert_eq!(format!("{:?}", under.charts), format!("{:?}", at.charts));
        assert_eq!(
            under_geometry.geometry.vertices,
            at_geometry.geometry.vertices
        );
    }
}

// The floor reads the polygon's area, not its cut grid: at the packed stage's
// other terms, which the empty grid windows exceed, the sparse polygon is not
// reported.
#[test]
fn pre_cut_sparse_polygon_is_not_reported_when_empty_grid_windows_exceed_the_budget() {
    let (mut geometry, _) = three_leaf_fixture();
    geometry.geometry.vertices.clear();
    geometry.geometry.indices.clear();
    geometry.geometry.faces.clear();
    geometry.face_index_ranges.clear();
    // Short first edge fixes the chart axes; a long, thin diagonal triangle
    // then misses almost every window in its large axis-aligned cut grid.
    let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3000.0, 0.0, 3000.0]];
    geometry.geometry.vertices.extend(points.map(|p| {
        Vertex::new(
            p,
            [0.0; 2],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0; 2],
            0,
        )
    }));
    geometry.geometry.indices = vec![0, 1, 2];
    geometry.geometry.faces = vec![FaceMeta {
        leaf_index: 0,
        texture_index: 0,
    }];
    geometry.face_index_ranges = vec![FaceIndexRange {
        index_offset: 0,
        index_count: 3,
    }];
    let lights = lit();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let charts = lightmap_bake::plan_cut_charts(
        &mut geometry.clone(),
        &static_lights,
        1.0,
        &[],
        8192,
        u64::MAX,
        false,
    )
    .unwrap()
    .charts;
    let windows =
        lightmap_bake::planned_chart_area(&charts, &lightmap_bake::plan_face_cuts(&charts, 64));
    for uncompressed in [false, true] {
        let mut packed_geo = geometry.clone();
        let cut = lightmap_bake::plan_cut_charts(
            &mut packed_geo,
            &static_lights,
            1.0,
            &[],
            64,
            u64::MAX,
            uncompressed,
        )
        .unwrap();
        let packed = lightmap_bake::pack_cut_charts(
            &mut packed_geo,
            &static_lights,
            cut.charts,
            cut.cut_parents,
            BlockOrdering::by_cell_id(2),
            64,
            &BakeControl::unrestricted(),
        )
        .unwrap();
        // The stage's terms but the partition window, which no budget moves.
        let prediction = crate::pipeline::lightmap_stage::predicted_other_terms(
            &packed,
            crate::pipeline::lightmap_stage::MetadataCounts::new(
                &static_lights,
                &crate::light_namespaces::AlphaLightsNs::from_lights(&lights),
                packed.charts.len(),
            ),
            uncompressed,
        )
        .total();
        let minimum = minimum_working_set_bytes(&geometry, &charts, 64, uncompressed);
        assert!(
            minimum <= prediction,
            "minimum{minimum} prediction{prediction}"
        );
        assert!(
            windows * if uncompressed { 8 } else { 1 } > prediction,
            "windows{windows} prediction{prediction}"
        );
        let cut = lightmap_bake::plan_cut_charts(
            &mut geometry.clone(),
            &static_lights,
            1.0,
            &[],
            64,
            prediction,
            uncompressed,
        )
        .unwrap();
        assert_eq!(cut.floor_overrun, None, "the polygon's area fits");
    }
}

// W2: on a dev map at a finer `_lightmap_density` with uncompressed
// irradiance (8 B a texel), whose SH base and delta gates admit a budget below
// atlas preparation's floor on encoded irradiance bytes (the map has no
// mover), the floor reports its overrun by name and the build completes; the
// lightmap stage reports its own overrun and admits its partitions singly.
// The PRL equals a build at the default budget.
#[test]
fn a_budget_below_the_atlas_floor_reports_and_the_build_equals_an_ample_one() {
    use crate::pipeline::mover_window_tests::{dev_map_in, try_compile_measured};

    let root = tempfile::tempdir().expect("root");
    let map = dev_map_in(root.path(), "probe-tiles-convex-room", "fine", |text| {
        text.replacen(
            "\"classname\" \"worldspawn\"",
            "\"classname\" \"worldspawn\"\n\"_lightmap_density\" \"0.015\"",
            1,
        )
    });
    let ample_out = tempfile::tempdir().expect("ample out");
    const FLAGS: [&str; 4] = [
        "--no-cache",
        "--uncompressed-irradiance",
        "--soft-shadow-samples",
        "4",
    ];
    let ample = try_compile_measured(&map, ample_out.path(), &FLAGS, 4)
        .unwrap_or_else(|(error, _)| panic!("the ample build compiles: {error:#}"));
    assert_eq!(
        ample.floor,
        Some(None),
        "the default budget holds the floor"
    );
    let budget = ample
        .base
        .estimated_peak_bytes
        .max(ample.delta.estimated_peak_bytes);
    let small_out = tempfile::tempdir().expect("small out");
    let budget_flag = budget.to_string();
    let small = try_compile_measured(
        &map,
        small_out.path(),
        &[&FLAGS[..], &["--working-set-max-size", &budget_flag]].concat(),
        4,
    )
    .unwrap_or_else(|(error, _)| {
        panic!("the floor and the lightmap stage report, never refuse: {error:#}")
    });
    let overrun = small
        .floor
        .flatten()
        .expect("the floor reports its overrun");
    assert_eq!(overrun.budget, budget);
    assert!(
        overrun.minimum > budget,
        "the fixture's floor {} must pass the SH gates' {budget}",
        overrun.minimum
    );
    let read = |dir: &tempfile::TempDir| std::fs::read(dir.path().join("out.prl")).expect("PRL");
    assert!(
        read(&small_out) == read(&ample_out),
        "the reported build equals the ample one"
    );
}
