// Routes by a character's own slopes: which ground they cross, up and down, and
// the way round they choose.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;
use postretro_foundation::{GroundRef, SlopeParams};

use super::path::NavPath;
use super::slope_course::{DETOUR_Z, HEIGHT, LEDGE, SlopeCourse, lame, slopes};
use super::{NavGate, NavGraph, NavScratch, NavStart, find_path_from, find_path_from_in};

const HEADINGS_DEG: [f32; 4] = [0.0, 27.0, 90.0, 211.0];

fn stands(position: Vec3, slopes: &SlopeParams) -> NavStart<'_> {
    NavStart {
        position,
        ground: GroundRef::World,
        height: HEIGHT,
        slopes,
        on_unclimbable: false,
    }
}

/// A body on a face it gains nothing up.
fn stuck(position: Vec3, slopes: &SlopeParams) -> NavStart<'_> {
    NavStart {
        on_unclimbable: true,
        ..stands(position, slopes)
    }
}

fn route(graph: &NavGraph, slopes: &SlopeParams, start: Vec3, goal: Vec3) -> Option<NavPath> {
    route_from(graph, stands(start, slopes), goal)
}

fn route_from(graph: &NavGraph, from: NavStart<'_>, goal: Vec3) -> Option<NavPath> {
    let route = find_path_from(graph, NavGate::OPEN, from, goal);
    let fresh = super::path::find_path_from_fresh(graph, NavGate::OPEN, from, goal);
    assert_eq!(route, fresh, "scratch and reference searches agree");
    route
}

/// On the floor before a ramp, and on the ledge above it.
fn ends(course: &SlopeCourse) -> (Vec3, Vec3) {
    (
        course.rest([-4.0, 0.0, 0.0], 0.0),
        course.rest([8.0, LEDGE, 0.0], 0.0),
    )
}

/// The farthest a route strays toward the long way round.
fn aside(course: &SlopeCourse, route: &NavPath) -> f32 {
    route
        .iter()
        .map(|&point| course.local(point).z)
        .fold(f32::MIN, f32::max)
}

#[test]
fn a_ramp_is_a_route_only_for_a_character_who_climbs_it_up_or_down() {
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(60.0, heading);
        let graph = course.graph();
        let (floor, ledge) = ends(&course);
        for (label, slopes, climbs) in [
            ("default", SlopeParams::default(), true),
            (
                "full speed to exactly 60",
                slopes(60.0, &[(0.0, 1.0)]),
                true,
            ),
            ("full speed to 59", slopes(59.0, &[(0.0, 1.0)]), false),
            (
                "no speed at 60",
                slopes(50.0, &[(0.0, 1.0), (10.0, 0.0)]),
                false,
            ),
            (
                "slips at 60",
                slopes(50.0, &[(0.0, 1.0), (5.0, 0.0), (15.0, -0.2)]),
                false,
            ),
            ("climb angle 35", lame(), false),
        ] {
            for (way, from, to) in [("up", floor, ledge), ("down", ledge, floor)] {
                assert_eq!(
                    route(&graph, &slopes, from, to).is_some(),
                    climbs,
                    "{label}, {way}, heading {heading}"
                );
            }
        }
    }
}

// Weighed by time: the short ramp costs its plan length over the scale there.
#[test]
fn a_slow_climber_goes_round_by_the_gentle_ramp() {
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(60.0, heading).with_detour(60.0);
        let graph = course.graph();
        let (floor, ledge) = ends(&course);
        for (label, slopes, round) in [
            ("a scout", slopes(70.0, &[(0.0, 1.0)]), false),
            ("the default", SlopeParams::default(), false),
            (
                "a heavy",
                slopes(45.0, &[(0.0, 1.0), (5.0, 0.05), (20.0, 0.04)]),
                true,
            ),
            ("one that cannot climb it", lame(), true),
        ] {
            for (way, from, to) in [("up", floor, ledge), ("down", ledge, floor)] {
                let label = format!("{label}, {way}, heading {heading}");
                let found = route(&graph, &slopes, from, to).unwrap_or_else(|| panic!("{label}"));
                // Coming down is never slow, so only refused ground is avoided.
                let round = round && (way == "up" || label.starts_with("one"));
                assert_eq!(
                    aside(&course, &found) > DETOUR_Z,
                    round,
                    "{label}: {found:?}"
                );
                assert_eq!(found.steepest_deg() > 45.0, !round, "{label}");
            }
        }
    }
}

