use glam::Vec3;
use postretro_entities::components::inventory::{Inventory, WIELDABLE_SLOT_CAPACITY};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{
    AmmoReserve, ComponentKind, DeferredEffectComponent, EntityRegistry, TouchMode, Transform,
};

use super::*;

#[test]
fn auto_touch_acquires_and_removes_world_item_components() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let deferred = registry.deferred_effect_mut(item).unwrap();
    deferred.pending.push(postretro_entities::PendingEffect {
        kind: postretro_entities::DeferredEffectKind::SetHealth(1.0),
        remaining_us: 100,
    });
    deferred.overflow_reported = true;
    let mut system = TouchSystem::default();

    let repointed = tick(
        &mut system,
        &mut registry,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
    );

    assert_eq!(repointed, vec![pawn]);
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item)
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap()
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Mesh)
            .unwrap()
    );
    let deferred = registry
        .get_component::<DeferredEffectComponent>(item)
        .unwrap();
    assert!(deferred.pending.is_empty());
    assert!(!deferred.overflow_reported);
    assert!(!deferred.inert);
    assert!(system.prompts.is_empty());
}

// Production change this catches: a player who takes an item the level holds
// still, or one who stood in it all along and never gets it.
#[test]
fn a_held_item_is_picked_up_once_the_level_is_let_go() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let mut system = TouchSystem::default();
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let in_hand = |registry: &EntityRegistry| {
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0]
    };

    registry.hold_level();
    for _ in 0..2 {
        assert!(tick(&mut system, &mut registry, &players, &[]).is_empty());
    }
    assert_eq!(in_hand(&registry), None);

    registry.release_level_hold();
    assert_eq!(tick(&mut system, &mut registry, &players, &[]), [pawn]);
    assert_eq!(in_hand(&registry), Some(item));
}

#[test]
fn simultaneous_auto_contest_prefers_nearest_then_lower_player_id_deterministically() {
    let mut registry = EntityRegistry::new();
    let farther = spawn_player(&mut registry, Vec3::new(-0.6, 0.0, 0.0));
    let nearer = spawn_player(&mut registry, Vec3::new(0.1, 0.0, 0.0));
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let mut system = TouchSystem::default();

    tick(
        &mut system,
        &mut registry,
        &players(&[
            (PlayerId::Remote(3), farther),
            (PlayerId::Remote(7), nearer),
        ]),
        &[],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(nearer)
            .unwrap()
            .wieldables[0],
        Some(item),
        "the nearest contestant wins even when it has the higher PlayerId"
    );
    assert!(
        registry
            .get_component::<Inventory>(farther)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none)
    );

    for player_order_is_reversed in [false, true] {
        let mut registry = EntityRegistry::new();
        let lower_id = spawn_player(&mut registry, Vec3::new(-0.25, 0.0, 0.0));
        let higher_id = spawn_player(&mut registry, Vec3::new(0.25, 0.0, 0.0));
        let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
        let mut system = TouchSystem::default();
        let mut players = players(&[
            (PlayerId::Remote(3), lower_id),
            (PlayerId::Remote(7), higher_id),
        ]);
        if player_order_is_reversed {
            players.reverse();
        }

        tick(&mut system, &mut registry, &players, &[]);

        assert_eq!(
            registry
                .get_component::<Inventory>(lower_id)
                .unwrap()
                .wieldables[0],
            Some(item),
            "an equal-distance contest resolves to the lower PlayerId regardless of input order"
        );
        assert!(
            registry
                .get_component::<Inventory>(higher_id)
                .unwrap()
                .wieldables
                .iter()
                .all(Option::is_none)
        );
    }
}

#[test]
fn duplicate_or_full_press_item_is_not_prompt_eligible() {
    let mut registry = EntityRegistry::new();
    let duplicate_owner = spawn_player(&mut registry, Vec3::ZERO);
    let full_owner = spawn_player(&mut registry, Vec3::new(5.0, 0.0, 0.0));
    let owned = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 0.0, 0.0),
        TouchMode::Auto,
        7,
    );
    let duplicate = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Press, 7);
    let full = spawn_item(
        &mut registry,
        "plasma",
        Vec3::new(5.0, 0.0, 0.0),
        TouchMode::Press,
        7,
    );
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(owned);
    registry.set_component(duplicate_owner, inventory).unwrap();
    let full_slots = std::array::from_fn(|_| {
        Some(spawn_item(
            &mut registry,
            "filler",
            Vec3::new(20.0, 0.0, 0.0),
            TouchMode::Auto,
            1,
        ))
    });
    registry
        .set_component(
            full_owner,
            Inventory {
                wieldables: full_slots,
                ..Inventory::default()
            },
        )
        .unwrap();
    let mut system = TouchSystem::default();

    tick(
        &mut system,
        &mut registry,
        &players(&[
            (PlayerId::Local(duplicate_owner), duplicate_owner),
            (PlayerId::Remote(9), full_owner),
        ]),
        &[],
    );

    assert!(system.prompts.is_empty());
    assert!(
        registry
            .has_component_kind(duplicate, ComponentKind::Touchable)
            .unwrap()
    );
    assert!(
        registry
            .has_component_kind(full, ComponentKind::Touchable)
            .unwrap()
    );
}

