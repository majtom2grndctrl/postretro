//! Authoritative drop placement and state restoration inside the touch stage.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::note_replaced_mesh;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor, Transform,
};
use postretro_foundation::{Capability, GroundRef, PlayerMovementComponent};

use super::super::drop_placement::{DropCarrier, Dropped, resolve_drop_position};
use super::{TouchSystem, TouchTickEvents, sphere_overlaps_capsule};
use crate::collision::CollisionCapsule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::data_archetype::{
    descriptor_mesh_component_with_equipment, find_descriptor,
};
use crate::scripting::builtins::wieldable_inventory::release_wieldable;
use crate::sim::weapon_stage::transition_to_idle;
use crate::trigger_system::PlayerId;
use crate::weapon::quick_melee::cut_quick_melee;

impl TouchSystem {
    pub(super) fn drop_wieldables(
        &mut self,
        registry: &mut EntityRegistry,
        collision_world: &CombinedCollisionWorld<'_>,
        descriptors: &[EntityTypeDescriptor],
        player_capsules: &BTreeMap<PlayerId, (EntityId, Vec3, f32, f32)>,
        drop_pressed: &HashMap<PlayerId, bool>,
    ) -> TouchTickEvents {
        let mut events = TouchTickEvents::default();

        for (&player, &(pawn, center, capsule_radius, capsule_half_height)) in player_capsules {
            if !drop_pressed.get(&player).copied().unwrap_or(false) {
                continue;
            }
            // Dropping repoints the active slot, so it takes the switch gate.
            // An undeclared pawn keeps its existing drop behavior.
            if !super::super::player_life::permits(registry, pawn, Capability::SwitchWeapon) {
                continue;
            }
            let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
                continue;
            };
            let active_slot = inventory.active_slot;
            let Some(item) = inventory.active_wieldable() else {
                continue;
            };
            let Ok(provenance) = registry.get_component::<DescriptorProvenance>(item) else {
                continue;
            };
            let canonical_name = provenance.canonical_name.clone();
            let Some(descriptor) = find_descriptor(descriptors, &canonical_name) else {
                continue;
            };
            let Some(touchable) = descriptor.touchable.as_ref() else {
                if self
                    .warned_non_touchable_descriptors
                    .insert(canonical_name.clone())
                {
                    log::warn!(
                        "[Touch] refuses dropping wieldable `{canonical_name}`: descriptor has no touchable block"
                    );
                }
                continue;
            };
            let (Ok(pawn_transform), Ok(movement)) = (
                registry.get_component::<Transform>(pawn),
                registry.get_component::<PlayerMovementComponent>(pawn),
            ) else {
                continue;
            };
            if registry.get_component::<Transform>(item).is_err() {
                continue;
            };
            let carrier = DropCarrier {
                center,
                facing: pawn_transform.rotation,
                capsule: CollisionCapsule::new(capsule_radius, capsule_half_height),
                step_height: movement.ground_params.step_height,
            };
            let agent = registry.get_component::<AgentComponent>(item).ok().cloned();
            let dropped = match &agent {
                Some(agent) => {
                    Dropped::Enemy(CollisionCapsule::new(agent.radius, agent.half_height()))
                }
                None => Dropped::Item {
                    radius: touchable.radius,
                },
            };
            let Some(drop_position) = resolve_drop_position(collision_world, &carrier, dropped)
            else {
                continue;
            };

            if release_wieldable(registry, pawn, active_slot) != Some(item) {
                continue;
            }
            cut_quick_melee(registry, pawn);

            let mut item_transform = *registry
                .get_component::<Transform>(item)
                .expect("checked live wieldables retain their transform");
            item_transform.position = drop_position;
            let _ = registry.set_presentation_transform(item, item_transform);
            let _ = registry.set_component(item, TouchableComponent::from_descriptor(touchable));
            if let Some(mut agent) = agent {
                // Its motion and its ground belong to where it was picked up: a
                // mover it stood on there would carry it off the spot.
                agent.velocity = Vec3::ZERO;
                agent.knockback_velocity = Vec3::ZERO;
                agent.steer_velocity = Vec3::ZERO;
                agent.ground = GroundRef::Airborne;
                let _ = registry.set_component(item, agent);
            }

            let _ = registry.remove_component::<MeshComponent>(item);
            if let Some(mesh) = descriptor_mesh_component_with_equipment(
                descriptor,
                None,
                registry
                    .npc_equipment(item)
                    .map(|equipment| equipment.items()),
            ) {
                let _ = registry.set_component(item, mesh);
                // A dropped enemy's brain accounts for the fresh mesh and
                // draws its state on it again.
                note_replaced_mesh(registry, item);
                events.dropped_item_meshes.push(item);
            }

            if let Ok(mut weapon) = registry.get_component::<WeaponComponent>(item).cloned() {
                // Cancel future work only after the physical drop succeeds.
                // Resources and recovery remain owed by this instance, even
                // when its execution completed before it was dropped.
                weapon.cancel_activation();
                transition_to_idle(&mut weapon);
                weapon.shoot_press_consumed = false;
                weapon.secondary_press_consumed = false;
                weapon.reload_press_consumed = false;
                weapon.primary_press_held_over_gate = false;
                weapon.secondary_press_held_over_gate = false;
                weapon.release_held_over_gate = None;
                // A mode switch hold and a selector latch belong to the holder.
                weapon.mode_switch_hold_until = None;
                weapon.primary_held_past_selection = false;
                weapon.secondary_held_past_selection = false;
                weapon.reload_feedback = Default::default();
                let _ = registry.set_component(item, weapon);
            }

            let occupants = self.occupants.entry(item).or_default();
            occupants.clear();
            for (&occupant, &(_, occupant_center, occupant_radius, occupant_half_height)) in
                player_capsules
            {
                if sphere_overlaps_capsule(
                    drop_position,
                    touchable.radius,
                    occupant_center,
                    occupant_radius,
                    occupant_half_height,
                ) {
                    occupants.insert(occupant);
                }
            }
            events.repointed_pawns.push(pawn);
        }

        events
    }
}
