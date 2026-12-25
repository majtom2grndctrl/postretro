// Drawn worlds of closed boxes for collision and sim fixtures.
// See: context/lib/testing_guide.md §4 (Test fixtures)

use glam::Vec3;

use super::CollisionWorld;

/// An axis-aligned box, as its minimum and maximum corners.
pub type BoxSpan = (Vec3, Vec3);

/// A static world of closed boxes.
pub fn drawn_boxes(boxes: &[BoxSpan]) -> CollisionWorld {
    if boxes.is_empty() {
        return CollisionWorld::new();
    }
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    for &(min, max) in boxes {
        let first = points.len() as u32;
        // Bit 0 of a corner picks its X side, bit 1 its Y side, bit 2 its Z side.
        points.extend((0..8).map(|corner| {
            Vec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            )
        }));
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ] {
            triangles.push([first + a, first + b, first + c]);
            triangles.push([first + a, first + c, first + d]);
        }
    }
    CollisionWorld::from_triangles_for_test(points, triangles)
}
