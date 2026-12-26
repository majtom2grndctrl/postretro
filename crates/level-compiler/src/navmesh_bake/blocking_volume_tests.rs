// Blocking volumes in the navmesh bake: what they close, what they leave open,
// lift links and the stage key.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
use postretro_level_format::navmesh::NavMeshSection;

use super::mover_tests::{self, GEOMETRY, keyed, lift_map, params, reaches, region_at};
use super::stage::stage_key;
use super::tests::{ceiling_quad, floor_quad, geo_from_triangles};
use super::{bake_navmesh, bake_navmesh_with_movers, bake_or_load_navmesh};
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::map_data::{BrushPlane, BrushVolume, NavParams};

/// One map unit in metres, the thinnest wall a mapper draws.
const UNIT: f32 = 0.0254;

type Quad = [[[f32; 3]; 3]; 2];

fn volume(blocks: BlockedBodies, brushes: Vec<EnvironmentBrush>) -> BlockingVolumeRecord {
    BlockingVolumeRecord { blocks, brushes }
}

fn npcs(brush: EnvironmentBrush) -> BlockingVolumeRecord {
    volume(BlockedBodies::NPCS, vec![brush])
}

/// A brush from outward planes, with loose bounds given.
fn brush(planes: &[(Vec3, f32)], min: Vec3, max: Vec3) -> EnvironmentBrush {
    EnvironmentBrush {
        aabb_min: min.to_array(),
        aabb_max: max.to_array(),
        planes: planes
            .iter()
            .map(|&(normal, distance)| EnvironmentPlane {
                normal: normal.to_array(),
                distance,
            })
            .collect(),
    }
}

fn box_brush(min: [f32; 3], max: [f32; 3]) -> EnvironmentBrush {
    let (min, max) = (Vec3::from(min), Vec3::from(max));
    let planes = [
        (Vec3::X, max.x),
        (Vec3::NEG_X, -min.x),
        (Vec3::Y, max.y),
        (Vec3::NEG_Y, -min.y),
        (Vec3::Z, max.z),
        (Vec3::NEG_Z, -min.z),
    ];
    brush(&planes, min, max)
}

/// A see-through brush. Its faces are left out of the drawn geometry, so only
/// its hull answers.
fn pane(min: [f32; 3], max: [f32; 3]) -> BrushVolume {
    mover_tests::box_brush(Vec3::from(min).as_dvec3(), Vec3::from(max).as_dvec3())
}

/// An upright wall `thick` through, centred on the line from `from` to `to` in
/// x and z, over `heights`.
fn wall(from: [f32; 2], to: [f32; 2], thick: f32, heights: [f32; 2]) -> EnvironmentBrush {
    let (from, to) = (
        Vec3::new(from[0], 0.0, from[1]),
        Vec3::new(to[0], 0.0, to[1]),
    );
    let along = (to - from).normalize();
    let aside = Vec3::new(-along.z, 0.0, along.x);
    let half = thick * 0.5;
    let planes = [
        (along, along.dot(to)),
        (-along, -along.dot(from)),
        (aside, aside.dot(from) + half),
        (-aside, half - aside.dot(from)),
        (Vec3::Y, heights[1]),
        (Vec3::NEG_Y, -heights[0]),
    ];
    let margin = Vec3::new(half, 0.0, half);
    let low = Vec3::Y * heights[0];
    let high = Vec3::Y * heights[1];
    brush(
        &planes,
        from.min(to) - margin + low,
        from.max(to) + margin + high,
    )
}

fn bake(geo: &GeometryResult, volumes: &[BlockingVolumeRecord]) -> NavMeshSection {
    bake_navmesh_with_movers(geo, &params(), &[], volumes, &[]).expect("fixture must bake")
}

fn geometry(quads: &[Quad]) -> GeometryResult {
    geo_from_triangles(&quads.concat())
}

