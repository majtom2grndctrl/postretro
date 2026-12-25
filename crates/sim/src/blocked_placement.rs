// Warns a mapper about an enemy placed inside a volume that stops it, where it
// is stuck for good.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};

use crate::collision::{CollisionCapsule, NpcVolumes, map_position};

/// Check every enemy the map itself placed. Level install calls it once, after
/// placement, so each placement warns at most once a load.
pub fn warn_map_placements(volumes: &NpcVolumes, registry: &EntityRegistry) {
    if volumes.is_empty() {
        return;
    }
    for (enemy, _) in registry.iter_with_kind(ComponentKind::Agent) {
        warn_if_inside_volume(volumes, registry, enemy);
    }
}

/// Warn when `enemy` stands inside one of `volumes`, naming it and its feet, as
/// the map places them. Standing on a volume's top is not inside. Returns
/// whether it warned.
pub(crate) fn warn_if_inside_volume(
    volumes: &NpcVolumes,
    registry: &EntityRegistry,
    enemy: EntityId,
) -> bool {
    let (Ok(agent), Ok(transform)) = (
        registry.get_component::<AgentComponent>(enemy),
        registry.get_component::<Transform>(enemy),
    ) else {
        return false;
    };
    let body = CollisionCapsule::new(agent.radius, agent.half_height());
    if !volumes.overlaps(transform.position, body) {
        return false;
    }
    let name = crate::emission::descriptor_name(registry, enemy)
        .unwrap_or_else(|| String::from("<no descriptor>"));
    let feet = transform.position - Vec3::Y * (body.half_height + body.radius);
    // Adding zero turns the axis swizzle's -0 into 0.
    let feet = map_position(feet).round() + Vec3::ZERO;
    log::warn!(
        "[Spawn] `{name}` is placed inside a `blocking_volume` that stops NPCs at TrenchBroom \
         ({} {} {}); it cannot move",
        feet.x,
        feet.y,
        feet.z,
    );
    true
}
