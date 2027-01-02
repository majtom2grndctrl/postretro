//! Where a weapon in hand lands when it is let go, and what it is again once it
//! lies there. A press of drop and a trade both come through here.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::brain::note_replaced_mesh;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    ComponentKind, DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor, Taker,
    Transform,
};
use postretro_foundation::{Capability, DroppedRule, GroundRef, PlayerMovementComponent};

use super::super::drop_placement::{DropCarrier, Dropped, resolve_drop_position};
use super::dropped::DroppedWeapons;
use super::overlap::standing_on;
use super::{PlayerCapsule, PlayerCapsules, TouchPresses, TouchSystem, TouchTickEvents};
use crate::collision::CollisionCapsule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting::builtins::data_archetype::{
    descriptor_mesh_component_with_equipment, find_descriptor,
};
use crate::scripting::builtins::wieldable_inventory::release_wieldable;
use crate::scripting::builtins::world_attachments::restore_light_and_emitter;
use crate::sim::weapon_stage::transition_to_idle;
use crate::trigger_system::PlayerId;
use crate::weapon::quick_melee::cut_quick_melee;

/// A weapon in hand, and where it would land were it let go now.
#[derive(Debug, Clone, Copy)]
pub(super) struct PutDown {
    pub(super) slot: usize,
    pub(super) item: EntityId,
    pub(super) at: Vec3,
}

/// Why a player keeps what they hold.
pub(super) enum Kept {
    /// The weapon of this name has no `touchable`, so nobody could take it.
    NotTouchable(String),
    /// Empty hands, a life state that holds on to it, or no place to put it.
    Other,
}

#[cfg(test)]
thread_local! {
    /// Places looked for, for the per-tick cost tests.
    pub(super) static PLACES_SOUGHT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the player of this capsule would put down. Their quick-melee weapon is
/// no slot's, so it is never this one.
pub(super) fn find_put_down(
    registry: &EntityRegistry,
    collision_world: &CombinedCollisionWorld<'_>,
    descriptors: &[EntityTypeDescriptor],
    &(pawn, center, capsule_radius, capsule_half_height): &PlayerCapsule,
) -> Result<PutDown, Kept> {
    #[cfg(test)]
    PLACES_SOUGHT.with(|count| count.set(count.get() + 1));
    // Letting go repoints the active slot, so it takes the switch gate. An
    // undeclared pawn keeps its existing drop behavior.
    if !super::super::player_life::permits(registry, pawn, Capability::SwitchWeapon) {
        return Err(Kept::Other);
    }
    let inventory = registry
        .get_component::<Inventory>(pawn)
        .map_err(|_| Kept::Other)?;
    let item = inventory.active_wieldable().ok_or(Kept::Other)?;
    let name = &registry
        .get_component::<DescriptorProvenance>(item)
        .map_err(|_| Kept::Other)?
        .canonical_name;
    let descriptor = find_descriptor(descriptors, name).ok_or(Kept::Other)?;
    let Some(touchable) = descriptor.touchable.as_ref() else {
        return Err(Kept::NotTouchable(name.clone()));
    };
    let (Ok(pawn_transform), Ok(movement), Ok(_)) = (
        registry.get_component::<Transform>(pawn),
        registry.get_component::<PlayerMovementComponent>(pawn),
        registry.get_component::<Transform>(item),
    ) else {
        return Err(Kept::Other);
    };
    let carrier = DropCarrier {
        center,
        facing: pawn_transform.rotation,
        capsule: CollisionCapsule::new(capsule_radius, capsule_half_height),
        step_height: movement.ground_params.step_height,
    };
    let dropped = match registry.get_component::<AgentComponent>(item) {
        Ok(agent) => Dropped::Enemy(CollisionCapsule::new(agent.radius, agent.half_height())),
        Err(_) => Dropped::Item {
            radius: touchable.radius,
        },
    };
    Ok(PutDown {
        slot: inventory.active_slot,
        item,
        at: resolve_drop_position(collision_world, &carrier, dropped).ok_or(Kept::Other)?,
    })
}

/// Give `item` back everything it is in the world, at its transform. Returns
/// whether it has a model there.
pub(super) fn place_in_world(
    registry: &mut EntityRegistry,
    item: EntityId,
    descriptor: &EntityTypeDescriptor,
) -> bool {
    if let Some(touchable) = &descriptor.touchable {
        let _ = registry.set_component(item, TouchableComponent::from_descriptor(touchable));
    }
    let origin = registry
        .get_component::<Transform>(item)
        .map_or(Vec3::ZERO, |transform| transform.position);
    restore_light_and_emitter(registry, item, descriptor, origin);

    let _ = registry.remove_component::<MeshComponent>(item);
    let Some(mesh) = descriptor_mesh_component_with_equipment(
        descriptor,
        None,
        registry
            .npc_equipment(item)
            .map(|equipment| equipment.items()),
    ) else {
        return false;
    };
    let _ = registry.set_component(item, mesh);
    // A dropped enemy's brain accounts for the fresh mesh and draws its state
    // on it again.
    note_replaced_mesh(registry, item);
    true
}

/// What the touch pass keeps of the floor, lent out to put weapons on it.
pub(super) struct Floor<'a> {
    pub(super) occupants: &'a mut BTreeMap<EntityId, BTreeSet<PlayerId>>,
    pub(super) dropped: &'a mut DroppedWeapons,
    pub(super) descriptors: &'a [EntityTypeDescriptor],
    pub(super) capsules: &'a PlayerCapsules,
    /// The mod's own, which a weapon's `touchable.dropped` overrides.
    pub(super) rule: DroppedRule,
}