/// A 10 x 3 m corridor along X.
fn corridor() -> GeometryResult {
    geometry(&[floor_quad(0.0, 0.0, 10.0, 3.0, 0.0)])
}

/// Whether a route runs the length of the corridor, whose far end is at `floor`.
fn passes(section: &NavMeshSection, floor: f32) -> bool {
    let from = region_at(section, 1.1, 1.6, 0.0);
    let to = region_at(section, 8.9, 1.6, floor);
    reaches(section, from, to, &[])
}

/// Where a wall can stand against the 0.25 m grid: on a column centre, on a
/// column edge, and between them.
const PLACES: [f32; 5] = [5.0, 5.03, 5.0625, 5.125, 5.21];

#[test]
fn a_wall_one_unit_thick_closes_the_corridor_wherever_it_stands_on_the_grid() {
    let geo = corridor();
    assert!(passes(&bake(&geo, &[]), 0.0));
    for x in PLACES {
        // Across the grid, a slight skew, a diagonal, and a steep one.
        for lean in [0.0, 0.1, 1.0, 3.0, -3.0, -4.7] {
            let across = wall([x - lean, -0.5], [x + lean, 3.5], UNIT, [0.0, 3.0]);
            assert!(
                !passes(&bake(&geo, &[npcs(across)]), 0.0),
                "at {x}, leaning {lean}"
            );
        }
    }
}

#[test]
fn a_pane_and_a_volume_that_meet_leave_no_way_between_them() {
    // Wide enough for the body to pass either half on its own.
    let geo = geometry(&[floor_quad(0.0, 0.0, 10.0, 6.0, 0.0)]);
    for x in PLACES {
        for z in [3.0, 3.03, 3.125] {
            // Half the floor each, one unit thick.
            let half = |z: [f32; 2]| ([x, 0.0, z[0]], [x + UNIT, 3.0, z[1]]);
            let (min, max) = half([-0.5, z]);
            let pane = pane(min, max);
            let (min, max) = half([z, 6.5]);
            let volume = [npcs(box_brush(min, max))];
            let passes = |volumes: &[BlockingVolumeRecord], panes: &[&BrushVolume]| {
                let section = bake_navmesh_with_movers(&geo, &params(), &[], volumes, panes);
                passes(&section.expect("fixture must bake"), 0.0)
            };
            assert!(passes(&volume, &[]), "at {x}, {z}: round the volume");
            assert!(passes(&[], &[&pane]), "at {x}, {z}: round the pane");
            assert!(!passes(&volume, &[&pane]), "at {x}, {z}: between them");
        }
    }
}

#[test]
fn two_volumes_that_meet_leave_no_way_between_them() {
    let geo = corridor();
    for x in PLACES {
        // Meeting end to end, on a row of column centres, an edge, and between.
        for z in [1.5, 1.55, 1.625] {
            let pieces = [
                npcs(box_brush([x, 0.0, -1.0], [x + 0.6, 3.0, z])),
                npcs(box_brush([x, 0.0, z], [x + 0.6, 3.0, 4.0])),
            ];
            assert!(!passes(&bake(&geo, &pieces), 0.0), "at {x}, {z}");
        }
        // Meeting on a slanted seam, both in one volume.
        let halves = [1.0_f32, -1.0].map(|side| {
            let seam = Vec3::new(1.0, 0.0, 1.0).normalize() * side;
            let through = seam.dot(Vec3::new(x, 0.0, 1.625));
            let mut half = box_brush([x - 0.3, 0.0, -1.0], [x + 0.3, 3.0, 4.0]);
            half.planes.push(EnvironmentPlane {
                normal: seam.to_array(),
                distance: through,
            });
            half
        });
        let whole = volume(BlockedBodies::EVERYONE, halves.to_vec());
        assert!(!passes(&bake(&geo, &[whole]), 0.0), "slanted seam at {x}");
    }
}

