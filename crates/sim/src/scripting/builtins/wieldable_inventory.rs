// Wieldable inventory composition and carried-loadout restore.
// See: context/lib/scripting.md

use std::collections::HashSet;

use super::MapEntity;
use super::data_archetype::{find_descriptor, spawn_descriptor_instance};
use super::world_attachments::remove_world_attachments;
use crate::sim::refuse_local_wieldable_switch;
use crate::sim::weapon_stage::finish_lowering;
use postretro_combat_model::CarriedState;
use postretro_entities::AmmoReserve;
use postretro_entities::components::inventory::{
    HandQuickMelee, Inventory, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{EntityId, EntityRegistry};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

mod quick_melee;
pub use quick_melee::refresh_quick_melee;
pub(crate) use quick_melee::{
    OwnQuickMelee, replace_inventory, settle_picked_up, settle_quick_melee,
};

fn seed_weapon_reserve(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    weapon_descriptor: &EntityTypeDescriptor,
) {
    let Some(ammo) = weapon_descriptor
        .weapon
        .as_ref()
        .and_then(|weapon| weapon.ammo.as_ref())
    else {
        return;
    };
    let Some(ammo_type) = ammo.resolved_resource_name() else {
        return;
    };

    let vocab = registry.resources().clone();
    let mut reserve = registry
        .get_component::<AmmoReserve>(pawn)
        .cloned()
        .unwrap_or_else(|_| AmmoReserve::from_vocabulary(&vocab));
    reserve.seed_from_vocabulary(&vocab);
    reserve.seed_loadout_reserve(&ammo_type, ammo.reserve);
    let _ = registry.set_component(pawn, reserve);
}

fn restore_carried_reserve(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    carried_loadout: &CarriedState,
) {
    let vocab = registry.resources().clone();
    let mut restored = registry
        .get_component::<AmmoReserve>(pawn)
        .cloned()
        .unwrap_or_else(|_| AmmoReserve::from_vocabulary(&vocab));
    restored.restore_carried(
        &carried_loadout.reserve,
        &vocab,
        carried_loadout.warn_on_clamp,
    );
    let _ = registry.set_component(pawn, restored);
    postretro_entities::components::ammo_reserve::settle_resources_now(registry, pawn, |_| {});
}

/// Materialize one independent wieldable instance for each authored loadout
/// entry and attach their ordered ownership to the pawn. This is the only
/// composition path for a fresh inventory; live slot fills route through
/// [`acquire_wieldable_at`]. Descriptors hold names, while the inventory holds
/// live entity ids and no input-selection state.
pub(crate) fn compose_wieldable_inventory(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    pawn_descriptor: &EntityTypeDescriptor,
    placement: &MapEntity,
    descriptors: &[EntityTypeDescriptor],
    carried_loadout: Option<&CarriedState>,
) -> Option<EntityId> {
    let authored_loadout = pawn_descriptor
        .inventory
        .as_ref()
        .map(|inventory| &inventory.loadout);
    let quick_melee = pawn_descriptor
        .inventory
        .as_ref()
        .and_then(|inventory| inventory.quick_melee_weapon());
    if carried_loadout.is_none() && authored_loadout.is_none() {
        let inventory = Inventory::default();
        let _ = registry.set_component(pawn, inventory);
        return None;
    }

    let mut clamp_warned = false;
    let max_slots = crate::sim::inventory_slots::initial_max_slots(
        registry,
        pawn,
        pawn_descriptor,
        &mut clamp_warned,
    );
    let active_weapon = if let Some(carried_loadout) = carried_loadout {
        compose_wieldable_inventory_slots(
            registry,
            pawn,
            placement,
            descriptors,
            carried_loadout
                .wieldables
                .iter()
                .enumerate()
                .map(|(slot, canonical_name)| (slot, canonical_name.as_deref())),
            Some(carried_loadout),
            Some(carried_loadout.active_slot),
            max_slots,
            clamp_warned,
        )
    } else {
        let loadout = authored_loadout.expect("handled by no-loadout return above");
        let limit = usize::from(max_slots);
        if loadout.len() > limit {
            log::warn!(
                "[Loader] {}: loadout lists {} weapons, exceeding `inventory.slots` ({limit}); keeping the first {limit}",
                placement.diagnostic_origin(),
                loadout.len()
            );
        }
        compose_wieldable_inventory_slots(
            registry,
            pawn,
            placement,
            descriptors,
            loadout
                .iter()
                .take(limit)
                .enumerate()
                .map(|(slot, canonical_name)| (slot, Some(canonical_name.as_str()))),
            None,
            None,
            max_slots,
            clamp_warned,
        )
    };
    let own = OwnQuickMelee::Named(quick_melee);
    quick_melee::settle_from_descriptors(registry, pawn, descriptors, own);
    if carried_loadout.is_none() {
        seed_starting_reserves(registry, pawn, descriptors);
    }
    active_weapon
}

/// Give a fresh pawn the `reserve` of each weapon it starts with, quick melee's
/// included. The first to spend a resource speaks for it.
fn seed_starting_reserves(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    descriptors: &[EntityTypeDescriptor],
) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
        return;
    };
    let mut seeded = HashSet::new();
    let starting: Vec<&EntityTypeDescriptor> = inventory
        .carried()
        .filter_map(|(_, weapon)| {
            let provenance = registry
                .get_component::<postretro_entities::provenance::DescriptorProvenance>(weapon)
                .ok()?;
            let descriptor = find_descriptor(descriptors, &provenance.canonical_name)?;
            let ammo = descriptor.weapon.as_ref()?.ammo.as_ref()?;
            seeded
                .insert(ammo.resolved_resource_name()?)
                .then_some(descriptor)
        })
        .collect();
    for descriptor in starting {
        seed_weapon_reserve(registry, pawn, descriptor);
    }
    postretro_entities::components::ammo_reserve::settle_resources_now(registry, pawn, |_| {});
}

