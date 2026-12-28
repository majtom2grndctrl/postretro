// The world on either side of a tick, for tests of what stands between.

use glam::Vec3;
use postretro_entities::{EntityRegistry, Transform};

/// A world after tick N−1, and one to simulate tick N in.
pub(super) fn two_ticks(before: &EntityRegistry) -> (EntityRegistry, EntityRegistry) {
    let mut live = before.clone();
    live.snapshot_transforms();
    (before.clone(), live)
}

/// A pose `x` metres along +X.
pub(super) fn at(x: f32) -> Transform {
    Transform {
        position: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    }
}