/// The two sides of a doorway from `z` to `z + 2` in a wall across the corridor.
fn doorway(z: f32, thick: f32) -> [([f32; 3], [f32; 3]); 2] {
    [
        ([5.0, 0.0, 0.0], [5.0 + thick, 3.0, z]),
        ([5.0, 0.0, z + 2.0], [5.0 + thick, 3.0, 3.0]),
    ]
}

/// The corridor's floor with the footprint of each box cut out, which is what a
/// drawn wall leaves of it.
fn corridor_cut_by(boxes: &[([f32; 3], [f32; 3])]) -> GeometryResult {
    let (x0, x1) = (boxes[0].0[0], boxes[0].1[0]);
    let mut quads = vec![
        floor_quad(0.0, 0.0, x0, 3.0, 0.0),
        floor_quad(x1, 0.0, 10.0, 3.0, 0.0),
    ];
    let mut from = 0.0;
    for (min, max) in boxes {
        if min[2] > from {
            quads.push(floor_quad(x0, from, x1, min[2], 0.0));
        }
        from = max[2];
    }
    if from < 3.0 {
        quads.push(floor_quad(x0, from, x1, 3.0, 0.0));
    }
    geometry(&quads)
}

#[test]
fn a_volume_at_least_a_column_thick_bakes_as_the_same_wall_drawn() {
    let geo = corridor();
    for thick in [0.25, 0.3, 1.0] {
        for z in [0.4, 0.5, 0.55, 0.625, 0.7] {
            let sides = doorway(z, thick);
            let volumes = sides.map(|(min, max)| npcs(box_brush(min, max)));
            assert_eq!(
                bake(&geo, &volumes),
                bake(&corridor_cut_by(&sides), &[]),
                "doorway at {z}, {thick} thick"
            );
        }
    }
}

#[test]
fn a_route_goes_round_a_volume_and_through_a_doorway_between_two() {
    let geo = corridor();
    for z in [0.4, 0.5, 0.55, 0.625, 0.7] {
        for thick in [UNIT, 0.1, 0.3] {
            let volumes = doorway(z, thick).map(|(min, max)| npcs(box_brush(min, max)));
            assert!(
                passes(&bake(&geo, &volumes), 0.0),
                "doorway at {z}, {thick} thick"
            );
        }
    }

    let pillar = bake(&geo, &[npcs(box_brush([5.0, 0.0, -1.0], [6.0, 3.0, 1.0]))]);
    assert!(passes(&pillar, 0.0));
    let radius = params().agent_radius;
    for region in &pillar.regions {
        let cell = pillar.cell_size;
        let (x0, x1) = (region.x0 as f32 * cell, region.x1 as f32 * cell);
        let clear = x1 <= 5.0 - radius || x0 >= 6.0 + radius;
        assert!(
            clear || region.z0 as f32 * cell >= 1.0 + radius,
            "a region reaches within a body's radius of the pillar: {region:?}"
        );
    }
}

// Regression: a thin stub butted against the corridor's edge crossed one link
// with no floor past it, or only another volume's, read as a solid's corner, and
// cut nothing.
#[test]
fn thin_stubs_from_both_edges_close_a_gap_too_narrow_for_the_body() {
    let params = NavParams {
        agent_radius: 0.3,
        ..params()
    };
    // The floor ends at the corridor's edges, or runs on under a volume there.
    let ends = (geometry(&[floor_quad(0.0, 0.0, 10.0, 1.25, 0.0)]), vec![]);
    let runs_on = (
        geometry(&[floor_quad(0.0, -0.5, 10.0, 1.75, 0.0)]),
        vec![
            ([0.0, 0.0, -1.0], [10.0, 3.0, 0.0]),
            ([0.0, 0.0, 1.25], [10.0, 3.0, 2.0]),
        ],
    );
    for (geo, sides) in [ends, runs_on] {
        let passes = |thick: f32, reach: f32| {
            let stubs = [
                ([5.0, 0.0, 0.0], [5.0 + thick, 3.0, reach]),
                ([5.0, 0.0, 1.25 - reach], [5.0 + thick, 3.0, 1.25]),
            ];
            let volumes: Vec<_> = stubs
                .iter()
                .chain(&sides)
                .map(|&(min, max)| npcs(box_brush(min, max)))
                .collect();
            let section = bake_navmesh_with_movers(&geo, &params, &[], &volumes, &[])
                .expect("fixture must bake");
            let from = region_at(&section, 1.1, 0.6, 0.0);
            let to = region_at(&section, 8.9, 0.6, 0.0);
            reaches(&section, from, to, &[])
        };
        let edges = sides.len();
        for thick in [UNIT, 0.1, 0.3] {
            assert!(
                !passes(thick, 0.37),
                "a 0.51 m gap, {thick} thick, {edges} edge volumes"
            );
        }
        assert!(passes(UNIT, 0.05), "a 1.15 m gap, {edges} edge volumes");
    }
}

