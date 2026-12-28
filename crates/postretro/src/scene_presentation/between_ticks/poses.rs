// Where each entity stands between two ticks.
// See: context/lib/entity_model.md §5

use glam::Vec3;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry, Transform};

use super::{NextTick, parts};

/// Moves every entity of `kept`, one tick's copy, `fraction` of the way to where
/// it stands in `live` at the end of the next. Its pose is collapsed there, so
/// every reader draws it at one place, sprites with their lights and ghosts
/// included. One that teleports, or that the tick removes, stays as it is; a
/// removed projectile flies its last stretch.
pub(super) fn place(
    kept: &mut EntityRegistry,
    live: &EntityRegistry,
    next: NextTick<'_>,
    fraction: f32,
) {
    let entities: Vec<(EntityId, Transform)> = kept
        .iter_with_kind(ComponentKind::Transform)
        .filter_map(|(id, value)| match value {
            ComponentValue::Transform(start) => Some((id, *start)),
            _ => None,
        })
        .collect();
    for (id, start) in entities {
        let end = if goes_on(id, kept, live) {
            parts::ease(kept, live, id, fraction);
            live.get_component(id).copied().unwrap_or(start)
        } else {
            last_flight(id, start, kept, live, next)
        };
        parts::age_projectile(kept, id, next.dt * fraction);
        kept.set_presentation_transform(id, start.blend(&end, fraction))
            .expect("the entity was just listed");
    }
}

/// Whether `id` moves without a cut from where `kept` has it to where `live`
/// does. A teleport replaces the pose the tick began at, and a removal takes it.
pub(super) fn goes_on(id: EntityId, kept: &EntityRegistry, live: &EntityRegistry) -> bool {
    let start = kept.get_component::<Transform>(id).ok().copied();
    start.is_some() && live.previous_transform(id) == start
}

/// Where a projectile that the tick removed ended its flight; `start` for
/// anything else.
fn last_flight(
    id: EntityId,
    start: Transform,
    kept: &EntityRegistry,
    live: &EntityRegistry,
    next: NextTick<'_>,
) -> Transform {
    match kept.get_component::<ProjectileComponent>(id) {
        Ok(projectile) if !live.exists(id) => Transform {
            position: last_flight_end(id, start.position, projectile, next),
            ..start
        },
        _ => start,
    }
}

/// Its contact, or as far as its range and lifetime took it.
fn last_flight_end(
    id: EntityId,
    start: Vec3,
    projectile: &ProjectileComponent,
    next: NextTick<'_>,
) -> Vec3 {
    if let Some(contact) = next.contacts.iter().find(|hit| hit.projectile == id) {
        return contact.point;
    }
    let end = start + Vec3::from_array(projectile.direction) * projectile.flight_length(next.dt);
    if end.is_finite() { end } else { start }
}

#[cfg(test)]
#[path = "poses_tests.rs"]
pub(super) mod tests;