/// Compose a local inventory from explicit slot identities. A connected client
/// composes its pawn this way from the host's tuning payload, whichever of
/// baseline and payload lands first: the host has already resolved the slot
/// layout, including interior empty slots, and names the slot its own copy was
/// composed active with
/// (`requested_active_slot`, the payload's `spawn_active_slot`). Without that,
/// a host that restored a carried selection would hold a different weapon than
/// its owner from the first frame, and nothing would converge them. A requested
/// slot naming no populated slot falls back to the first populated one; `None`
/// uses the carried loadout's selection, if any. Quick-melee weapons are left to
/// [`settle_quick_melee`], by what the host says of them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compose_wieldable_inventory_from_slots(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    placement: &MapEntity,
    descriptors: &[EntityTypeDescriptor],
    slots: &[Option<String>; WIELDABLE_SLOT_CAPACITY],
    carried_loadout: Option<&CarriedState>,
    requested_active_slot: Option<usize>,
) -> Option<EntityId> {
    let active_weapon = compose_wieldable_inventory_slots(
        registry,
        pawn,
        placement,
        descriptors,
        slots
            .iter()
            .enumerate()
            .map(|(slot, canonical_name)| (slot, canonical_name.as_deref())),
        carried_loadout,
        requested_active_slot.or(carried_loadout.map(|loadout| loadout.active_slot)),
        postretro_entities::components::inventory::DEFAULT_WIELDABLE_SLOTS,
        false,
    );
    if carried_loadout.is_none() {
        seed_starting_reserves(registry, pawn, descriptors);
    }
    active_weapon
}

#[allow(clippy::too_many_arguments)]
fn compose_wieldable_inventory_slots<'a>(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    placement: &MapEntity,
    descriptors: &[EntityTypeDescriptor],
    slots: impl IntoIterator<Item = (usize, Option<&'a str>)>,
    carried_loadout: Option<&CarriedState>,
    requested_active_slot: Option<usize>,
    max_slots: u8,
    slots_clamp_warned: bool,
) -> Option<EntityId> {
    let mut inventory = Inventory {
        max_slots,
        slots_clamp_warned: postretro_entities::components::inventory::DiagnosticLatch(
            slots_clamp_warned,
        ),
        ..Inventory::default()
    };

    for (slot, canonical_name) in slots {
        let Some(canonical_name) = canonical_name else {
            continue;
        };
        let slot_name = format!("inventory loadout slot {slot}");
        let Some(weapon_id) =
            spawn_owned_weapon(registry, placement, descriptors, canonical_name, &slot_name)
        else {
            continue;
        };
        inventory.wieldables[slot] = Some(weapon_id);
    }

    let first_populated_slot = || {
        inventory
            .wieldables
            .iter()
            .position(Option::is_some)
            .unwrap_or(0)
    };
    inventory.active_slot = requested_active_slot
        .filter(|slot| inventory.wieldables.get(*slot).is_some_and(Option::is_some))
        .unwrap_or_else(first_populated_slot);
    inventory.spawn_active_slot = inventory.active_slot;

    if let Some(carried_loadout) = carried_loadout {
        for (slot, weapon_id) in inventory.wieldables.iter().enumerate() {
            let Some(weapon_id) = weapon_id else {
                continue;
            };
            let Ok(mut weapon) = registry
                .get_component::<WeaponComponent>(*weapon_id)
                .cloned()
            else {
                continue;
            };
            if let Some(magazine) = carried_loadout.magazines[slot] {
                weapon.magazine = magazine;
            }
            let canonical_name = registry
                .get_component::<postretro_entities::provenance::DescriptorProvenance>(*weapon_id)
                .map(|provenance| provenance.canonical_name.clone())
                .unwrap_or_default();
            weapon.restore_carried_mode(carried_loadout.modes[slot].as_deref(), &canonical_name);
            let _ = registry.set_component(*weapon_id, weapon);
        }
    }

    let active_weapon = inventory.active_wieldable();
    let spawned = inventory.clone();
    if registry.set_component(pawn, inventory).is_err() {
        for (_, item) in spawned.carried() {
            let _ = registry.despawn(item);
        }
        return None;
    }
    // Reserve writes belong to successful composition, so a failed ownership
    // commit cannot leave ammunition or newly spawned auxiliaries behind.
    if let Some(carried_loadout) = carried_loadout {
        restore_carried_reserve(registry, pawn, carried_loadout);
    }
    active_weapon
}

/// Spawn one weapon instance for an inventory to own: no model and no pickup of
/// its own. `slot` names its place in a warning.
fn spawn_owned_weapon(
    registry: &mut EntityRegistry,
    placement: &MapEntity,
    descriptors: &[EntityTypeDescriptor],
    canonical_name: &str,
    slot: &str,
) -> Option<EntityId> {
    let origin = placement.diagnostic_origin();
    let Some(descriptor) = find_descriptor(descriptors, canonical_name) else {
        log::warn!("[Loader] {origin}: `{canonical_name}` not registered; {slot} stays empty");
        return None;
    };
    if descriptor.weapon.is_none() {
        log::warn!(
            "[Loader] {origin}: `{canonical_name}` has no weapon component; {slot} stays empty"
        );
        return None;
    }
    let entity = MapEntity {
        map_ordinal: None,
        classname: canonical_name.to_string(),
        origin: placement.origin,
        angles: placement.angles,
        key_values: Default::default(),
        tags: vec![],
    };
    let Some(weapon) = spawn_descriptor_instance(
        registry,
        descriptor,
        &entity,
        true,
        DescriptorSpawnPath::DefaultWeapon,
        None,
        &super::npc_equipment::resolved_weapon_names(descriptors),
    ) else {
        log::warn!(
            "[Loader] {origin}: entity registry exhausted; dropping `{canonical_name}` from {slot}"
        );
        return None;
    };
    let _ = registry.set_map_kvps(weapon, Default::default());
    remove_world_attachments(registry, weapon);
    Some(weapon)
}

/// Spawn a fresh weapon at `at` to hand to a player.
pub(crate) fn spawn_given_weapon(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    canonical_name: &str,
    at: glam::Vec3,
) -> Option<EntityId> {
    let placement = MapEntity {
        map_ordinal: None,
        classname: canonical_name.to_string(),
        origin: at,
        angles: glam::Vec3::ZERO,
        key_values: Default::default(),
        tags: vec![],
    };
    spawn_owned_weapon(
        registry,
        &placement,
        descriptors,
        canonical_name,
        "the slot it was given for",
    )
}