#[test]
fn only_a_volume_a_body_cannot_walk_under_closes_the_way() {
    let geo = corridor();
    let open = bake(&geo, &[]);
    let height = params().agent_height;
    let hung = |bottom: f32, thick: f32| {
        let beam = box_brush([5.0, bottom, -1.0], [5.0 + thick, bottom + 1.0, 4.0]);
        bake(&geo, &[npcs(beam)])
    };
    for thick in [UNIT, 1.0] {
        assert!(!passes(&hung(height - 0.05, thick), 0.0), "{thick}");
        assert_eq!(hung(height, thick), open, "flush with its head, {thick}");
        assert_eq!(hung(height + 0.05, thick), open, "{thick}");
    }
}

#[test]
fn a_volumes_own_top_carries_no_route_however_low_and_one_flush_with_the_floor_is_not_there() {
    let geo = corridor();
    let open = bake(&geo, &[]);
    for top in [0.001, 0.02, 0.3, 0.5, 1.0] {
        for thick in [UNIT, 1.5] {
            let kerb = box_brush([5.0, 0.0, -1.0], [5.0 + thick, top, 4.0]);
            let section = bake(&geo, &[npcs(kerb)]);
            assert!(!passes(&section, 0.0), "{top} high, {thick} thick");
            assert!(section.regions.iter().all(|r| r.floor_y_max == 0.0));
        }
    }
    let sunk = box_brush([5.0, -1.0, -1.0], [6.5, 0.0, 4.0]);
    assert_eq!(bake(&geo, &[npcs(sunk)]), open);
}

#[test]
fn drawn_floors_above_a_volume_keep_the_routes_they_have_without_it() {
    let ground = floor_quad(0.0, 0.0, 10.0, 3.0, 0.0);
    let slab = |top: f32, thick: f32| {
        [
            floor_quad(0.0, 0.0, 10.0, 3.0, top),
            ceiling_quad(0.0, 0.0, 10.0, 3.0, top - thick),
        ]
    };

    // A walkway over a barrier that closes the ground.
    let walkway = geometry(&[&[ground][..], &slab(3.0, 0.2)[..]].concat());
    let barrier = npcs(box_brush([5.0, 0.0, -1.0], [5.5, 2.0, 4.0]));
    let section = bake(&walkway, &[barrier]);
    assert!(!passes(&section, 0.0));
    let above = |section: &NavMeshSection| {
        let mut above = section.regions.clone();
        above.retain(|region| region.floor_y_min > 1.0);
        above
    };
    assert_eq!(above(&section), above(&bake(&walkway, &[])));

    // A slab resting on a volume, at heights where the bake merges it with the
    // ground under it and where it does not.
    for (top, thick) in [(0.3, 0.05), (0.5, 0.1), (0.5, 0.3), (1.0, 0.1), (2.5, 0.2)] {
        let geo = geometry(&[&[ground][..], &slab(top, thick)[..]].concat());
        let under = npcs(box_brush([4.0, 0.0, -1.0], [6.0, top - thick, 4.0]));
        let (with, without) = (bake(&geo, &[under]), bake(&geo, &[]));
        let highest = |section: &NavMeshSection| {
            let mut floors = section.regions.clone();
            let top = floors.iter().map(|r| r.floor_y_max).fold(0.0, f32::max);
            floors.retain(|region| region.floor_y_max == top);
            floors
        };
        assert_eq!(
            highest(&with),
            highest(&without),
            "slab {thick} thick with its top at {top}"
        );
    }
}