// The floor and the landing of a ramp nobody here climbs stay floor to its edge.
#[test]
fn a_poor_climber_walks_along_the_foot_and_the_lip_of_a_steep_ramp() {
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(60.0, heading);
        let graph = course.graph();
        let lip = LEDGE / 60.0_f32.to_radians().tan();
        for (x, y) in [(-0.2, 0.0), (lip + 0.2, LEDGE)] {
            let [from, to] = [-1.0, 1.0].map(|z| course.rest([x, y, z], 0.0));
            let along = route(&graph, &lame(), from, to)
                .unwrap_or_else(|| panic!("no way along x {x}, heading {heading}"));
            let length: f32 = along
                .windows(2)
                .map(|leg| super::distance_xz(leg[0], leg[1]))
                .sum();
            assert!(length < 2.0 + 0.6, "x {x}, heading {heading}: {length} m");
        }
    }
}

#[test]
fn a_steep_bevel_no_taller_than_a_step_blocks_no_route() {
    let rise = 0.35;
    let run = rise / 60.0_f32.to_radians().tan();
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::turned(heading)
            .floor([-8.0, 0.0], [-2.0, 2.0], 0.0)
            .ramp([0.0, run], [-2.0, 2.0], [0.0, rise])
            .floor([run, 8.0], [-2.0, 2.0], rise);
        let graph = course.graph();
        let from = course.rest([-4.0, 0.0, 0.0], 0.0);
        let to = course.rest([4.0, rise, 0.0], 0.0);
        assert!(route(&graph, &lame(), from, to).is_some(), "{heading}");
        assert!(route(&graph, &lame(), to, from).is_some(), "{heading}");
    }
}

// A body on ground it cannot climb has one way off: down.
#[test]
fn a_route_that_starts_on_refused_ground_only_comes_down_off_it() {
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    for (deg, slopes) in [(69.0, SlopeParams::default()), (60.0, flat_zero)] {
        for heading in HEADINGS_DEG {
            let label = format!("{deg} degrees, heading {heading}");
            let course = SlopeCourse::to_ledge(deg, heading);
            let graph = course.graph();
            let (floor, ledge) = ends(&course);
            let start = course.on_ramp(0.5 * LEDGE / deg.to_radians().tan(), 0.0, deg);
            let down = route_from(&graph, stuck(start, &slopes), floor)
                .unwrap_or_else(|| panic!("{label}"));
            assert_eq!(down.steepest_deg(), 0.0, "{label}: it climbs nothing");
            assert_eq!(
                route_from(&graph, stuck(start, &slopes), ledge),
                None,
                "{label}"
            );
            assert_eq!(route(&graph, &slopes, floor, start), None, "{label}");

            // With a gentle way round, it comes down and climbs that.
            let graph = course.with_detour(deg).graph();
            let round = route_from(&graph, stuck(start, &slopes), ledge)
                .unwrap_or_else(|| panic!("{label}"));
            assert!(
                aside(&SlopeCourse::turned(heading), &round) > DETOUR_Z,
                "{label}"
            );
        }
    }
}

// Regression: where a face too steep to climb runs straight into a gentle ramp,
// the ramp's first cell stands higher than the face's last, and read as uphill.
#[test]
fn a_body_in_a_dip_under_a_refused_face_leaves_by_the_gentle_side() {
    let (steep, gentle) = (60.0_f32, 20.0_f32);
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    let run = LEDGE / steep.to_radians().tan();
    let rise = 2.0;
    // The face's lowest cell has its centre this far short of the dip on a grid
    // the course lines up with.
    for short in [0.01, 0.03, 0.1, 0.2] {
        for heading in HEADINGS_DEG {
            let label = format!("{short}, heading {heading}");
            let dip = 5.625 + short;
            let far = dip + rise / gentle.to_radians().tan();
            let course = SlopeCourse::turned(heading)
                .floor([0.0, dip - run], [-2.0, 2.0], LEDGE)
                .ramp([dip - run, dip], [-2.0, 2.0], [LEDGE, 0.0])
                .ramp([dip, far], [-2.0, 2.0], [0.0, rise])
                .floor([far, far + 4.0], [-2.0, 2.0], rise);
            let graph = course.graph();
            let on_face = course.rest([dip - 0.8, 0.8 * steep.to_radians().tan(), 0.0], steep);
            let beyond = course.rest([far + 2.0, rise, 0.0], 0.0);
            let ledge = course.rest([1.5, LEDGE, 0.0], 0.0);
            let from = stuck(on_face, &flat_zero);
            assert!(route_from(&graph, from, beyond).is_some(), "{label}");
            assert_eq!(route_from(&graph, from, ledge), None, "{label}");
        }
    }
}

