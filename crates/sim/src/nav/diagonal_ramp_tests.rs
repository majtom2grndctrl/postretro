// Ramps off the grid's axes, the bake's worst case: every two places they join
// have a route, and the row prints what they cost to bake and to route over.
// See: context/lib/testing_guide.md §Resource bounds
//
// Run the row release, single-threaded, nothing heavy beside it:
//   cargo test --release -p postretro-sim --lib diagonal_ramp_row -- --ignored --nocapture --test-threads=1

use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use postretro_foundation::SlopeParams;
use postretro_level_compiler::map_data::NavParams;
use postretro_level_compiler::navmesh_bake::bake_navmesh;
use postretro_level_format::navmesh::NavMeshSection;

use super::bake_contract_tests::geo_from_triangles;
use super::path::{NavScratch, find_path_gated_in};
use super::{NavGate, NavGraph, distance_xz};

/// Ramps along each side of the square of plots.
const SIDE: usize = 4;
const PLOT: f32 = 16.0;
const LEDGE: f32 = 3.0;
const ROUTES: usize = 2000;
const REPEATS: usize = 5;

/// One floor under `SIDE`² plots, each with a ramp of `deg` up to a ledge,
/// turned `heading` degrees off the grid and more with each plot.
fn plots(deg: f32, heading: f32) -> Vec<[Vec3; 3]> {
    let size = SIDE as f32 * PLOT;
    let mut triangles = Vec::new();
    let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| triangles.extend([[a, b, c], [a, c, d]]);
    let at = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    quad(at(0.0, 0.0), at(0.0, size), at(size, size), at(size, 0.0));
    let run = LEDGE / deg.to_radians().tan();
    for plot in 0..SIDE * SIDE {
        let turn = Quat::from_rotation_y((heading + 7.0 * plot as f32).to_radians());
        let centre = at(
            ((plot % SIDE) as f32 + 0.5) * PLOT,
            ((plot / SIDE) as f32 + 0.5) * PLOT,
        );
        let corner = |x: f32, y: f32, z: f32| centre + turn * Vec3::new(x - 0.5 * run, y, z);
        for (x, y) in [
            ([0.0, run], [0.0, LEDGE]),
            ([run, run + 3.0], [LEDGE, LEDGE]),
        ] {
            quad(
                corner(x[0], y[0], -2.0),
                corner(x[0], y[0], 2.0),
                corner(x[1], y[1], 2.0),
                corner(x[1], y[1], -2.0),
            );
        }
    }
    triangles
}

/// Deterministic LCG in [0, 1).
fn next(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 40) as f32) / ((1u64 << 24) as f32)
}

fn bake(deg: f32, heading: f32) -> NavMeshSection {
    let corners: Vec<[[f32; 3]; 3]> = plots(deg, heading)
        .iter()
        .map(|triangle| triangle.map(|corner| corner.to_array()))
        .collect();
    let params = NavParams {
        agent_radius: 0.35,
        agent_height: 1.8,
        step_height: 0.4,
        ..NavParams::default()
    };
    bake_navmesh(&geo_from_triangles(&corners), &params).expect("the plots must bake")
}

/// A place an agent stands, in a region drawn at random, so most are on ramps.
fn draw_place(graph: &NavGraph, state: &mut u64) -> Vec3 {
    let region = &graph.regions()[(next(state) * graph.regions().len() as f32) as usize];
    let middle = |axis: usize| 0.5 * (region.world_min_xz[axis] + region.world_max_xz[axis]);
    let y = 0.5 * (region.floor_y_min + region.floor_y_max) + 0.92;
    Vec3::new(middle(0), y, middle(1))
}

/// Whether the mesh has ground within a hand's breadth of `point`, across.
fn over_the_mesh(graph: &NavGraph, point: Vec3) -> bool {
    let reach = 0.05;
    [(0.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)]
        .iter()
        .any(|&(x, z)| {
            graph
                .region_at(point + Vec3::new(x, 0.0, z) * reach)
                .is_some()
        })
}

// Regression: walls of the floor below a ramp, a wall met head on and necks
// narrower than two clearances each left the route between joined places unfound.
#[test]
fn every_two_places_the_mesh_joins_have_a_route_over_it() {
    let climber = SlopeParams::default();
    for (deg, heading) in [(30.0, 0.0), (44.0, 20.0), (60.0, 20.0), (68.0, 20.0)] {
        let graph = NavGraph::from_section(&bake(deg, heading));
        let mut scratch = NavScratch::new();
        let mut state = 9;
        for _ in 0..300 {
            let (from, to) = (
                draw_place(&graph, &mut state),
                draw_place(&graph, &mut state),
            );
            let ends = [from, to].map(|place| graph.region_at(place).expect("drawn on a region"));
            assert!(
                graph.may_connect(&climber, ends[0], ends[1]),
                "{deg} degrees: the mesh cuts {from} from {to}"
            );
            let route = find_path_gated_in(&mut scratch, &graph, NavGate::OPEN, from, to)
                .unwrap_or_else(|| panic!("{deg} degrees: no route from {from} to {to}"));
            for leg in route.windows(2) {
                let parts = (distance_xz(leg[0], leg[1]) / 0.1).ceil().max(1.0) as usize;
                for part in 0..=parts {
                    let at = leg[0].lerp(leg[1], part as f32 / parts as f32);
                    assert!(
                        over_the_mesh(&graph, at),
                        "{deg} degrees, {from} to {to}: off the mesh at {at}: {route:?}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "measurement: run release with --ignored --nocapture --test-threads=1"]
fn diagonal_ramp_row() {
    for (deg, heading) in [
        (30.0, 0.0),
        (30.0, 20.0),
        (44.0, 20.0),
        (60.0, 20.0),
        (69.0, 20.0),
    ] {
        let mut bakes: Vec<Duration> = Vec::new();
        let mut section = None;
        for _ in 0..REPEATS {
            let start = Instant::now();
            section = Some(bake(deg, heading));
            bakes.push(start.elapsed());
        }
        bakes.sort_unstable();
        let section = section.expect("the plots must bake");
        let graph = NavGraph::from_section(&section);

        let mut state = 42;
        let mut scratch = NavScratch::new();
        let mut times: Vec<Duration> = Vec::with_capacity(ROUTES);
        let mut found = 0;
        for _ in 0..ROUTES {
            let (from, to) = (
                draw_place(&graph, &mut state),
                draw_place(&graph, &mut state),
            );
            let start = Instant::now();
            found += usize::from(
                find_path_gated_in(&mut scratch, &graph, NavGate::OPEN, from, to).is_some(),
            );
            times.push(start.elapsed());
        }
        times.sort_unstable();
        let us = |at: f32| times[((times.len() - 1) as f32 * at) as usize].as_secs_f64() * 1e6;
        eprintln!(
            "[DiagonalRamps] {} ramps of {deg} degrees from heading {heading:>2} | {:>5} regions {:>5} portals | bake median {:>6.1} ms | {found}/{ROUTES} routes, p50 {:>6.1} p95 {:>6.1} worst {:>6.1} µs",
            SIDE * SIDE,
            graph.regions().len(),
            section.portals.len(),
            bakes[REPEATS / 2].as_secs_f64() * 1e3,
            us(0.5),
            us(0.95),
            us(1.0),
        );
    }
}