/// The corridor with a riser of 0.4 m across it at `riser`.
fn stepped(riser: f32) -> GeometryResult {
    geometry(&[
        floor_quad(0.0, 0.0, riser, 3.0, 0.0),
        floor_quad(riser, 0.0, 10.0, 3.0, 0.4),
    ])
}

#[test]
fn a_volume_tucked_inside_a_drawn_step_blocks_nothing_and_one_at_its_foot_closes_it() {
    for riser in PLACES {
        let geo = stepped(riser);
        let open = bake(&geo, &[]);
        assert!(passes(&open, 0.4));

        let tucked = npcs(box_brush([riser, 0.0, -1.0], [10.0, 0.4, 4.0]));
        assert_eq!(bake(&geo, &[tucked]), open, "tucked, riser at {riser}");

        for height in [0.1, 0.39, 0.4, 2.0] {
            let foot = npcs(box_brush([riser - UNIT, 0.0, -1.0], [riser, height, 4.0]));
            assert!(
                !passes(&bake(&geo, &[foot]), 0.4),
                "{height} high at the foot, riser at {riser}"
            );
        }
        let lip = npcs(box_brush([riser, 0.4, -1.0], [riser + UNIT, 0.5, 4.0]));
        assert!(!passes(&bake(&geo, &[lip]), 0.4), "lip, riser at {riser}");
    }
}

#[test]
fn a_volume_that_fills_the_space_under_a_ramp_blocks_nothing() {
    // Rises 1 in 4 across the whole corridor.
    let ramp = [
        [[0.0, 0.0, 0.0], [10.0, 2.5, 3.0], [10.0, 2.5, 0.0]],
        [[0.0, 0.0, 0.0], [0.0, 0.0, 3.0], [10.0, 2.5, 3.0]],
    ];
    let geo = geometry(&[ramp]);
    let open = bake(&geo, &[]);

    let mut wedge = box_brush([0.0, 0.0, -1.0], [10.0, 2.5, 4.0]);
    wedge.planes.push(EnvironmentPlane {
        normal: Vec3::new(-1.0, 4.0, 0.0).normalize().to_array(),
        distance: 0.0,
    });
    assert_eq!(bake(&geo, &[npcs(wedge.clone())]), open);

    // The same wedge a hand's width higher closes it.
    wedge.planes.last_mut().unwrap().distance = 0.1;
    wedge.aabb_max[1] = 3.0;
    let raised = bake_navmesh_with_movers(&geo, &params(), &[], &[npcs(wedge)], &[]);
    assert!(
        raised.is_none_or(|section| section.regions.len() < open.regions.len() / 2),
        "nothing on the buried ramp is walkable"
    );
}

/// How high [`climb`] rises, and where its ramp starts.
const CLIMB_RISE: f32 = 6.0;
const CLIMB_FOOT: f32 = 4.0;

/// Where the ramp of [`climb`] ends.
fn climb_head(angle_deg: f32) -> f32 {
    CLIMB_FOOT + CLIMB_RISE / angle_deg.to_radians().tan()
}

/// A 3 m wide corridor along X: a floor, a ramp, and a landing at its head.
fn climb(angle_deg: f32) -> GeometryResult {
    let (foot, head) = (CLIMB_FOOT, climb_head(angle_deg));
    let ramp = [
        [
            [foot, 0.0, 0.0],
            [head, CLIMB_RISE, 3.0],
            [head, CLIMB_RISE, 0.0],
        ],
        [[foot, 0.0, 0.0], [foot, 0.0, 3.0], [head, CLIMB_RISE, 3.0]],
    ];
    geometry(&[
        floor_quad(0.0, 0.0, foot, 3.0, 0.0),
        ramp,
        floor_quad(head, 0.0, head + 4.0, 3.0, CLIMB_RISE),
    ])
}

