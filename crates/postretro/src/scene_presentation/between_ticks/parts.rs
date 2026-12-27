// What changes evenly between two ticks beside an entity's pose: a crouch, a
// body's aim and feet, a mover's place on its path, a sprite's age.
// See: context/lib/entity_model.md §5

use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{
    Component, ComponentValue, EntityId, EntityRegistry, KinematicMoverComponent,
};
use postretro_foundation::PoseInputs;
use postretro_foundation::pose::FootProbe;
use postretro_physics::kinematic_mover::{
    MoverPathArcLengths, mover_is_docked_closed, mover_path_fraction,
    set_mover_phase_at_path_fraction,
};
use postretro_sim::sim::frame_timing::lerp_angle;

/// Moves the parts of `id` in `kept` `fraction` of the way to `live`'s.
pub(super) fn ease(kept: &mut EntityRegistry, live: &EntityRegistry, id: EntityId, fraction: f32) {
    if let Some((ComponentValue::PlayerMovement(shown), end)) =
        pair::<PlayerMovementComponent>(kept, live, id)
    {
        // The eye alone: a capsule is for collision, and the body hangs from
        // its mesh's own offset.
        shown.capsule.eye_height =
            part_way(shown.capsule.eye_height, end.capsule.eye_height, fraction);
    }
    if let Some((ComponentValue::Mesh(shown), end)) = pair::<MeshComponent>(kept, live, id) {
        shown.origin_offset = shown.origin_offset.lerp(end.origin_offset, fraction);
        let direction = |mesh: &MeshComponent| Some(mesh.animation.as_ref()?.locomotion_direction);
        let legs_flip = direction(shown) != direction(end);
        if let (Some(from), Some(to)) = (&mut shown.pose_inputs, &end.pose_inputs) {
            let heading_yaw = from.heading_yaw;
            ease_pose_inputs(from, to, fraction);
            if legs_flip {
                // A body that starts to back away turns half round, and changes
                // clip, on the tick.
                from.heading_yaw = heading_yaw;
            }
        }
    }
    if let Some((ComponentValue::KinematicMover(shown), end)) =
        pair::<KinematicMoverComponent>(kept, live, id)
    {
        ease_mover(shown, end, fraction);
    }
}

/// Runs the flipbook of a projectile in flight on by `elapsed` seconds.
pub(super) fn age_projectile(kept: &mut EntityRegistry, id: EntityId, elapsed: f32) {
    if let Ok(ComponentValue::Projectile(projectile)) =
        kept.get_component_value_mut(id, ProjectileComponent::KIND)
    {
        projectile.elapsed_flight_age += elapsed;
    }
}

/// The `T` that `id` has in both worlds.
fn pair<'a, T: Component>(
    kept: &'a mut EntityRegistry,
    live: &'a EntityRegistry,
    id: EntityId,
) -> Option<(&'a mut ComponentValue, &'a T)> {
    let end = live.get_component::<T>(id).ok()?;
    Some((kept.get_component_value_mut(id, T::KIND).ok()?, end))
}

fn ease_pose_inputs(shown: &mut PoseInputs, end: &PoseInputs, fraction: f32) {
    shown.aim_pitch = part_way(shown.aim_pitch, end.aim_pitch, fraction);
    shown.aim_yaw = lerp_angle(shown.aim_yaw, end.aim_yaw, fraction);
    shown.heading_yaw = lerp_angle(shown.heading_yaw, end.heading_yaw, fraction);
    for (foot, end) in shown.feet.iter_mut().zip(&end.feet) {
        // A foot that finds or loses the ground does so on the tick.
        if foot.hit && end.hit {
            *foot = FootProbe {
                contact_height: part_way(foot.contact_height, end.contact_height, fraction),
                normal: foot
                    .normal
                    .lerp(end.normal, fraction)
                    .normalize_or(foot.normal),
                hit: true,
            };
        }
    }
}

/// Puts a travelling mover's phase where its pose is drawn, for the light it
/// gives and takes. Its portals stay sealed only if they are on both ticks.
fn ease_mover(shown: &mut KinematicMoverComponent, end: &KinematicMoverComponent, fraction: f32) {
    let sealed = mover_is_docked_closed(shown) && mover_is_docked_closed(end);
    let path = MoverPathArcLengths::from_waypoints(&shown.waypoints);
    let [from, to] = [&*shown, end].map(|mover| mover_path_fraction(mover, &path));
    if from != to {
        // It has a path with length, or the two would be equal; a mover that
        // cannot rest between its ends keeps its phase.
        let _ = set_mover_phase_at_path_fraction(shown, part_way(from, to, fraction), &path);
    }
    if !sealed {
        // A mover in motion seals nothing.
        shown.was_active_this_tick = true;
    }
}

fn part_way(from: f32, to: f32, fraction: f32) -> f32 {
    from + (to - from) * fraction
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
