// Routes round the corners of baked, eroded floors, level and sloped, on any
// heading: every pair of points the mesh joins has one.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;

use super::find_path;
use super::slope_course::{LEDGE, RADIUS, SlopeCourse};

/// How much longer a route may be than one by the bare corners. The bake erodes
/// each of the two corners by up to three cells and the path keeps a further
/// radius off the eroded edge; off the grid's axes the search also strings its
/// regions together less than straight.
const ERODED: f32 = 5.0;

/// Two rooms joined by a corridor 4 m wide and 5.2 m long, climbing to `rise`.
fn corridor(rise: f32, heading: f32) -> SlopeCourse {
    SlopeCourse::turned(heading)
        .floor([-8.0, 0.0], [-2.0, 14.0], 0.0)
        .ramp([0.0, 5.2], [10.0, 14.0], [0.0, rise])
        .floor([5.2, 13.0], [-2.0, 14.0], rise)
}

#[test]
fn a_route_rounds_the_corners_into_a_corridor_or_onto_a_ramp() {
    for rise in [0.0, LEDGE] {
        for heading in [0.0, 27.0, 45.0, 90.0, 211.0] {
            let course = corridor(rise, heading);
            let graph = course.graph();
            let west = [[-4.0, 0.0], [-4.0, 12.0], [-1.0, 12.0], [-1.0, 6.0]];
            let east = [[6.5, 12.0], [6.5, 6.0], [8.0, 0.0]];
            for a in west {
                for b in east {
                    for (from, to) in [(a, b), (b, a)] {
                        let at = |[x, z]: [f32; 2]| {
                            let y = if x < 0.0 { 0.0 } else { rise };
                            course.rest([x, y, z], 0.0)
                        };
                        let label = format!("rise {rise}, heading {heading}, {from:?} to {to:?}");
                        let route = find_path(&graph, at(from), at(to))
                            .unwrap_or_else(|| panic!("no route: {label}"));
                        let walked: Vec<Vec3> =
                            route.iter().map(|&point| course.local(point)).collect();
                        assert_keeps_to_the_floor(&walked, &label);

                        let length: f32 = flat_length(&walked);
                        let ideal = by_the_corners(a, b);
                        assert!(
                            length < ideal + ERODED,
                            "{label}: {length} m, {ideal} m by the bare corners: {walked:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Walking distance round the corridor's bare corners.
fn by_the_corners([x0, z0]: [f32; 2], [x1, z1]: [f32; 2]) -> f32 {
    let corridor_z = 10.0;
    let mut points = vec![Vec3::new(x0, 0.0, z0)];
    if z0 < corridor_z {
        points.push(Vec3::new(0.0, 0.0, corridor_z));
    }
    if z1 < corridor_z {
        points.push(Vec3::new(5.2, 0.0, corridor_z));
    }
    points.push(Vec3::new(x1, 0.0, z1));
    flat_length(&points)
}

fn flat_length(points: &[Vec3]) -> f32 {
    points
        .windows(2)
        .map(|leg| super::distance_xz(leg[0], leg[1]))
        .sum()
}

/// The body's edge stays over the course all along the route.
fn assert_keeps_to_the_floor(walked: &[Vec3], label: &str) {
    for leg in walked.windows(2) {
        for part in 0..=20 {
            let at = leg[0].lerp(leg[1], part as f32 / 20.0);
            let edge = if (0.0..5.2).contains(&at.x) {
                10.0
            } else {
                -2.0
            };
            assert!(
                at.z > edge + RADIUS - 0.02 && at.z < 14.0 - RADIUS + 0.02,
                "{label}: off the floor at {at}: {walked:?}"
            );
        }
    }
}
