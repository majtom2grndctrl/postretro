use super::super::relation::bake_relation;
use super::super::test_fixtures::{bounds, fluid, open_strip, placed, residency};
use super::*;

/// A water probe binding no world face.
fn water() -> FitProbe {
    FitProbe {
        binds_water: true,
        world_faces: Vec::new(),
    }
}

/// A world-face probe whose one bound face lies `x0..x1` along X, on the
/// floor of the strip.
fn world(x0: f32, x1: f32) -> FitProbe {
    FitProbe {
        binds_water: false,
        world_faces: vec![bounds([x0, 0.0, 1.0], [x1, 0.0, 2.0])],
    }
}

const ALL: FitReach = FitReach {
    lead: FitReach::EVERY_LEAD,
    reflection_distance: None,
};

/// Each camera cell's (water, world) sets at `reach`.
fn sets(scene: &FitScene<'_>, reach: FitReach) -> Vec<(Vec<u32>, Vec<u32>)> {
    scene
        .fit_sets(reach)
        .into_iter()
        .map(|fit| (fit.water, fit.world))
        .collect()
}

#[test]
fn a_probe_spanning_two_cells_is_in_the_fit_of_a_camera_that_reaches_either() {
    // Probe 0's fluid face crosses from cell 1 into cell 2.
    let cells = open_strip(3, 1);
    let relation = bake_relation(&[placed(&[0], &[])], &cells, &fluid(&[(5.0, 9.0)])).unwrap();
    let probes = [water()];
    // Camera 0 reaches cell 1 only; camera 1 itself; camera 2 cell 2 only.
    let id51 = residency(&[&[(0, 0), (1, 0)], &[(1, 0)], &[(2, 0)]]);
    let scene = FitScene::new(&relation, &probes, &id51, &cells, &[]).unwrap();

    for fit in scene.fit_sets(ALL) {
        assert_eq!(fit.water, [0], "camera cell {}", fit.camera_cell);
        assert!(fit.world.is_empty());
    }
}

#[test]
fn pinned_cells_count_in_every_camera_cells_fit() {
    // Probe 0 is bound in cell 2 alone, which no camera cell's id 51 lists.
    let cells = open_strip(3, 1);
    let relation = bake_relation(&[placed(&[], &[2])], &cells, &fluid(&[])).unwrap();
    let probes = [world(8.5, 9.5)];
    let id51 = residency(&[&[(0, 0)], &[(1, 0)], &[(1, 0)]]);

    let unpinned = FitScene::new(&relation, &probes, &id51, &cells, &[]).unwrap();
    assert_eq!(
        sets(&unpinned, ALL),
        [(vec![], vec![]), (vec![], vec![]), (vec![], vec![])]
    );

    let pinned = FitScene::new(&relation, &probes, &id51, &cells, &[2]).unwrap();
    assert_eq!(
        sets(&pinned, ALL),
        [(vec![], vec![0]), (vec![], vec![0]), (vec![], vec![0])]
    );
    // A pinned world-face probe still takes the distance test from each
    // camera cell: 0.5 m past cell 1's bounds, 4.5 m past cell 0's.
    let near = FitReach {
        reflection_distance: Some(1.0),
        ..ALL
    };
    assert_eq!(
        sets(&pinned, near),
        [(vec![], vec![]), (vec![], vec![0]), (vec![], vec![0])]
    );
}

#[test]
fn world_fit_keeps_only_probes_with_a_bound_face_within_the_reflection_distance() {
    // Five cells, every one in camera cell 0's list. Probe 0's face lies in
    // cell 2, 4 m past cell 0's bounds; probe 1 has one face in cell 4,
    // 12 m past, and another in cell 1, flush with cell 0.
    let cells = open_strip(5, 2);
    let relation = bake_relation(
        &[placed(&[], &[4]), placed(&[], &[8, 2])],
        &cells,
        &fluid(&[]),
    )
    .unwrap();
    let probes = [
        world(8.0, 9.0),
        FitProbe {
            binds_water: false,
            world_faces: vec![
                bounds([16.0, 0.0, 1.0], [17.0, 0.0, 2.0]),
                bounds([4.0, 0.0, 1.0], [5.0, 0.0, 2.0]),
            ],
        },
    ];
    let every: Vec<(u32, u32)> = (0..5).map(|cell| (cell, 0)).collect();
    let id51 = residency(&[&every, &[(1, 0)], &[(2, 0)], &[(3, 0)], &[(4, 0)]]);
    let scene = FitScene::new(&relation, &probes, &id51, &cells, &[]).unwrap();
    let camera_0 = |distance| {
        scene
            .fit_sets(FitReach {
                reflection_distance: distance,
                ..ALL
            })
            .remove(0)
            .world
    };

    assert_eq!(camera_0(None), [0, 1]);
    // Exactly at the distance is within it.
    assert_eq!(camera_0(Some(4.0)), [0, 1]);
    // Probe 0 past it; probe 1 kept by its near face.
    assert_eq!(camera_0(Some(3.9)), [1]);
}

