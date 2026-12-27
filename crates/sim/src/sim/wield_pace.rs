// Pose-stage write of the speed an NPC's activity plays at onto the mesh it
// draws. Nothing else writes a rate scale on the host.
// See: context/lib/entity_model.md §Components (Weapon speed), §7c.

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::is_quiescent;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry};

/// Play each NPC's `wield` state at the switch speed its activity holds, its
/// strike's release and recover at the attack speed they latched, and every
/// other state at its own rate. The scale lands after the AI, on the
/// `anim_time` clock the renderer samples; the AI's clip clock reads it back at
/// the next tick, so a drawn mark and the swap or swing it times fall together.
pub fn update_npc_rate_scales(registry: &mut EntityRegistry, anim_time: f64) {
    let brains = registry.iter_with_kind(ComponentKind::Brain);
    let brainless = registry
        .npc_equipment_entries()
        .map(|(id, _)| id)
        .filter(|id| registry.get_component::<BrainComponent>(*id).is_err());
    let mut writes = Vec::new();
    for id in brains.map(|(id, _)| id).chain(brainless) {
        let Ok(mesh) = registry.get_component::<MeshComponent>(id) else {
            continue;
        };
        let Some(animation) = mesh.animation.as_ref() else {
            continue;
        };
        let scale = rate_scale(registry, id, &animation.current_state);
        if animation.rate_scale_needs_update(scale) {
            writes.push((id, scale));
        }
    }

    for (id, scale) in writes {
        let Ok(mut mesh) = registry.get_component::<MeshComponent>(id).cloned() else {
            continue;
        };
        if let Some(animation) = mesh.animation.as_mut() {
            animation.set_rate_scale(scale, anim_time);
            let _ = registry.set_component(id, mesh);
        }
    }
}

/// The scale `state` plays at on `id`. A stopped NPC's brain no longer runs, so
/// its attack paces nothing.
fn rate_scale(registry: &EntityRegistry, id: EntityId, state: &str) -> f32 {
    let attack = registry
        .get_component::<BrainComponent>(id)
        .ok()
        .and_then(|brain| brain.attack_pace.as_ref()?.rate_scale(state))
        .filter(|_| !is_quiescent(registry, id));
    let wield = || {
        let pace = registry.npc_equipment(id)?.wield_pace()?;
        Some(pace.rate_scale(state))
    };
    attack.or_else(wield).unwrap_or(1.0)
}