#[test]
fn policy_seam_receives_world_facts_and_can_acquire_duplicate() {
    let _guard = facts_test_guard().lock().unwrap();
    observed_facts().lock().unwrap().clear();

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let owned = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 0.0, 0.0),
        TouchMode::Auto,
        3,
    );
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(owned);
    registry.set_component(pawn, inventory).unwrap();
    let mut reserve = AmmoReserve::default();
    reserve.credit("cells", 11);
    registry.set_component(pawn, reserve).unwrap();
    let mut system = TouchSystem {
        policy: record_and_acquire,
        ..TouchSystem::default()
    };

    tick(
        &mut system,
        &mut registry,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[1],
        Some(item)
    );
    assert_eq!(
        observed_facts().lock().unwrap().as_slice(),
        &[TouchFacts {
            owned_count: 1,
            free_slots: 9,
            magazine: 7,
            reserve: 11,
            pressed: true,
        }]
    );
}

#[test]
fn auto_items_resolve_in_entity_id_order_and_later_items_see_the_filled_slot() {
    let _guard = facts_test_guard().lock().unwrap();
    observed_facts().lock().unwrap().clear();

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let lower_id_item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let higher_id_item = spawn_item(&mut registry, "plasma", Vec3::ZERO, TouchMode::Auto, 4);
    let mut inventory = Inventory {
        max_slots: WIELDABLE_SLOT_CAPACITY as u8,
        ..Inventory::default()
    };
    for slot in &mut inventory.wieldables[..WIELDABLE_SLOT_CAPACITY - 1] {
        *slot = Some(spawn_item(
            &mut registry,
            "filler",
            Vec3::new(10.0, 0.0, 0.0),
            TouchMode::Auto,
            1,
        ));
    }
    registry.set_component(pawn, inventory).unwrap();
    let mut system = TouchSystem {
        policy: record_and_apply_default,
        ..TouchSystem::default()
    };

    tick(
        &mut system,
        &mut registry,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[WIELDABLE_SLOT_CAPACITY - 1],
        Some(lower_id_item),
        "the lower EntityId consumes the final free slot"
    );
    assert!(
        registry
            .has_component_kind(higher_id_item, ComponentKind::Touchable)
            .unwrap(),
        "the later item remains a world item after its policy declines the full inventory"
    );
    assert_eq!(
        observed_facts()
            .lock()
            .unwrap()
            .iter()
            .map(|facts| facts.free_slots)
            .collect::<Vec<_>>(),
        vec![1, 0],
        "the second policy evaluation observes the mutation from the lower EntityId item"
    );
}

#[test]
fn press_prompts_until_claim_and_only_claimed_item_is_acquired() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let near = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(0.1, 0.0, 0.0),
        TouchMode::Press,
        7,
    );
    let far = spawn_item(
        &mut registry,
        "plasma",
        Vec3::new(0.8, 0.0, 0.0),
        TouchMode::Press,
        7,
    );
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick(&mut system, &mut registry, &players, &[]);
    assert_eq!(
        system.prompts,
        vec![(PlayerId::Local(pawn), near), (PlayerId::Local(pawn), far)]
    );

    tick(
        &mut system,
        &mut registry,
        &players,
        &[(PlayerId::Local(pawn), true)],
    );
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(near)
    );
    assert_eq!(system.prompts, vec![(PlayerId::Local(pawn), far)]);
}

#[test]
fn press_claim_tie_prefers_the_lower_item_entity_id() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let lower_id_item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(-0.25, 0.0, 0.0),
        TouchMode::Press,
        7,
    );
    let higher_id_item = spawn_item(
        &mut registry,
        "plasma",
        Vec3::new(0.25, 0.0, 0.0),
        TouchMode::Press,
        7,
    );
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick(
        &mut system,
        &mut registry,
        &players,
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(lower_id_item),
        "one press claims only the lower EntityId of equal-distance items"
    );
    assert!(
        registry
            .has_component_kind(higher_id_item, ComponentKind::Touchable)
            .unwrap()
    );
}

#[test]
fn touch_tick_applies_a_latched_press_and_clears_the_prompt() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Press, 7);
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick(&mut system, &mut registry, &players, &[]);
    assert_eq!(system.prompts, vec![(PlayerId::Local(pawn), item)]);

    tick(
        &mut system,
        &mut registry,
        &players,
        &[(PlayerId::Local(pawn), true)],
    );
    tick(&mut system, &mut registry, &players, &[]);

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "the pending Use edge claims the prompt on the first tick of the later frame"
    );
}