#[test]
fn a_mixed_probe_counts_in_both_classes() {
    let cells = open_strip(2, 1);
    let relation = bake_relation(
        &[placed(&[0], &[1]), placed(&[0], &[]), placed(&[], &[1])],
        &cells,
        &fluid(&[(1.0, 2.0)]),
    )
    .unwrap();
    let probes = [
        FitProbe {
            binds_water: true,
            world_faces: vec![bounds([5.0, 0.0, 1.0], [6.0, 0.0, 2.0])],
        },
        water(),
        world(5.0, 6.0),
    ];
    let id51 = residency(&[&[(0, 0), (1, 0)], &[(1, 0)]]);
    let scene = FitScene::new(&relation, &probes, &id51, &cells, &[]).unwrap();

    assert_eq!(
        sets(&scene, ALL),
        [(vec![0, 1], vec![0, 2]), (vec![0], vec![0, 2])]
    );
}

#[test]
fn the_lead_bounds_which_id51_entries_count() {
    // Camera 0 reaches cell 1 at lead 0, cell 2 at 16 m and cell 3 at 32 m.
    let cells = open_strip(4, 1);
    let relation = bake_relation(
        &[placed(&[], &[1]), placed(&[], &[2]), placed(&[], &[3])],
        &cells,
        &fluid(&[]),
    )
    .unwrap();
    let probes = [world(4.0, 5.0), world(8.0, 9.0), world(12.0, 13.0)];
    let id51 = residency(&[
        &[(0, 0), (1, 0), (2, 16), (3, 32)],
        &[(1, 0)],
        &[(2, 0)],
        &[(3, 0)],
    ]);
    let scene = FitScene::new(&relation, &probes, &id51, &cells, &[]).unwrap();
    let camera_0 = |metres| {
        scene
            .fit_sets(FitReach {
                lead: FitReach::lead_from_metres(metres),
                reflection_distance: None,
            })
            .remove(0)
            .world
    };

    assert_eq!(camera_0(0), [0]);
    assert_eq!(camera_0(15), [0]);
    assert_eq!(camera_0(16), [0, 1]);
    assert_eq!(camera_0(32), [0, 1, 2]);
    assert_eq!(scene.fit_sets(ALL)[0].world, [0, 1, 2]);
}

#[test]
fn solid_and_exterior_cells_take_no_fit() {
    use super::super::test_fixtures::{Kind, strip};
    let cells = strip(&[Kind::Open, Kind::Solid, Kind::Open, Kind::Exterior], 1);
    let relation = bake_relation(&[], &cells, &fluid(&[])).unwrap();
    let id51 = residency(&[&[(0, 0)], &[], &[(2, 0)], &[]]);
    let scene = FitScene::new(&relation, &[], &id51, &cells, &[]).unwrap();
    assert_eq!(scene.camera_cells(), [0, 2]);
    let fits: Vec<u32> = scene.fit_sets(ALL).iter().map(|f| f.camera_cell).collect();
    assert_eq!(fits, [0, 2]);
}

#[test]
fn an_unusable_id51_refuses_the_fit() {
    let cells = open_strip(2, 1);
    let relation = bake_relation(&[], &cells, &fluid(&[])).unwrap();
    // A set table for three cells, and one with no camera set.
    for id51 in [
        residency(&[&[(0, 0)], &[(1, 0)], &[(2, 0)]]),
        residency(&[&[], &[]]),
    ] {
        assert!(FitScene::new(&relation, &[], &id51, &cells, &[]).is_err());
    }
}
