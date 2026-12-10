// Stable brush identity: order-free over sides and plane points, apart on texture.
// See: context/lib/build_pipeline.md §Build Cache (Stable identity)

use glam::DVec3;

use super::*;
use crate::map_data::{BrushPlane, TextureProjection};
use crate::partition::Aabb;

fn side(vertices: &[[f64; 3]], texture: &str) -> BrushSide {
    BrushSide {
        vertices: vertices.iter().map(|&v| DVec3::from(v)).collect(),
        normal: DVec3::Y,
        distance: 0.0,
        texture: texture.to_owned(),
        tex_projection: TextureProjection::default(),
    }
}

fn brush(sides: Vec<BrushSide>) -> BrushVolume {
    BrushVolume {
        planes: Vec::<BrushPlane>::new(),
        sides,
        aabb: Aabb {
            min: DVec3::ZERO,
            max: DVec3::ONE,
        },
    }
}

const FLOOR: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 0.0, 0.0],
];
const WALL: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 1.0, 1.0],
    [0.0, 0.0, 1.0],
];

#[test]
fn a_brush_keeps_its_id_when_its_sides_and_corners_reorder() {
    let a = brush(vec![side(&FLOOR, "a"), side(&WALL, "b")]);
    let mut rotated = FLOOR;
    rotated.rotate_left(2);
    let b = brush(vec![side(&WALL, "b"), side(&rotated, "a")]);
    assert_eq!(StableBrushId::of(&a), StableBrushId::of(&b));
}

#[test]
fn coincident_sides_with_different_textures_differ() {
    assert_ne!(
        StableSideId::of(&side(&FLOOR, "a")),
        StableSideId::of(&side(&FLOOR, "b"))
    );
    assert_ne!(
        StableBrushId::of(&brush(vec![side(&FLOOR, "a")])),
        StableBrushId::of(&brush(vec![side(&FLOOR, "b")]))
    );
}