const CLIMBS: [f32; 4] = [20.0, 50.0, 60.0, 69.0];

/// The climb at `angle_deg` with these hulls on it, and whether a route tops it.
fn climbs(
    angle_deg: f32,
    volumes: &[BlockingVolumeRecord],
    panes: &[&BrushVolume],
) -> (NavMeshSection, bool) {
    let section = bake_navmesh_with_movers(&climb(angle_deg), &params(), &[], volumes, panes)
        .expect("fixture must bake");
    let from = region_at(&section, 1.1, 1.6, 0.0);
    let to = region_at(&section, climb_head(angle_deg) + 2.0, 1.6, CLIMB_RISE);
    let tops = reaches(&section, from, to, &[]);
    (section, tops)
}

// A steep ramp climbs more than a step within one cell, so a hull on it lies
// between two spans no height test would join.
#[test]
fn a_wall_one_unit_thick_closes_a_ramp_wherever_it_stands() {
    for angle in CLIMBS {
        assert!(climbs(angle, &[], &[]).1, "{angle} degrees, open");
        let (foot, head) = (CLIMB_FOOT, climb_head(angle));
        for part in [0.0, 0.21, 0.5, 0.52, 0.77, 1.0] {
            let x = foot + (head - foot) * part;
            let across = [[x, -1.0, -0.5], [x + UNIT, 12.0, 3.5]];
            let volume = npcs(box_brush(across[0], across[1]));
            let pane = pane(across[0], across[1]);
            assert!(
                !climbs(angle, &[volume], &[]).1,
                "{angle} degrees, volume at {part}"
            );
            assert!(
                !climbs(angle, &[], &[&pane]).1,
                "{angle} degrees, pane at {part}"
            );
        }
    }
}

#[test]
fn a_hull_that_fills_a_ramp_or_leaves_a_doorway_on_it_cuts_no_route() {
    for angle in CLIMBS {
        let (foot, head) = (CLIMB_FOOT, climb_head(angle));
        let open = climbs(angle, &[], &[]).0;
        let (sin, cos) = angle.to_radians().sin_cos();
        let uphill = Vec3::new(-sin, cos, 0.0);

        let mut wedge = box_brush([foot, 0.0, -1.0], [head, CLIMB_RISE, 4.0]);
        wedge.planes.push(EnvironmentPlane {
            normal: uphill.to_array(),
            distance: uphill.dot(Vec3::X * foot),
        });
        let volume = climbs(angle, &[npcs(wedge)], &[]).0;
        assert_eq!(volume, open, "{angle} degrees, volume under the ramp");

        let mut glass = pane([foot, 0.0, -1.0], [head, CLIMB_RISE, 4.0]);
        glass.planes.push(BrushPlane {
            normal: uphill.as_dvec3(),
            distance: uphill.dot(Vec3::X * foot).into(),
        });
        let glass = climbs(angle, &[], &[&glass]).0;
        assert_eq!(glass, open, "{angle} degrees, a ramp of glass");

        let x = (foot + head) * 0.5;
        let doorway = [[-0.5, 0.5], [2.5, 3.5]]
            .map(|[z0, z1]| npcs(box_brush([x, -1.0, z0], [x + UNIT, 12.0, z1])));
        assert!(
            climbs(angle, &doorway, &[]).1,
            "{angle} degrees, through a doorway"
        );
    }
}