// The way over a face's top edge is still up, however gentle the ground there,
// and however little higher the cell beside it stands on a ramp off the grid.
#[test]
fn a_body_on_a_refused_face_has_no_way_up_onto_a_gentler_ramp() {
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    let faces = [
        (60.0_f32, 20.0_f32, &flat_zero),
        (60.0, 45.0, &flat_zero),
        (69.0, 50.0, &SlopeParams::default()),
    ];
    for (steep, gentle, slopes) in faces {
        for lip in [1.0_f32, 1.05, 1.125, 1.2] {
            for heading in [0.0, 5.0, 10.0, 27.0, 45.0] {
                let height = lip * steep.to_radians().tan();
                let top = height + 4.0 * gentle.to_radians().tan();
                let course = SlopeCourse::turned(heading)
                    .floor([-8.0, 0.0], [-2.0, 2.0], 0.0)
                    .ramp([0.0, lip], [-2.0, 2.0], [0.0, height])
                    .ramp([lip, lip + 4.0], [-2.0, 2.0], [height, top])
                    .floor([lip + 4.0, lip + 8.0], [-2.0, 2.0], top);
                let graph = course.graph();
                let above = course.rest([lip + 6.0, top, 0.0], 0.0);
                for along in [0.5 * lip, lip - 0.15] {
                    let from = stuck(course.on_ramp(along, 0.0, steep), slopes);
                    assert_eq!(
                        route_from(&graph, from, above),
                        None,
                        "{steep} into {gentle} degrees, lip at {lip}, heading {heading}, from {along}"
                    );
                }
            }
        }
    }
}

// Regression: over a drop the bake keeps only the row of cells under the lip, so
// none lower stands beside it, as at the bottom of a dip.
#[test]
fn a_body_on_a_steep_eave_has_no_way_up_onto_the_roof() {
    let flat_zero = slopes(50.0, &[(0.0, 1.0), (2.0, 0.0), (18.0, 0.0), (20.0, -0.1)]);
    for (deg, slopes) in [(60.0_f32, &flat_zero), (69.0, &SlopeParams::default())] {
        let mut kept = 0;
        for run in [0.9_f32, 1.0, 1.1, 1.3] {
            for heading in HEADINGS_DEG {
                let label = format!("{deg} degrees, {run} m deep, heading {heading}");
                let slope = deg.to_radians().tan();
                let roof = 5.0 + run * slope;
                let course = SlopeCourse::turned(heading)
                    .floor([-8.0, 0.0], [-2.0, 2.0], 0.0)
                    .ramp([0.0, run], [-2.0, 2.0], [5.0, roof])
                    .floor([run, run + 6.0], [-2.0, 2.0], roof);
                let graph = course.graph();
                let on_eave = course.rest([run - 0.1, roof - 0.1 * slope, 0.0], deg);
                let above = course.rest([run + 4.0, roof, 0.0], 0.0);
                let from = stuck(on_eave, slopes);
                // Where the bake keeps none of the eave, the roof is its ground.
                if !graph.refuses(slopes, graph.region_stood_on(from).unwrap()) {
                    continue;
                }
                kept += 1;
                assert_eq!(route_from(&graph, from, above), None, "{label}");
            }
        }
        assert!(kept > HEADINGS_DEG.len(), "{deg} degrees: only {kept} kept");
    }
}

// Regression: the route ended at the target itself, up the face, and the walker
// leaned on the foot for good.
#[test]
fn a_route_to_a_target_low_on_a_refused_face_ends_at_its_foot() {
    let gentle = slopes(30.0, &[(0.0, 1.0)]);
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(45.0, heading);
        let graph = course.graph();
        let (floor, _) = ends(&course);
        let target = course.on_ramp(0.5, 0.0, 45.0);
        let found = route(&graph, &gentle, floor, target)
            .unwrap_or_else(|| panic!("no way to the foot, heading {heading}"));
        let end = course.local(*found.last().unwrap());
        // A cell with its centre on the floor may reach this far up the ramp.
        assert!(end.x < 0.2, "heading {heading}: ends at {end}");
        assert!(end.x > -1.0, "heading {heading}: ends at {end}");
        assert!(end.y < 1.5, "heading {heading}: ends at {end}");
    }
    // One that climbs the ramp walks to the target itself.
    let course = SlopeCourse::to_ledge(45.0, 0.0);
    let (floor, _) = ends(&course);
    let target = course.on_ramp(0.5, 0.0, 45.0);
    let found = route(&course.graph(), &SlopeParams::default(), floor, target).unwrap();
    assert_eq!(found.last(), Some(&target));
}

