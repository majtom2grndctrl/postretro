// Hand-built blocking volumes for collision, movement, mover and sim fixtures.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};

use super::CollisionWorld;
use super::test_drawn::{BoxSpan, drawn_boxes};

pub fn volume(blocks: BlockedBodies, brushes: Vec<EnvironmentBrush>) -> BlockingVolumeRecord {
    BlockingVolumeRecord { blocks, brushes }
}

pub fn volume_box(blocks: BlockedBodies, min: Vec3, max: Vec3) -> BlockingVolumeRecord {
    volume(blocks, vec![box_brush(min, max)])
}

pub fn box_brush(min: Vec3, max: Vec3) -> EnvironmentBrush {
    let plane = |normal: Vec3, distance: f32| EnvironmentPlane {
        normal: normal.to_array(),
        distance,
    };
    EnvironmentBrush {
        aabb_min: min.to_array(),
        aabb_max: max.to_array(),
        planes: vec![
            plane(Vec3::X, max.x),
            plane(Vec3::NEG_X, -min.x),
            plane(Vec3::Y, max.y),
            plane(Vec3::NEG_Y, -min.y),
            plane(Vec3::Z, max.z),
            plane(Vec3::NEG_Z, -min.z),
        ],
    }
}

/// One world per kind of volume, each with that volume filling `span` beside
/// the same `drawn` boxes. The control is [`drawn_boxes`] with `span` among them.
pub fn volume_worlds(span: BoxSpan, drawn: &[BoxSpan]) -> [(BlockedBodies, CollisionWorld); 3] {
    [
        BlockedBodies::EVERYONE,
        BlockedBodies::PLAYERS,
        BlockedBodies::NPCS,
    ]
    .map(|blocks| {
        let world = drawn_boxes(drawn)
            .with_blocking_volumes_for_test(&[volume_box(blocks, span.0, span.1)]);
        (blocks, world)
    })
}
