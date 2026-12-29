// Which way a strike pushes the body it hits.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};

/// From the wielder's centre toward the victim's.
pub fn push_direction(registry: &EntityRegistry, wielder: EntityId, victim: EntityId) -> Vec3 {
    match (centre(registry, wielder), centre(registry, victim)) {
        (Some(from), Some(to)) => to - from,
        _ => Vec3::ZERO,
    }
}

fn centre(registry: &EntityRegistry, body: EntityId) -> Option<Vec3> {
    let position = registry.get_component::<Transform>(body).ok()?.position;
    let offset = registry
        .get_component::<HealthComponent>(body)
        .ok()
        .and_then(|health| health.hitbox.as_ref())
        .map_or(Vec3::ZERO, |hitbox| hitbox.offset);
    Some(position + offset)
}
