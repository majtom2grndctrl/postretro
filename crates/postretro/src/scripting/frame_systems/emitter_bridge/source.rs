// Where an emitter throws from: its point, its way out, its axes and its speed.
// See: context/lib/entity_model.md §8

use glam::{Quat, Vec3};
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{ComponentKind, EntityId, EntityRegistry, PresentationSurface};
use postretro_sim::particle_pool::EffectSource;

use super::emitter::Emitter;

/// Metres per second past which an entity did not travel but was moved: a
/// teleport or a respawn.
const FASTEST_TRAVEL: f32 = 100.0;

/// Metres a projectile must have moved for the move to tell its way.
const LEAST_FLIGHT: f32 = 1.0e-4;

const TICK_SECS: f32 = crate::frame_timing::TICK_DURATION.as_secs_f32();

/// Whether `id` is a projectile in flight, this machine's own or its copy of
/// another's, which has no [`ProjectileComponent`].
pub(super) fn flies(registry: &EntityRegistry, id: EntityId) -> bool {
    registry.get_component::<ProjectileComponent>(id).is_ok()
        || registry
            .get_component::<DescriptorProvenance>(id)
            .is_ok_and(|from| from.spawn_path == DescriptorSpawnPath::ProjectilePresentation)
}

/// The source at an entity's unblended drawn pose, or at `point` where given.
/// It turns with the entity, out by the entity's top. `None` while undrawn.
pub(super) fn entity(
    registry: &EntityRegistry,
    id: EntityId,
    point: Option<Vec3>,
    emitter: &mut Emitter,
    delta: f32,
) -> Option<EffectSource> {
    let surface = registry.presentation();
    let pose = surface.transform(id).ok()?;
    let point = point.unwrap_or(pose.position);
    let mut moved = emitter.moved_to(point).unwrap_or(Vec3::ZERO);
    // The pose moves by a whole tick however short the frame.
    if moved.length() > FASTEST_TRAVEL * delta.max(TICK_SECS) {
        emitter.jump();
        moved = Vec3::ZERO;
    }
    Some(EffectSource {
        point,
        normal: pose.rotation * Vec3::Y,
        struck: false,
        shot: None,
        axes: pose.rotation,
        velocity: velocity(surface, id, moved, delta),
    })
}

/// The source of a projectile's trail: out by the back of its flight, on the
/// world's axes. `None` until its flight is known, and while undrawn.
pub(super) fn trail(
    registry: &EntityRegistry,
    id: EntityId,
    emitter: &mut Emitter,
    delta: f32,
) -> Option<EffectSource> {
    let pose = registry.presentation().transform(id).ok()?;
    let moved = emitter.moved_to(pose.position).unwrap_or(Vec3::ZERO);
    let simulated = registry.get_component::<ProjectileComponent>(id).ok();
    let flight = simulated
        .and_then(|projectile| Vec3::from(projectile.direction).try_normalize())
        .or_else(|| (moved.length() > LEAST_FLIGHT).then(|| moved.normalize()))
        .or(emitter.flight)
        // A model body faces the way it was launched; a sprite body does not
        // turn.
        .or_else(|| {
            registry
                .has_component_kind(id, ComponentKind::Mesh)
                .unwrap_or(false)
                .then(|| pose.rotation * Vec3::Z)
        });
    let source = EffectSource {
        point: pose.position,
        normal: flight.map_or(Vec3::ZERO, |flight| -flight),
        struck: false,
        shot: None,
        axes: Quat::IDENTITY,
        velocity: match (simulated, flight) {
            (Some(projectile), Some(flight)) => flight * projectile.speed,
            _ => travel(registry.presentation(), id, moved, delta),
        },
    };
    if flight.is_none() {
        // Its first particles leave from here once its first move tells its way.
        emitter.wait(source);
        return None;
    }
    emitter.flight = flight;
    Some(source)
}

/// [`travel`], and none for an entity that was moved rather than travelled.
fn velocity(surface: PresentationSurface<'_>, id: EntityId, moved: Vec3, delta: f32) -> Vec3 {
    let velocity = travel(surface, id, moved, delta);
    if velocity.length() > FASTEST_TRAVEL {
        return Vec3::ZERO;
    }
    velocity
}

/// Metres per second, from the entity's last tick where ticks move it, and
/// from what it `moved` since the frame before where its drawn pose is set each
/// frame.
fn travel(surface: PresentationSurface<'_>, id: EntityId, moved: Vec3, delta: f32) -> Vec3 {
    let at = |alpha| {
        surface
            .interpolated_transform(id, alpha)
            .map_or(Vec3::ZERO, |pose| pose.position)
    };
    let ticked = at(1.0) - at(0.0);
    if ticked == Vec3::ZERO {
        moved / delta
    } else {
        ticked / TICK_SECS
    }
}