/// Fill one named inventory slot with a live wieldable instance.
///
/// This mutation deliberately owns no acquisition policy. Callers decide
/// whether the item should be taken; this chokepoint only preserves inventory
/// ownership and its visual invariant.
pub(crate) fn acquire_wieldable_at(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    slot: usize,
    item: EntityId,
) -> bool {
    if slot >= WIELDABLE_SLOT_CAPACITY || registry.get_component::<WeaponComponent>(item).is_err() {
        return false;
    }

    let Ok(mut inventory) = registry.get_component::<Inventory>(pawn).cloned() else {
        return false;
    };
    if inventory.wieldables[slot].is_some() {
        return false;
    }

    let inventory_was_empty = inventory.wieldables.iter().all(Option::is_none);
    inventory.wieldables[slot] = Some(item);
    inventory.hand_quick_melee[slot] = HandQuickMelee::Unresolved;
    if inventory_was_empty {
        inventory.active_slot = slot;
    }
    if registry.set_component(pawn, inventory).is_err() {
        return false;
    }
    remove_world_attachments(registry, item);
    true
}

/// Fill the lowest empty inventory slot with a live wieldable instance. Like
/// [`acquire_wieldable_at`], it asks no limit.
pub(crate) fn acquire_wieldable(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    item: EntityId,
) -> Option<usize> {
    let inventory = registry.get_component::<Inventory>(pawn).ok()?;
    let slot = inventory.wieldables.iter().position(Option::is_none)?;
    acquire_wieldable_at(registry, pawn, slot, item).then_some(slot)
}