#[test]
fn auto_enter_applies_once_across_two_fixed_ticks_in_one_frame() {
    let _guard = facts_test_guard().lock().unwrap();
    observed_facts().lock().unwrap().clear();

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem {
        policy: record_and_acquire,
        ..TouchSystem::default()
    };

    tick(&mut system, &mut registry, &players, &[]);
    tick(&mut system, &mut registry, &players, &[]);

    assert_eq!(
        observed_facts().lock().unwrap().len(),
        1,
        "the second fixed tick sees sustained overlap, not a fresh auto touch"
    );
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item)
    );
}

#[test]
fn no_effect_policy_evaluates_once_per_unbroken_overlap_without_refire() {
    let _guard = facts_test_guard().lock().unwrap();
    observed_facts().lock().unwrap().clear();

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem {
        policy: record_no_effect,
        ..TouchSystem::default()
    };

    tick(&mut system, &mut registry, &players, &[]);
    tick(&mut system, &mut registry, &players, &[]);

    assert_eq!(observed_facts().lock().unwrap().len(), 2);
    assert!(
        registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap()
    );
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none)
    );
}

#[test]
fn acquisition_purges_queued_despawn_but_the_held_weapon_admits_later_deferred_effects() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 7);
    crate::impact_effects::despawn(&mut registry, item, Some(0.0));
    assert_eq!(
        registry
            .get_component::<DeferredEffectComponent>(item)
            .unwrap()
            .pending
            .len(),
        1,
        "the script-side deferred despawn is queued before pickup"
    );
    let mut system = TouchSystem::default();

    tick(
        &mut system,
        &mut registry,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
    );

    assert!(
        registry.exists(item),
        "pickup preserves the weapon instance"
    );
    assert!(registry.get_component::<WeaponComponent>(item).is_ok());
    let effects = registry
        .get_component::<DeferredEffectComponent>(item)
        .unwrap();
    assert!(
        effects.pending.is_empty(),
        "pickup purges the queued despawn"
    );
    assert!(
        !effects.inert,
        "pickup is not a terminal lifecycle transition"
    );

    crate::impact_effects::despawn(&mut registry, item, Some(0.0));
    crate::impact_effects::tick_deferred_effects(&mut registry, 1.0 / 60.0);
    assert!(
        registry.is_marked_for_end_of_frame_removal(item).unwrap(),
        "a later deferred despawn is admitted and runs against the held weapon"
    );
    assert_eq!(registry.inventory_owner(item), Some((pawn, 0)));
    let mut removed = Vec::new();
    crate::impact_effects::run_end_of_frame_removal_pass(&mut registry, |removal| {
        removed.push(removal.entity);
    });
    assert_eq!(removed, [item]);
    assert!(!registry.exists(item));
    assert_eq!(registry.inventory_owner(item), None);
    assert!(registry.exists(pawn));
    // The next tick's existing liveness normalization repairs selection;
    // removal does not invent a new ownership-specific selection policy.
    let (inventory, _) =
        crate::sim::weapon_stage::normalize_inventory_liveness(&mut registry, pawn)
            .expect("the holder survives its auxiliary's scripted removal");
    assert!(inventory.wieldables.iter().all(Option::is_none));
    assert_eq!(inventory.active_slot, 0);
    let reused = registry.spawn(Transform::default());
    assert_ne!(reused, item);
    assert!(!registry.is_inventory_owned(reused));
}

#[test]
fn marked_item_is_skipped_and_prunes_occupancy() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Press,
        7,
    );
    held_item(&mut registry, pawn, item);
    let descriptors = [drop_descriptor("ion", TouchMode::Press, 1.0)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    assert!(
        system
            .occupants
            .get(&item)
            .unwrap()
            .contains(&PlayerId::Local(pawn))
    );

    registry.mark_for_end_of_frame_removal(item).unwrap();
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );

    assert!(!system.occupants.contains_key(&item));
    assert!(system.prompts.is_empty());
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none)
    );
}

#[test]
fn sphere_capsule_helpers_match_vertical_axis_geometry() {
    assert!(sphere_overlaps_capsule(
        Vec3::new(0.0, 1.5, 0.0),
        0.5,
        Vec3::ZERO,
        0.5,
        1.0,
    ));
    assert!(!sphere_overlaps_capsule(
        Vec3::new(0.0, 2.1, 0.0),
        0.5,
        Vec3::ZERO,
        0.5,
        1.0,
    ));
    assert!(
        (sphere_capsule_distance_squared(Vec3::new(3.0, 0.0, 4.0), Vec3::ZERO, 1.0) - 25.0).abs()
            < 1.0e-6
    );
}