impl Floor<'_> {
    /// Put the weapon `pawn` has just let go of into the world.
    pub(super) fn receive(
        &mut self,
        registry: &mut EntityRegistry,
        pawn: EntityId,
        put_down: PutDown,
        events: &mut TouchTickEvents,
    ) {
        let PutDown { item, at, .. } = put_down;
        cut_quick_melee(registry, pawn);
        let descriptor = registry
            .get_component::<DescriptorProvenance>(item)
            .ok()
            .and_then(|provenance| find_descriptor(self.descriptors, &provenance.canonical_name));
        let (Some(descriptor), Ok(transform)) =
            (descriptor, registry.get_component::<Transform>(item))
        else {
            return;
        };
        let transform = Transform {
            position: at,
            ..*transform
        };
        let _ = registry.set_presentation_transform(item, transform);
        if let Ok(mut agent) = registry.get_component::<AgentComponent>(item).cloned() {
            // Its motion and its ground belong to where it was picked up: a
            // mover it stood on there would carry it off the spot.
            agent.velocity = Vec3::ZERO;
            agent.knockback_velocity = Vec3::ZERO;
            agent.steer_velocity = Vec3::ZERO;
            agent.ground = GroundRef::Airborne;
            let _ = registry.set_component(item, agent);
        }
        if place_in_world(registry, item, descriptor) {
            events.dropped_item_meshes.push(item);
        }
        release_holder_state(registry, item);

        let touchable = descriptor.touchable.as_ref();
        let radius = touchable.map_or(0.0, |touchable| touchable.radius);
        self.occupants
            .insert(item, standing_on(self.capsules, at, radius));
        if !is_enemy(registry, item) {
            let over = touchable.and_then(|touchable| touchable.dropped.as_ref());
            let dropper = Taker::of(registry, pawn);
            self.dropped
                .push(item, dropper, self.rule.with(over), false);
        }
        events.repointed_pawns.push(pawn);
    }
}

/// An enemy that a player picked up is still an enemy on the floor.
pub(super) fn is_enemy(registry: &EntityRegistry, item: EntityId) -> bool {
    [ComponentKind::Agent, ComponentKind::Brain]
        .into_iter()
        .any(|kind| registry.has_component_kind(item, kind) == Ok(true))
}

/// Cancel what its holder was doing with a weapon. Resources and recovery
/// remain owed by this instance, even when its execution completed before it
/// was let go.
fn release_holder_state(registry: &mut EntityRegistry, item: EntityId) {
    let Ok(mut weapon) = registry.get_component::<WeaponComponent>(item).cloned() else {
        return;
    };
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

impl TouchSystem {
    /// Drop what each player who pressed `drop` holds.
    pub(super) fn drop_wieldables(
        &mut self,
        registry: &mut EntityRegistry,
        collision_world: &CombinedCollisionWorld<'_>,
        descriptors: &[EntityTypeDescriptor],
        capsules: &PlayerCapsules,
        presses: &TouchPresses,
        rule: DroppedRule,
    ) -> TouchTickEvents {
        let mut events = TouchTickEvents::default();
        for (&player, capsule) in capsules {
            if !presses.drops(player) {
                continue;
            }
            let put_down = match find_put_down(registry, collision_world, descriptors, capsule) {
                Ok(put_down) => put_down,
                Err(Kept::NotTouchable(name)) => {
                    if self.warned_non_touchable_descriptors.insert(name.clone()) {
                        log::warn!(
                            "[Touch] refuses dropping wieldable `{name}`: descriptor has no touchable block"
                        );
                    }
                    continue;
                }
                Err(Kept::Other) => continue,
            };
            let pawn = capsule.0;
            if release_wieldable(registry, pawn, put_down.slot) != Some(put_down.item) {
                continue;
            }
            Floor {
                occupants: &mut self.occupants,
                dropped: &mut self.dropped,
                descriptors,
                capsules,
                rule,
            }
            .receive(registry, pawn, put_down, &mut events);
        }
        events
    }
}
