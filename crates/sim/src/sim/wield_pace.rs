// Pose-stage write of each NPC's `wield` pace onto the mesh it draws.
// See: context/lib/entity_model.md §Components (Weapon speed), §7c.

use postretro_entities::EntityRegistry;
use postretro_entities::components::mesh::MeshComponent;

/// Play each NPC's `wield` state at the switch speed its activity holds, and
/// every other state at its own rate. The scale lands after the AI, on the
/// `anim_time` clock the renderer samples; the AI's clip clock reads it back at
/// the next tick, so the drawn mark and the swap it times fall together.
pub fn update_wield_rate_scales(registry: &mut EntityRegistry, anim_time: f64) {
    let mut writes = Vec::new();
    for (id, equipment) in registry.npc_equipment_entries() {
        let Ok(mesh) = registry.get_component::<MeshComponent>(id) else {
            continue;
        };
        let Some(animation) = mesh.animation.as_ref() else {
            continue;
        };
        let scale = equipment
            .wield_pace()
            .map_or(1.0, |pace| pace.rate_scale(&animation.current_state));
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
