// Warns a mapper about an enemy placed inside a volume that stops it, where it
// is stuck for good.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};

use crate::collision::{CollisionCapsule, NpcVolumes, map_position};

/// Warn when `enemy` stands inside one of `volumes`. Returns whether it warned.
pub(crate) fn warn_if_inside_volume(
    volumes: &NpcVolumes,
    registry: &EntityRegistry,
    enemy: EntityId,
) -> bool {
    let inside = stands_inside_volume(volumes, registry, enemy);
    if inside {
        warn_inside_volume(registry, enemy);
    }
    inside
}

/// Whether `enemy` stands inside one of `volumes`. Standing on a volume's top
/// is not inside, and what is no enemy never is.
pub fn stands_inside_volume(
    volumes: &NpcVolumes,
    registry: &EntityRegistry,
    enemy: EntityId,
) -> bool {
    !volumes.is_empty()
        && body_of(registry, enemy).is_some_and(|(position, body)| volumes.overlaps(position, body))
}

/// Warn that `enemy` is stuck in a volume, naming it and its feet, as the map
/// places them.
pub fn warn_inside_volume(registry: &EntityRegistry, enemy: EntityId) {
    let Some((position, body)) = body_of(registry, enemy) else {
        return;
    };
    let name = crate::emission::descriptor_name(registry, enemy)
        .unwrap_or_else(|| String::from("<no descriptor>"));
    let feet = position - Vec3::Y * (body.half_height + body.radius);
    // Adding zero turns the axis swizzle's -0 into 0.
    let feet = map_position(feet).round() + Vec3::ZERO;
    log::warn!(
        "[Spawn] `{name}` is placed inside a `blocking_volume` that stops NPCs at TrenchBroom \
         ({} {} {}); it cannot move",
        feet.x,
        feet.y,
        feet.z,
    );
}

fn body_of(registry: &EntityRegistry, enemy: EntityId) -> Option<(Vec3, CollisionCapsule)> {
    let agent = registry.get_component::<AgentComponent>(enemy).ok()?;
    let transform = registry.get_component::<Transform>(enemy).ok()?;
    let body = CollisionCapsule::new(agent.radius, agent.half_height());
    Some((transform.position, body))
}