#[test]
fn a_players_volume_changes_no_byte_and_volume_order_changes_no_route() {
    let geo = corridor();
    let (one, other) = (
        wall([4.0, -0.5], [6.0, 3.5], UNIT, [0.0, 3.0]),
        box_brush([2.0, 0.0, 0.0], [2.5, 1.0, 1.0]),
    );
    let players = volume(BlockedBodies::PLAYERS, vec![one.clone(), other.clone()]);
    let open = bake_navmesh(&geo, &params()).expect("open corridor");
    assert_eq!(bake(&geo, &[players]).to_bytes(), open.to_bytes());

    let forward = bake(&geo, &[npcs(one.clone()), npcs(other.clone())]);
    assert_ne!(forward, open);
    let again = bake(&geo, &[npcs(one.clone()), npcs(other.clone())]);
    let backward = bake(&geo, &[npcs(other), npcs(one)]);
    assert_eq!(forward.to_bytes(), again.to_bytes());
    assert_eq!(forward.to_bytes(), backward.to_bytes());
}

#[test]
fn a_thin_volume_between_a_lift_and_its_landing_breaks_the_link() {
    let (geo, movers) = lift_map(&[]);
    let with = |volumes: &[BlockingVolumeRecord]| {
        bake_navmesh_with_movers(&geo, &params(), &movers, volumes, &[]).expect("fixture must bake")
    };
    let open = with(&[]);
    assert_eq!(open.links.len(), 2);

    // Past the last column centre, so the grid cannot see it: only the link can.
    // Full height, one a body could step over, and one at chest height.
    for heights in [[0.0, 3.0], [0.0, 0.2], [1.0, 1.1]] {
        let between = |blocks| {
            let slab = box_brush([3.92, heights[0], -1.0], [3.92 + UNIT, heights[1], 5.0]);
            volume(blocks, vec![slab])
        };
        let section = with(&[between(BlockedBodies::NPCS)]);
        assert_eq!(section.regions, open.regions, "{heights:?}");
        assert_eq!(section.links.len(), 1, "{heights:?}");
        assert_eq!(section.links[0].waypoint, 1, "only that dock loses it");

        assert_eq!(with(&[between(BlockedBodies::PLAYERS)]), open);
    }

    // One flush under both the deck and the landing is under the floor.
    let under = npcs(box_brush([3.0, -1.0, -1.0], [4.5, 0.0, 5.0]));
    assert_eq!(with(&[under]), open);
}

#[test]
fn each_edit_to_a_volume_that_stops_npcs_misses_the_stage_and_equals_a_cold_bake() {
    let geo = corridor();
    let params = params();
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let key = |volumes: &[BlockingVolumeRecord]| {
        stage_key(&GEOMETRY, &params, &[], volumes, &[]).as_filename()
    };
    let near = || box_brush([5.0, 0.0, -1.0], [5.5, 3.0, 2.0]);
    let moved = || box_brush([6.0, 0.0, -1.0], [6.5, 3.0, 2.0]);

    let edits = [
        ("added", vec![npcs(near())]),
        ("moved", vec![npcs(moved())]),
        (
            "second brush",
            vec![volume(BlockedBodies::NPCS, vec![near(), moved()])],
        ),
    ];
    let mut keys = vec![key(&[])];
    for (edit, volumes) in &edits {
        assert!(!keys.contains(&key(volumes)), "{edit} must miss the stage");
        keys.push(key(volumes));
        let cold = bake_navmesh_with_movers(&geo, &params, &[], volumes, &[]);
        for (pass, served) in [("miss", false), ("hit", true)] {
            let warm = bake_or_load_navmesh(&geo, &params, &[], volumes, &[], Some(keyed(&cache)));
            assert_eq!(warm, (cold.clone(), served), "{edit}, warm {pass}");
        }
    }

    // What stops NPCs is the same with `players` added; without `npcs` it is not
    // there at all.
    assert_eq!(
        key(&[volume(BlockedBodies::EVERYONE, vec![near()])]),
        key(&[npcs(near())])
    );
    assert_eq!(
        key(&[volume(BlockedBodies::PLAYERS, vec![near()])]),
        key(&[])
    );
}