// Regression: a ramp built at the angle the default slopes stand still at read
// a hair gentler, and routes led up it at a thousandth of a run.
#[test]
fn a_ramp_within_rounding_of_standing_still_is_no_route() {
    let deg = 216.0_f32.atan2(83.0).to_degrees();
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(deg, heading);
        let graph = course.graph();
        let (floor, ledge) = ends(&course);
        let default = SlopeParams::default();
        assert_eq!(route(&graph, &default, floor, ledge), None, "{heading}");
    }
}

// A cell at the edge of a ramp counts whole as ramp or as level, so a body a
// hand's breadth from the edge plans by what it stands on, not by the cell.
#[test]
fn a_body_at_the_edge_of_a_refused_ramp_plans_from_the_side_it_stands_on() {
    let deg = 69.0_f32;
    let slopes = SlopeParams::default();
    let lip = LEDGE / deg.to_radians().tan();
    for heading in HEADINGS_DEG {
        let course = SlopeCourse::to_ledge(deg, heading);
        let graph = course.graph();
        let (floor, ledge) = ends(&course);
        for gap in [0.02, 0.1, 0.2] {
            let label = format!("{gap} m from the edge, heading {heading}");
            let above = course.rest([lip + gap, LEDGE, 0.0], 0.0);
            let below = course.rest([-gap, 0.0, 0.0], 0.0);
            let near_top = course.on_ramp(lip - gap, 0.0, deg);
            assert!(route(&graph, &slopes, above, ledge).is_some(), "{label}");
            assert_eq!(route(&graph, &slopes, above, floor), None, "{label}");
            assert!(route(&graph, &slopes, below, floor).is_some(), "{label}");
            assert_eq!(route(&graph, &slopes, below, ledge), None, "{label}");
            // Chased to the edge, a target is still where a route ends.
            assert!(route(&graph, &slopes, ledge, above).is_some(), "{label}");
            assert!(route(&graph, &slopes, floor, below).is_some(), "{label}");

            let on_face = stuck(near_top, &slopes);
            assert!(route_from(&graph, on_face, floor).is_some(), "{label}");
            assert_eq!(route_from(&graph, on_face, ledge), None, "{label}");
        }
    }
}

// A navmesh baked before steepness was recorded reads as level all over.
#[test]
fn a_map_baked_before_slopes_were_recorded_routes_as_before() {
    let course = SlopeCourse::to_ledge(45.0, 27.0);
    let recorded = course.section();
    let mut before = recorded.clone();
    for region in &mut before.regions {
        region.slope_deg = 0.0;
    }
    let (floor, ledge) = ends(&course);
    let gentle = slopes(30.0, &[(0.0, 1.0)]);
    assert_eq!(
        route(&NavGraph::from_section(&recorded), &gentle, floor, ledge),
        None
    );
    let before = NavGraph::from_section(&before);
    let old = route(&before, &gentle, floor, ledge);
    assert!(old.is_some());
    assert_eq!(old, route(&before, &SlopeParams::default(), floor, ledge));
}

#[test]
fn connectivity_without_a_route_follows_the_same_slopes() {
    let course = SlopeCourse::to_ledge(60.0, 0.0);
    let graph = course.graph();
    let (floor, ledge) = ends(&course);
    let on_face = course.on_ramp(0.8, 0.0, 60.0);
    for (slopes, climbs) in [(SlopeParams::default(), true), (lame(), false)] {
        for (from, to, reaches) in [(floor, ledge, climbs), (ledge, floor, climbs)] {
            let connected =
                graph.endpoints_are_topologically_connected(NavGate::OPEN, &slopes, from, to);
            assert_eq!(connected, reaches, "climbs {climbs}: {from} to {to}");
            assert_eq!(graph.slopes_allow(stands(from, &slopes), to), reaches);
        }
        let on_it = if climbs { stands } else { stuck }(on_face, &slopes);
        assert!(graph.slopes_allow(on_it, floor));
        assert_eq!(graph.slopes_allow(on_it, ledge), climbs);
        assert_eq!(graph.holds(&slopes, on_face), climbs);
        assert!(graph.holds(&slopes, ledge));
    }
}

// Characters with different slopes share one scratch; none sees another's search.
#[test]
fn one_scratch_serves_characters_with_different_slopes_in_turn() {
    let course = SlopeCourse::to_ledge(60.0, 0.0).with_detour(60.0);
    let graph = course.graph();
    let (floor, ledge) = ends(&course);
    let mut scratch = NavScratch::new();
    let (default, lame) = (SlopeParams::default(), lame());
    for slopes in [&default, &lame, &default, &lame] {
        let from = stands(floor, slopes);
        assert_eq!(
            find_path_from_in(&mut scratch, &graph, NavGate::OPEN, from, ledge),
            route(&graph, slopes, floor, ledge)
        );
    }
}