/// Release a slot's wieldable and repair selection state around the vacancy.
///
/// Rule: releasing a wieldable never moves the active weapon, except to replace
/// the one released.
/// - Non-active slot: `active_slot` is unchanged. A `switch_origin` naming the
///   slot is cleared. A `switch_target` naming it ends the switch through
///   [`refuse_local_wieldable_switch`], so the lowering active weapon returns to
///   Idle instead of lowering forever (`normalize_inventory_liveness` repairs
///   only a dead target, not a cleared one).
/// - A released weapon mid-lower or mid-raise returns to Idle.
/// - Active slot: the pending live `switch_target` becomes active, else the
///   lowest occupied slot (0 when none). Both switch fields clear because the
///   switch is over. No raise starts; the new active weapon keeps its holstered
///   Idle state, so a drop stays instant.
/// - A quick-melee weapon only the released one named goes with it.
pub(crate) fn release_wieldable(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    slot: usize,
) -> Option<EntityId> {
    let mut inventory = registry.get_component::<Inventory>(pawn).cloned().ok()?;
    let item = inventory.wieldables.get_mut(slot)?.take()?;
    inventory.hand_quick_melee[slot] = HandQuickMelee::Unresolved;

    // A released wieldable has no equip transition in flight. Without this, a
    // weapon released mid-lower stays `Lowering` and a later holder's active
    // weapon never fires.
    if let Ok(mut component) = registry.get_component::<WeaponComponent>(item).cloned()
        && matches!(
            component.state,
            WieldableState::Lowering | WieldableState::Raising
        )
    {
        finish_lowering(&mut component);
        let _ = registry.set_component(item, component);
    }

    if inventory.active_slot == slot {
        let live_target = inventory.switch_target.filter(|target| {
            inventory
                .wieldables
                .get(*target)
                .is_some_and(Option::is_some)
        });
        inventory.active_slot = live_target.unwrap_or_else(|| {
            inventory
                .wieldables
                .iter()
                .position(Option::is_some)
                .unwrap_or(0)
        });
        inventory.end_switch();
        inventory.switch_origin = None;
        replace_inventory(registry, pawn, inventory).ok()?;
        return Some(item);
    }

    if inventory.switch_origin == Some(slot) {
        inventory.switch_origin = None;
    }
    let target_released = inventory.switch_target == Some(slot);
    let active_slot = inventory.active_slot;
    // The target stays set here so the refusal helper recognizes the in-flight
    // switch and settles the machine state along with the fields.
    replace_inventory(registry, pawn, inventory).ok()?;
    if target_released {
        refuse_local_wieldable_switch(registry, pawn, slot, active_slot);
    }
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::components::touchable::TouchableComponent;
    use std::fs;
    use std::path::{Path, PathBuf};

    use postretro_entities::registry::Transform;
    use postretro_scripting_core::data_descriptors::{
        AmmoResource, MeshDescriptor, ReloadStyle, ResolutionMode, TouchMode, TouchableDescriptor,
        WeaponDescriptor,
    };

    fn pawn_descriptor() -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some("player".to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn weapon_descriptor(
        canonical_name: &str,
        ammo_type: &str,
        magazine: u32,
        reserve: u32,
    ) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(canonical_name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: Some(WeaponDescriptor {
                secondary_route: None,
                sounds: None,
                knockback: None,
                damage: 10.0,
                pellet_count: 1,
                spread_degrees: 0.0,
                bloom_per_shot_degrees: 0.0,
                bloom_max_degrees: 0.0,
                bloom_decay_degrees_per_second: 0.0,
                bloom_decay_delay_ms: 0.0,
                movement_spread_degrees: 0.0,
                spread_vertical_bias: 0.0,
                range: 20.0,
                primary: postretro_foundation::WeaponActivationDescriptor::single(
                    postretro_foundation::ActivationTrigger::Press,
                    100.0,
                ),
                secondary: None,
                resolution: ResolutionMode::Hitscan,
                projectile: None,
                splash: None,
                credit_source: None,
                viewmodel: None,
                placement: None,
                viewmodel_motion: None,
                quick_melee: Default::default(),
                clips: None,
                glow: None,
                impact: None,
                muzzle_offset: None,
                ammo: Some(AmmoResource {
                    resource: AmmoResource::resource_handle(ammo_type),
                    magazine: Some(magazine),
                    cost_per_shot: 1,
                    reserve,
                    reload_ms: Some(1000),
                    reload_style: Some(ReloadStyle::Magazine),
                }),
                heat: None,
                lower_ms: 0,
                raise_ms: 0,
                block_during_reload: None,
                damage_type: None,
                modes: Vec::new(),
                default_mode: None,
                mode_switch_ms: 0,
            }),
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    fn placement() -> MapEntity {
        MapEntity {
            map_ordinal: None,
            classname: "player_spawn".to_string(),
            origin: glam::Vec3::ZERO,
            angles: glam::Vec3::ZERO,
            key_values: Default::default(),
            tags: vec![],
        }
    }

    fn wieldable(registry: &mut EntityRegistry) -> EntityId {
        let descriptor = weapon_descriptor("test_wieldable", "cells", 6, 20);
        let weapon = registry.spawn(Transform::default());
        registry
            .set_component(
                weapon,
                WeaponComponent::from_descriptor(descriptor.weapon.as_ref().unwrap()),
            )
            .unwrap();
        weapon
    }

    #[test]
    fn acquire_fills_the_requested_free_slot_without_resetting_selection_or_reserve() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let retained = wieldable(&mut registry);
        let item = wieldable(&mut registry);
        let mut inventory = Inventory::default();
        inventory.wieldables[1] = Some(retained);
        inventory.active_slot = 1;
        inventory.switch_target = Some(1);
        inventory.switch_origin = Some(1);
        registry.set_component(pawn, inventory).unwrap();
        registry
            .set_component(
                item,
                MeshComponent::stateless("models/item.gltf".to_string()),
            )
            .unwrap();
        registry
            .set_component(
                item,
                TouchableComponent {
                    mode: TouchMode::Auto,
                    radius: 1.0,
                },
            )
            .unwrap();
        let mut reserve = AmmoReserve::default();
        reserve.set_exact("cells", 13);
        registry.set_component(pawn, reserve).unwrap();

        assert!(acquire_wieldable_at(&mut registry, pawn, 4, item));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.wieldables[4], Some(item));
        assert_eq!(inventory.active_slot, 1);
        assert_eq!(inventory.switch_target, Some(1));
        assert_eq!(inventory.switch_origin, Some(1));
        assert!(registry.get_component::<MeshComponent>(item).is_err());
        assert!(
            registry.get_component::<TouchableComponent>(item).is_err(),
            "inventory ownership must remove world-item membership"
        );
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("cells"),
            13
        );
    }

    #[test]
    fn acquire_uses_lowest_free_slot_and_selects_it_only_for_an_empty_inventory() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry.set_component(pawn, Inventory::default()).unwrap();
        let first = wieldable(&mut registry);
        let second = wieldable(&mut registry);

        assert_eq!(acquire_wieldable(&mut registry, pawn, first), Some(0));
        assert_eq!(acquire_wieldable(&mut registry, pawn, second), Some(1));
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 0);
        assert_eq!(inventory.wieldables[..2], [Some(first), Some(second)]);
    }

    #[test]
    fn held_world_participation_acquire_conflict_and_release_preserve_state() {
        use crate::scripting_systems::health::is_damage_target_eligible;
        use crate::scripting_systems::hit_zones::{HitZoneStore, nearest_entity_hit};
        use glam::Vec3;
        use postretro_entities::components::health::HealthComponent;
        use postretro_scripting_core::data_descriptors::{HealthDescriptor, HitboxDescriptor};

        let mut registry = EntityRegistry::new();
        let first = registry.spawn(Transform::default());
        let second = registry.spawn(Transform::default());
        registry.set_component(first, Inventory::default()).unwrap();
        registry
            .set_component(second, Inventory::default())
            .unwrap();
        let item = wieldable(&mut registry);
        let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 80.0,
            hitbox: Some(HitboxDescriptor {
                half_extents: [0.5; 3],
                offset: None,
            }),
            zone_multipliers: Default::default(),
            ..Default::default()
        });
        health.current = 37.0;
        registry.set_component(item, health.clone()).unwrap();
        let mut weapon = registry
            .get_component::<WeaponComponent>(item)
            .unwrap()
            .clone();
        weapon.magazine = 2;
        weapon.cooldown_remaining_ms = 123.0;
        registry.set_component(item, weapon.clone()).unwrap();
        registry
            .set_component(item, MeshComponent::stateless("item.gltf".into()))
            .unwrap();
        registry
            .set_component(
                item,
                TouchableComponent {
                    mode: TouchMode::Auto,
                    radius: 1.0,
                },
            )
            .unwrap();
        let store = HitZoneStore::new();
        let ray = |registry: &EntityRegistry| {
            nearest_entity_hit(
                registry,
                &store,
                0.0,
                Vec3::new(0.0, 0.0, 5.0),
                -Vec3::Z,
                10.0,
                0.0,
            )
        };
        assert_eq!(ray(&registry).unwrap().target, item);
        assert!(acquire_wieldable_at(&mut registry, first, 4, item));
        assert_eq!(registry.inventory_owner(item), Some((first, 4)));
        assert!(ray(&registry).is_none());
        assert!(!is_damage_target_eligible(&registry, item));

        // A retained authoritative component must not let another holder steal
        // the item or partially edit either inventory.
        let retained_mesh = MeshComponent::stateless("retained.gltf".into());
        let retained_touchable = TouchableComponent {
            mode: TouchMode::Auto,
            radius: 1.5,
        };
        registry.set_component(item, retained_mesh.clone()).unwrap();
        registry.set_component(item, retained_touchable).unwrap();
        let first_inventory = registry.get_component::<Inventory>(first).unwrap().clone();
        let second_inventory = registry.get_component::<Inventory>(second).unwrap().clone();
        assert!(!acquire_wieldable_at(&mut registry, second, 0, item));
        assert!(!acquire_wieldable_at(&mut registry, first, 0, item));
        assert_eq!(
            registry.get_component::<MeshComponent>(item).unwrap(),
            &retained_mesh
        );
        assert_eq!(
            registry.get_component::<TouchableComponent>(item).unwrap(),
            &retained_touchable
        );
        assert_eq!(
            registry.get_component::<Inventory>(first).unwrap(),
            &first_inventory
        );
        assert_eq!(
            registry.get_component::<Inventory>(second).unwrap(),
            &second_inventory
        );
        assert_eq!(
            registry.get_component::<HealthComponent>(item).unwrap(),
            &health
        );
        assert_eq!(
            registry.get_component::<WeaponComponent>(item).unwrap(),
            &weapon
        );

        // Holstering changes selection, never world eligibility.
        let other = wieldable(&mut registry);
        assert!(acquire_wieldable_at(&mut registry, first, 1, other));
        let mut inventory = registry.get_component::<Inventory>(first).unwrap().clone();
        inventory.active_slot = 1;
        registry.set_component(first, inventory).unwrap();
        assert!(ray(&registry).is_none());
        assert!(!is_damage_target_eligible(&registry, item));
        assert_eq!(release_wieldable(&mut registry, first, 4), Some(item));
        assert_eq!(registry.inventory_owner(item), None);
        assert_eq!(ray(&registry).unwrap().target, item);
        assert!(is_damage_target_eligible(&registry, item));
        assert_eq!(
            registry.get_component::<HealthComponent>(item).unwrap(),
            &health
        );
        assert_eq!(
            registry.get_component::<WeaponComponent>(item).unwrap(),
            &weapon
        );
    }

    #[test]
    fn held_descriptor_lifecycle_failed_composition_retires_spawned_loadout() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry.despawn(pawn).unwrap();
        let mut descriptor = pawn_descriptor();
        descriptor.inventory = Some(postretro_entities::InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: vec!["pistol".into(), "pistol".into()],
            slots: None,
            when_full: Default::default(),
        });
        let weapons = [weapon_descriptor("pistol", "cells", 6, 20)];
        assert_eq!(
            compose_wieldable_inventory(
                &mut registry,
                pawn,
                &descriptor,
                &placement(),
                &weapons,
                None,
            ),
            None
        );
        assert_eq!(
            registry
                .iter_with_kind(postretro_entities::registry::ComponentKind::Weapon)
                .count(),
            0
        );
        assert!(!registry.exists(pawn));
        // Reused child slots must not inherit ownership after rollback.
        let next = wieldable(&mut registry);
        assert!(!registry.is_inventory_owned(next));
    }

    #[test]
    fn acquire_refuses_occupied_out_of_range_and_weaponless_items() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry.set_component(pawn, Inventory::default()).unwrap();
        let weapon = wieldable(&mut registry);
        let bare = registry.spawn(Transform::default());

        assert!(!acquire_wieldable_at(
            &mut registry,
            pawn,
            WIELDABLE_SLOT_CAPACITY,
            weapon
        ));
        assert!(!acquire_wieldable_at(&mut registry, pawn, 0, bare));
        assert!(acquire_wieldable_at(&mut registry, pawn, 0, weapon));
        let other_weapon = wieldable(&mut registry);
        assert!(!acquire_wieldable_at(&mut registry, pawn, 0, other_weapon));
    }

    #[test]
    fn release_reselects_lowest_slot_and_clears_references_to_the_released_slot() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let first = wieldable(&mut registry);
        let released = wieldable(&mut registry);
        let mut inventory = Inventory::default();
        inventory.wieldables[1] = Some(first);
        inventory.wieldables[3] = Some(released);
        inventory.active_slot = 3;
        inventory.switch_target = Some(3);
        inventory.switch_origin = Some(3);
        registry.set_component(pawn, inventory).unwrap();

        assert_eq!(release_wieldable(&mut registry, pawn, 3), Some(released));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.wieldables[3], None);
        assert_eq!(inventory.active_slot, 1);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
    }

    fn lowering_wieldable(registry: &mut EntityRegistry) -> EntityId {
        let item = wieldable(registry);
        let mut weapon = registry
            .get_component::<WeaponComponent>(item)
            .unwrap()
            .clone();
        weapon.state = WieldableState::Lowering;
        weapon.state_total_ms = 100;
        weapon.state_remaining_ms = 40;
        registry.set_component(item, weapon).unwrap();
        item
    }

    fn pawn_with(
        registry: &mut EntityRegistry,
        slots: &[(usize, EntityId)],
        active_slot: usize,
        switch: Option<(usize, usize)>,
    ) -> EntityId {
        let pawn = registry.spawn(Transform::default());
        let mut inventory = Inventory::default();
        for &(slot, item) in slots {
            inventory.wieldables[slot] = Some(item);
        }
        inventory.active_slot = active_slot;
        if let Some((origin, target)) = switch {
            inventory.switch_origin = Some(origin);
            inventory.switch_target = Some(target);
        }
        registry.set_component(pawn, inventory).unwrap();
        pawn
    }

    #[test]
    fn release_non_active_slot_keeps_the_active_weapon_with_no_switch_in_flight() {
        let mut registry = EntityRegistry::new();
        let items = [
            wieldable(&mut registry),
            wieldable(&mut registry),
            wieldable(&mut registry),
        ];
        let pawn = pawn_with(
            &mut registry,
            &[(0, items[0]), (2, items[1]), (3, items[2])],
            3,
            None,
        );

        assert_eq!(release_wieldable(&mut registry, pawn, 0), Some(items[0]));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.wieldables[0], None);
        assert_eq!(inventory.active_slot, 3);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
    }

    #[test]
    fn release_non_active_slot_keeps_active_and_an_unrelated_switch_in_flight() {
        let mut registry = EntityRegistry::new();
        let released = wieldable(&mut registry);
        let outgoing = lowering_wieldable(&mut registry);
        let target = wieldable(&mut registry);
        let pawn = pawn_with(
            &mut registry,
            &[(0, released), (2, outgoing), (3, target)],
            2,
            Some((2, 3)),
        );

        assert_eq!(release_wieldable(&mut registry, pawn, 0), Some(released));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 2);
        assert_eq!(inventory.switch_target, Some(3));
        assert_eq!(inventory.switch_origin, Some(2));
        let outgoing = registry.get_component::<WeaponComponent>(outgoing).unwrap();
        assert_eq!(outgoing.state, WieldableState::Lowering);
        assert_eq!(outgoing.state_remaining_ms, 40);
    }

    #[test]
    fn release_non_active_origin_slot_clears_only_the_origin() {
        let mut registry = EntityRegistry::new();
        let origin = wieldable(&mut registry);
        let active = wieldable(&mut registry);
        let pawn = pawn_with(&mut registry, &[(0, origin), (2, active)], 2, None);
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.switch_origin = Some(0);
        registry.set_component(pawn, inventory).unwrap();

        assert_eq!(release_wieldable(&mut registry, pawn, 0), Some(origin));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 2);
        assert_eq!(inventory.switch_origin, None);
    }

    #[test]
    fn release_active_slot_selects_the_live_switch_target_in_idle_and_ends_the_switch() {
        let mut registry = EntityRegistry::new();
        let lowest = wieldable(&mut registry);
        let outgoing = lowering_wieldable(&mut registry);
        let target = wieldable(&mut registry);
        let pawn = pawn_with(
            &mut registry,
            &[(0, lowest), (2, outgoing), (3, target)],
            2,
            Some((2, 3)),
        );

        assert_eq!(release_wieldable(&mut registry, pawn, 2), Some(outgoing));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 3, "the target, not the lowest slot");
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
        let target = registry.get_component::<WeaponComponent>(target).unwrap();
        assert_eq!(target.state, WieldableState::Idle, "a drop starts no raise");
    }

    #[test]
    fn release_active_slot_with_a_dead_switch_target_falls_back_to_the_lowest_slot() {
        let mut registry = EntityRegistry::new();
        let lowest = wieldable(&mut registry);
        let outgoing = lowering_wieldable(&mut registry);
        // Slot 3 is the declared target but holds nothing.
        let pawn = pawn_with(
            &mut registry,
            &[(1, lowest), (2, outgoing)],
            2,
            Some((2, 3)),
        );

        assert_eq!(release_wieldable(&mut registry, pawn, 2), Some(outgoing));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 1);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
    }

    #[test]
    fn release_switch_target_mid_lower_returns_the_lowering_weapon_to_idle() {
        let mut registry = EntityRegistry::new();
        let outgoing = lowering_wieldable(&mut registry);
        let target = wieldable(&mut registry);
        let pawn = pawn_with(
            &mut registry,
            &[(0, outgoing), (1, target)],
            0,
            Some((0, 1)),
        );

        assert_eq!(release_wieldable(&mut registry, pawn, 1), Some(target));

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 0);
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
        let outgoing = registry.get_component::<WeaponComponent>(outgoing).unwrap();
        assert_eq!(outgoing.state, WieldableState::Idle);
        assert_eq!(outgoing.state_total_ms, 0);
        assert_eq!(outgoing.state_remaining_ms, 0);
    }

    #[test]
    fn released_mid_transition_weapon_is_idle_for_the_next_holder() {
        for state in [WieldableState::Lowering, WieldableState::Raising] {
            let mut registry = EntityRegistry::new();
            let item = wieldable(&mut registry);
            let mut weapon = registry
                .get_component::<WeaponComponent>(item)
                .unwrap()
                .clone();
            weapon.state = state;
            weapon.state_total_ms = 100;
            weapon.state_remaining_ms = 40;
            weapon.primary_press_held_over_gate = true;
            registry.set_component(item, weapon).unwrap();
            let dropper = pawn_with(&mut registry, &[(0, item)], 0, None);

            assert_eq!(release_wieldable(&mut registry, dropper, 0), Some(item));

            let released = registry.get_component::<WeaponComponent>(item).unwrap();
            assert_eq!(released.state, WieldableState::Idle);
            assert_eq!(released.state_remaining_ms, 0);
            assert_eq!(released.state_total_ms, 0);
            assert!(!released.primary_press_held_over_gate);

            // A second pawn with an empty inventory picks it up as its active weapon.
            let picker = registry.spawn(Transform::default());
            registry
                .set_component(picker, Inventory::default())
                .unwrap();
            assert!(acquire_wieldable_at(&mut registry, picker, 1, item));
            let inventory = registry.get_component::<Inventory>(picker).unwrap();
            assert_eq!(inventory.active_wieldable(), Some(item));
            assert_eq!(
                registry
                    .get_component::<WeaponComponent>(item)
                    .unwrap()
                    .state,
                WieldableState::Idle
            );
        }
    }

    #[test]
    fn release_last_wieldable_leaves_slot_zero_active() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let item = wieldable(&mut registry);
        let mut inventory = Inventory::default();
        inventory.wieldables[2] = Some(item);
        inventory.active_slot = 2;
        registry.set_component(pawn, inventory).unwrap();

        assert_eq!(release_wieldable(&mut registry, pawn, 2), Some(item));
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 0);
        assert_eq!(inventory.wieldables, [None; WIELDABLE_SLOT_CAPACITY]);
    }

    // Regression: authored loadout composition left touchable weapons registered
    // as world items at their stale player-spawn transform.
    #[test]
    fn authored_loadout_strips_world_item_components_from_held_wieldable() {
        let mut pawn_descriptor = pawn_descriptor();
        pawn_descriptor.inventory = Some(postretro_entities::InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: vec![
                "droppable_pistol".to_string(),
                "droppable_pistol".to_string(),
            ],
            slots: None,
            when_full: Default::default(),
        });
        let mut weapon_descriptor = weapon_descriptor("droppable_pistol", "cells", 6, 20);
        weapon_descriptor.touchable = Some(TouchableDescriptor {
            mode: TouchMode::Auto,
            radius: 1.0,
            ..TouchableDescriptor::default()
        });
        weapon_descriptor.mesh = Some(MeshDescriptor {
            model: "models/pistol_world.gltf".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        });
        weapon_descriptor.health = Some(
            postretro_scripting_core::data_descriptors::HealthDescriptor {
                max: 80.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            },
        );
        let descriptors = [pawn_descriptor.clone(), weapon_descriptor];
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());

        let _ = compose_wieldable_inventory(
            &mut registry,
            pawn,
            &pawn_descriptor,
            &placement(),
            &descriptors,
            None,
        );

        let held = registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0]
            .expect("authored loadout materializes");
        use postretro_entities::components::health::HealthComponent;
        use postretro_entities::provenance::DescriptorProvenance;
        for (slot, item) in registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .into_iter()
            .enumerate()
            .filter_map(|(slot, item)| item.map(|item| (slot, item)))
        {
            assert_eq!(registry.inventory_owner(item), Some((pawn, slot)));
            assert_eq!(
                registry
                    .get_component::<DescriptorProvenance>(item)
                    .unwrap()
                    .spawn_path,
                DescriptorSpawnPath::DefaultWeapon
            );
            assert!(
                (registry
                    .get_component::<HealthComponent>(item)
                    .unwrap()
                    .current
                    - 80.0)
                    .abs()
                    < f32::EPSILON
            );
            assert!(!crate::scripting_systems::health::is_damage_target_eligible(&registry, item));
        }
        assert!(registry.get_component::<MeshComponent>(held).is_err());
        assert!(
            registry.get_component::<TouchableComponent>(held).is_err(),
            "held loadout instance is not a host world item"
        );
    }

    #[test]
    fn inventory_slot_fills_are_limited_to_composition_and_acquisition_chokepoints() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let crates_dir = workspace_root.join("crates");
        let mut fill_sites = Vec::new();
        collect_slot_fill_sites(&crates_dir, &crates_dir, &mut fill_sites);
        fill_sites.sort();

        assert_eq!(
            fill_sites,
            vec![
                PathBuf::from("sim/src/scripting/builtins/wieldable_inventory.rs"),
                PathBuf::from("sim/src/scripting/builtins/wieldable_inventory.rs"),
            ],
            "live inventory slot fills must route through composition or acquire_wieldable_at"
        );
    }

    fn collect_slot_fill_sites(root: &Path, path: &Path, fill_sites: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };

        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                collect_slot_fill_sites(root, &path, fill_sites);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !is_test_source_file(root, &path)
            {
                let Ok(source) = fs::read_to_string(&path) else {
                    continue;
                };
                let production_source = mask_test_only_blocks(&source);
                let relative_path = path.strip_prefix(root).map(PathBuf::from).unwrap_or(path);
                for _ in 0..inventory_slot_fill_count(&production_source) {
                    fill_sites.push(relative_path.clone());
                }
            }
        }
    }

    fn is_test_source_file(root: &Path, path: &Path) -> bool {
        let Ok(relative_path) = path.strip_prefix(root) else {
            return false;
        };
        let is_in_integration_tests = relative_path
            .components()
            .any(|component| component.as_os_str() == "tests");
        let is_test_harness = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| {
                // A `tests.rs` file is the body of a `#[cfg(test)] mod tests;`
                // declared by its parent module, so it only compiles for tests.
                stem == "tests"
                    || stem.ends_with("_test")
                    || stem.ends_with("_tests")
                    || stem.ends_with("_test_fixtures")
                    || stem.ends_with("_harness")
            });

        is_in_integration_tests || is_test_harness
    }

    fn inventory_slot_fill_count(source: &str) -> usize {
        let mut count = 0;
        let mut rest = source;
        while let Some(offset) = rest.find(".wieldables[") {
            let after_open = &rest[offset + ".wieldables[".len()..];
            let Some(close) = after_open.find(']') else {
                break;
            };
            let after_slot = after_open[close + 1..].trim_start();
            if after_slot.starts_with("= Some(") {
                count += 1;
            }
            rest = after_open;
        }
        count
    }

    fn mask_test_only_blocks(source: &str) -> String {
        let mut masked = mask_comments_and_string_literals(source);
        let mut search_start = 0;

        while let Some(attribute_offset) = masked[search_start..].find("#[cfg(test)]") {
            let attribute_start = search_start + attribute_offset;
            let Some(body_start) = masked[attribute_start..].find('{') else {
                break;
            };
            let body_start = attribute_start + body_start;
            let Some(body_end) = matching_brace_end(&masked, body_start) else {
                break;
            };
            masked.replace_range(
                attribute_start..body_end,
                &" ".repeat(body_end - attribute_start),
            );
            search_start = body_end;
        }

        masked
    }

    fn matching_brace_end(source: &str, opening_brace: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (offset, byte) in source[opening_brace..].bytes().enumerate() {
            match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(opening_brace + offset + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn mask_comments_and_string_literals(source: &str) -> String {
        let mut masked = String::with_capacity(source.len());
        let mut chars = source.char_indices().peekable();
        let mut block_comment_depth = 0usize;
        let mut in_line_comment = false;
        let mut in_string = false;
        let mut string_escape = false;
        let mut raw_string_hashes: Option<usize> = None;
        let mut character_literal_closing_offset: Option<usize> = None;

        while let Some((index, ch)) = chars.next() {
            let next = chars.peek().map(|(_, next)| *next);
            if in_line_comment {
                if ch == '\n' {
                    in_line_comment = false;
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }
            if block_comment_depth > 0 {
                if ch == '/' && next == Some('*') {
                    block_comment_depth += 1;
                    push_masked_char(&mut masked, ch);
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                } else if ch == '*' && next == Some('/') {
                    block_comment_depth -= 1;
                    push_masked_char(&mut masked, ch);
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                } else if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }
            if let Some(hash_count) = raw_string_hashes {
                if raw_string_closes(source, index, hash_count) {
                    raw_string_hashes = None;
                    push_masked_char(&mut masked, ch);
                    for _ in 0..hash_count {
                        if let Some((_, next_ch)) = chars.next() {
                            push_masked_char(&mut masked, next_ch);
                        }
                    }
                } else if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                continue;
            }
            if let Some(end) = character_literal_closing_offset {
                push_masked_char(&mut masked, ch);
                if index == end {
                    character_literal_closing_offset = None;
                }
                continue;
            }
            if in_string {
                if ch == '\n' {
                    masked.push('\n');
                } else {
                    push_masked_char(&mut masked, ch);
                }
                if string_escape {
                    string_escape = false;
                } else if ch == '\\' {
                    string_escape = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '/' && next == Some('/') {
                in_line_comment = true;
                push_masked_char(&mut masked, ch);
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if ch == '/' && next == Some('*') {
                block_comment_depth = 1;
                push_masked_char(&mut masked, ch);
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if let Some(hash_count) = raw_string_start(source, index) {
                raw_string_hashes = Some(hash_count);
                push_masked_char(&mut masked, ch);
                for _ in 0..hash_count {
                    if let Some((_, next_ch)) = chars.next() {
                        push_masked_char(&mut masked, next_ch);
                    }
                }
                if let Some((_, next_ch)) = chars.next() {
                    push_masked_char(&mut masked, next_ch);
                }
            } else if ch == '"' {
                in_string = true;
                string_escape = false;
                push_masked_char(&mut masked, ch);
            } else if ch == '\''
                && let Some(end) = character_literal_end(source, index)
            {
                character_literal_closing_offset = Some(end);
                push_masked_char(&mut masked, ch);
            } else {
                masked.push(ch);
            }
        }
        masked
    }

    fn push_masked_char(masked: &mut String, ch: char) {
        for _ in 0..ch.len_utf8() {
            masked.push(' ');
        }
    }

    fn raw_string_start(source: &str, index: usize) -> Option<usize> {
        let rest = source.get(index..)?;
        let mut chars = rest.chars();
        if chars.next()? != 'r' {
            return None;
        }
        let mut hash_count = 0usize;
        for ch in chars {
            match ch {
                '#' => hash_count += 1,
                '"' => return Some(hash_count),
                _ => return None,
            }
        }
        None
    }

    fn raw_string_closes(source: &str, index: usize, hash_count: usize) -> bool {
        let Some(rest) = source.get(index..) else {
            return false;
        };
        rest.starts_with('"') && rest[1..].starts_with(&"#".repeat(hash_count))
    }

    fn character_literal_end(source: &str, index: usize) -> Option<usize> {
        let rest = source.get(index..)?;
        let mut chars = rest.char_indices();
        if chars.next()?.1 != '\'' {
            return None;
        }
        let (_, first) = chars.next()?;
        if first == '\\' {
            for (offset, ch) in chars {
                if ch == '\'' {
                    return Some(index + offset);
                }
                if ch == '\n' {
                    return None;
                }
            }
            return None;
        }
        let (offset, closing) = chars.next()?;
        (closing == '\'').then_some(index + offset)
    }

    #[test]
    fn carried_loadout_overrides_defaults_and_restores_exact_weapon_state() {
        let pawn_descriptor = pawn_descriptor();
        let descriptors = [
            pawn_descriptor.clone(),
            weapon_descriptor("pistol", "shells", 8, 50),
            weapon_descriptor("launcher", "rockets", 4, 12),
        ];
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut carried = CarriedState {
            active_slot: 2,
            ..Default::default()
        };
        carried.wieldables[1] = Some("pistol".to_string());
        carried.wieldables[2] = Some("launcher".to_string());
        carried.magazines[1] = Some(3);
        carried.magazines[2] = Some(3);
        carried.reserve.set_exact("shells", 11);
        carried.reserve.set_exact("rockets", 0);
        carried.reserve.set_exact("cells", 23);

        let active = compose_wieldable_inventory(
            &mut registry,
            pawn,
            &pawn_descriptor,
            &placement(),
            &descriptors,
            Some(&carried),
        );

        let inventory = registry
            .get_component::<Inventory>(pawn)
            .expect("carried loadout materializes an inventory");
        assert_eq!(inventory.active_slot, 2);
        let pistol = inventory.wieldables[1].expect("carried slot materializes pistol");
        let launcher = inventory.wieldables[2].expect("carried slot materializes launcher");
        assert_eq!(active, Some(launcher));
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(pistol)
                .expect("pistol component materialized")
                .magazine,
            3
        );
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(launcher)
                .expect("launcher component materialized")
                .magazine,
            3
        );
        let reserve = registry
            .get_component::<AmmoReserve>(pawn)
            .expect("carried reserve materialized");
        assert_eq!(reserve.available("shells"), 11);
        assert_eq!(reserve.available("rockets"), 0);
        assert_eq!(reserve.available("cells"), 23);
        assert!(
            reserve
                .balances()
                .any(|(ammo_type, amount)| ammo_type == "rockets" && amount == 0),
            "zero carried balances remain explicitly represented"
        );
    }

    // L6: a carried mode restores by name. An unlisted name, or none on a modal
    // weapon, falls back to the default with one warning for that slot; a
    // modeless weapon carrying none restores silently.
    #[test]
    fn unlisted_carried_mode_falls_back_with_one_warning() {
        let pawn_descriptor = pawn_descriptor();
        let mut selector = weapon_descriptor("selector", "rounds", 8, 0);
        let weapon = selector.weapon.as_mut().unwrap();
        weapon.modes = serde_json::from_value(serde_json::json!([
            { "name": "semi" },
            { "name": "burst" },
            { "name": "long", "rangeScale": 2.0 },
        ]))
        .unwrap();
        weapon.default_mode = Some("long".to_string());
        let descriptors = [
            pawn_descriptor.clone(),
            selector,
            weapon_descriptor("pistol", "shells", 8, 0),
        ];
        let mut carried = CarriedState::default();
        for wieldable in &mut carried.wieldables[..3] {
            *wieldable = Some("selector".to_string());
        }
        carried.wieldables[3] = Some("pistol".to_string());
        carried.modes[0] = Some("gone".to_string());
        carried.modes[2] = Some("burst".to_string());
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let capture = postretro_test_log_capture::LogCapture::start();

        compose_wieldable_inventory(
            &mut registry,
            pawn,
            &pawn_descriptor,
            &placement(),
            &descriptors,
            Some(&carried),
        );

        let inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        let mode = |slot: usize| {
            let weapon = registry
                .get_component::<WeaponComponent>(inventory.wieldables[slot].unwrap())
                .unwrap();
            weapon
                .attack_mode(weapon.applied_mode)
                .map(|(_, mode)| mode.name.to_string())
        };
        assert_eq!(
            mode(0).as_deref(),
            Some("long"),
            "an unlisted name falls back"
        );
        assert_eq!(
            mode(1).as_deref(),
            Some("long"),
            "a missing name falls back"
        );
        assert_eq!(mode(2).as_deref(), Some("burst"), "a listed name restores");
        assert_eq!(mode(3), None, "a modeless weapon holds no mode");
        capture.assert_logged_once(
            log::Level::Warn,
            "`selector` does not list carried attack mode `gone`; falling back to the default mode",
        );
        capture.assert_logged_once(
            log::Level::Warn,
            "`selector` carries no attack mode; falling back to the default mode",
        );
        assert_eq!(
            capture
                .records()
                .iter()
                .filter(|record| record.level == log::Level::Warn)
                .count(),
            2,
            "one warning per falling-back slot: {:?}",
            capture.records()
        );
    }

    // Regression: an active index absent from the new loadout spawned empty-handed.
    #[test]
    fn carried_missing_active_slot_falls_back_to_first_materialized_weapon() {
        let pawn_descriptor = pawn_descriptor();
        let descriptors = [
            pawn_descriptor.clone(),
            weapon_descriptor("pistol", "shells", 8, 50),
        ];
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let mut carried = CarriedState {
            active_slot: 2,
            ..Default::default()
        };
        carried.wieldables[1] = Some("pistol".to_string());
        carried.wieldables[2] = Some("missing_weapon".to_string());

        let active = compose_wieldable_inventory(
            &mut registry,
            pawn,
            &pawn_descriptor,
            &placement(),
            &descriptors,
            Some(&carried),
        );

        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 1);
        assert_eq!(active, inventory.wieldables[1]);
    }
}
