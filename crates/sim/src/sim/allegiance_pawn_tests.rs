// Player pawns and player-faction NPCs under the allegiance gate: every pawn
// spawn path writes `@postretro.player`, so a teammate's hits read the
// player → player row and an impact's sentiment step reaches each pawn; an
// NPC that joins the player faction stays an NPC; a body without player
// movement on a player spawn path is no pawn and takes a placement's faction.
// See: context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_combat_model::CarriedState;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, EntityId, EntityRegistry, FactionDescriptor, FactionRegistry,
    FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor, FriendlyFireRowDescriptor, GroupKind,
    GroupTarget, ImpactEventDescriptor, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    PLAYER_FACTION_NAME, ScriptCtx, Transform,
};
use postretro_foundation::{
    HealthDescriptor, HitboxDescriptor, PlayerMovementDescriptor, SharedMovementParams,
};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;
use postretro_scripting_core::group_resolution::resolve_group;
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use serde_json::json;

use super::allegiance::{entity_faction, spawn_faction};
use super::allegiance_producer_tests::{advance, launch_rocket};
use super::allegiance_tests::{ROCKET_DAMAGE, set_faction, wall_behind_the_target};
use super::tests::{trigger_movement, weapon_component};
use super::weapon_stage::{
    apply_authorized_weapon_impact_damage, run_local_weapon_command_with_content,
};
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::impact_policy::ImpactPolicyRuntime;
use crate::scripting::builtins::data_archetype::{
    PLAYER_START_CLASSNAME, apply_data_archetype_dispatch,
    spawn_from_player_starts_with_carried_loadout,
};
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout;
use crate::scripting::map_entity::MapEntity;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::{
    ActivationOutcome, DamagePayload, FireButtonState, WeaponFireCommand, WeaponImpact,
};

/// The teammate hitscan's damage, from `weapon_component`.
const HITSCAN_DAMAGE: f32 = 10.0;
const PELLETS: u32 = 8;

fn pawn_descriptor() -> EntityTypeDescriptor {
    let movement = trigger_movement();
    let mut descriptor = behavior_enemy_descriptor("player");
    descriptor.mesh = None;
    descriptor.behavior = None;
    descriptor.movement = Some(PlayerMovementDescriptor {
        capsule: movement.capsule,
        ground: movement.ground_params,
        air: movement.air,
        fall: movement.fall,
        dash: movement.dash,
        crouch: movement.crouch,
        slide: movement.slide,
        swim: movement.swim,
        vault: movement.vault,
        view_feel: movement.view_feel,
        sounds: movement.sounds,
        shared: SharedMovementParams {
            slopes: movement.slopes,
            knockback: movement.knockback,
            spacing_radius: movement.spacing_radius,
        },
        forgiveness: None,
        stuck_stop_enabled: movement.stuck_stop_enabled,
        stuck_stop_threshold: movement.stuck_stop_threshold,
    });
    descriptor.health = Some(HealthDescriptor {
        max: 100.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [0.5, 1.0, 0.5],
            offset: None,
        }),
        ..Default::default()
    });
    descriptor
}

fn start() -> MapEntity {
    placement(PLAYER_START_CLASSNAME, &[])
}

/// The host's own pawn and a joining client's net-slot pawn, spawned through
/// the production spawn paths. `carried` is what a level change carries into
/// the next level's spawn.
fn spawn_pawns(registry: &mut EntityRegistry, carried: Option<&CarriedState>) -> [EntityId; 2] {
    let descriptors = [pawn_descriptor()];
    let host = spawn_from_player_starts_with_carried_loadout(
        &[start()],
        &descriptors,
        registry,
        None,
        carried,
    )
    .expect("the host pawn spawns")
    .pawn;
    let slot =
        spawn_net_slot_pawn_with_carried_loadout(&start(), &descriptors, registry, None, carried)
            .expect("the net-slot pawn spawns");
    [host, slot]
}

fn place(registry: &mut EntityRegistry, entity: EntityId, position: Vec3) {
    registry
        .set_component(
            entity,
            Transform {
                position,
                ..Transform::default()
            },
        )
        .expect("the entity is live");
}

fn health(registry: &EntityRegistry, entity: EntityId) -> f32 {
    registry
        .get_component::<HealthComponent>(entity)
        .expect("the entity keeps its health")
        .current
}

fn heal_fully(registry: &mut EntityRegistry, entity: EntityId) {
    let mut component = registry
        .get_component::<HealthComponent>(entity)
        .expect("the entity keeps its health")
        .clone();
    component.current = component.max;
    registry.set_component(entity, component).unwrap();
}

/// The engine's rows, or a player → player row of 1.
fn table(teammates_hurt: bool) -> FactionRegistry {
    let rows = teammates_hurt.then(|| FriendlyFireDescriptor {
        from_faction: PLAYER_FACTION_NAME.to_string(),
        to_faction: PLAYER_FACTION_NAME.to_string(),
        row: FriendlyFireRowDescriptor::damage(1.0),
    });
    FactionRegistry::default()
        .with_friendly_fire(
            Vec::from_iter(rows),
            &FriendlyFireDefaultsDescriptor::default(),
        )
        .expect("the player row is valid")
}

/// One hitscan of `pellets` pellets from `shooter` at the origin down -Z.
fn teammate_hitscan(
    registry: &Rc<RefCell<EntityRegistry>>,
    factions: &FactionRegistry,
    shooter: EntityId,
    pellets: u32,
) {
    {
        let mut registry = registry.borrow_mut();
        let weapon = registry.spawn(Transform::default());
        let mut component = weapon_component("weapon.test.teammate");
        component.pellet_count = pellets;
        registry.set_component(weapon, component).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(shooter, inventory).unwrap();
    }
    let world = CollisionWorld::new();
    run_local_weapon_command_with_content(
        registry,
        Some(shooter),
        false,
        &[],
        None,
        None,
        &WeaponFireCommand {
            button: FireButtonState {
                pressed: true,
                active: true,
            },
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
            can_fire: true,
        },
        false,
        &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
        EnvironmentView::level_only(0.0),
        &HitZoneStore::new(),
        LiveFriendlyFire::with_empty_overlay(factions),
        0.0,
        0.0,
        &mut |_| {},
        Some(Default::default()),
        None,
        false,
    );
}

/// What `shooter`'s hitscan, pellets, rocket and rocket blast each take
/// from `victim` under `factions`.
fn teammate_hits(
    registry: &Rc<RefCell<EntityRegistry>>,
    factions: &FactionRegistry,
    shooter: EntityId,
    victim: EntityId,
) -> [f32; 4] {
    let mut taken = [0.0; 4];
    for (producer, taken) in taken.iter_mut().enumerate() {
        {
            let mut registry = registry.borrow_mut();
            heal_fully(&mut registry, victim);
            place(&mut registry, shooter, Vec3::ZERO);
            // The blast lands beside the lane, on the wall behind it.
            let lane_x = if producer == 3 { 1.5 } else { 0.0 };
            place(&mut registry, victim, Vec3::new(lane_x, 0.0, -5.0));
        }
        match producer {
            0 => teammate_hitscan(registry, factions, shooter, 1),
            1 => teammate_hitscan(registry, factions, shooter, PELLETS),
            _ => {
                let splash = producer == 3;
                launch_rocket(&mut registry.borrow_mut(), shooter, false, splash);
                let world = if splash {
                    wall_behind_the_target()
                } else {
                    CollisionWorld::new()
                };
                advance(registry, factions, &world, &mut |_| {});
            }
        }
        *taken = 100.0 - health(&registry.borrow(), victim);
    }
    taken
}

// The host's own pawn, a joining client's net-slot pawn, and each of
// them again after a level change carry `@postretro.player`, though a player
// descriptor authors no faction. Under the engine's same-faction row a
// teammate's hitscan, pellets, rocket and blast take nothing from each; under
// a player → player row of 1 each lands in full. A scripted respawn keeps the
// faction (`respawn::tests::scripted_respawn_keeps_the_player_faction`).
#[test]
fn every_pawn_carries_the_player_faction() {
    let full = [
        HITSCAN_DAMAGE,
        HITSCAN_DAMAGE * PELLETS as f32,
        ROCKET_DAMAGE,
        ROCKET_DAMAGE,
    ];
    for carried in [
        None,
        Some(CarriedState {
            health_current: Some(100.0),
            ..Default::default()
        }),
    ] {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let pawns = spawn_pawns(&mut registry.borrow_mut(), carried.as_ref());
        for pawn in pawns {
            assert_eq!(
                entity_faction(&registry.borrow(), pawn),
                Some(PLAYER_FACTION_INDEX),
                "level change {}",
                carried.is_some()
            );
        }
        for (shooter, victim) in [(pawns[0], pawns[1]), (pawns[1], pawns[0])] {
            assert_eq!(
                teammate_hits(&registry, &table(false), shooter, victim),
                [0.0; 4],
                "the engine's row protects {victim:?}"
            );
            assert_eq!(
                teammate_hits(&registry, &table(true), shooter, victim),
                full,
                "a player → player row of 1 lands on {victim:?}"
            );
        }
    }
}

// A `player_spawn` or network slot naming a descriptor without player
// movement spawns a body, not a pawn: the wire classifies it a world body, so
// the host takes the placement rule a client derives for it (the authored
// faction, the default enemy faction for a brain, else none), never the
// player faction.
#[test]
fn body_without_movement_on_a_player_path_takes_the_placement_faction() {
    /// A declared mod faction's index.
    const DRONES: f32 = DEFAULT_ENEMY_FACTION_INDEX + 1.0;
    let grunt = behavior_enemy_descriptor("grunt");
    let mut drone = behavior_enemy_descriptor("drone_body");
    drone.faction = Some(DRONES);
    let mut prop = behavior_enemy_descriptor("prop_body");
    prop.behavior = None;
    let descriptors = [
        pawn_descriptor(),
        grunt.clone(),
        drone.clone(),
        prop.clone(),
    ];
    let mut registry = EntityRegistry::new();
    for (descriptor, expected) in [
        (&grunt, Some(DEFAULT_ENEMY_FACTION_INDEX)),
        (&drone, Some(DRONES)),
        (&prop, None),
    ] {
        let class = descriptor.canonical_name.as_deref().unwrap();
        assert_eq!(
            spawn_faction(DescriptorSpawnPath::MapPlacement, Some(descriptor)),
            expected,
            "the client's rule for `{class}`"
        );
        for spawn_path in [
            DescriptorSpawnPath::PlayerSpawn,
            DescriptorSpawnPath::NetworkSlot,
        ] {
            assert_eq!(
                spawn_faction(spawn_path, Some(descriptor)),
                expected,
                "`{class}` on {spawn_path:?}"
            );
        }
        let start = placement(PLAYER_START_CLASSNAME, &[("entity_class", class)]);
        let host = spawn_from_player_starts_with_carried_loadout(
            std::slice::from_ref(&start),
            &descriptors,
            &mut registry,
            None,
            None,
        )
        .expect("a player_spawn naming the body spawns it")
        .pawn;
        let slot = spawn_net_slot_pawn_with_carried_loadout(
            &start,
            &descriptors,
            &mut registry,
            None,
            None,
        )
        .expect("a network slot naming the body spawns it");
        for (body, role) in [(host, "player_spawn"), (slot, "network slot")] {
            assert_eq!(
                entity_faction(&registry, body),
                expected,
                "`{class}` at a {role}"
            );
        }
    }
    // A pawn with no descriptor, which only a client materializes, keeps the
    // player faction; a movement descriptor on a player path is a pawn.
    for spawn_path in [
        DescriptorSpawnPath::PlayerSpawn,
        DescriptorSpawnPath::NetworkSlot,
    ] {
        assert_eq!(spawn_faction(spawn_path, None), Some(PLAYER_FACTION_INDEX));
        assert_eq!(
            spawn_faction(spawn_path, Some(&descriptors[0])),
            Some(PLAYER_FACTION_INDEX)
        );
    }
}

// A body whose spawn faction is none clears a faction it holds, so a client
// that re-materializes it under an unaligned class matches the host.
#[test]
fn unaligned_stamp_clears_a_held_faction() {
    let mut prop = behavior_enemy_descriptor("prop_body");
    prop.behavior = None;
    let mut registry = EntityRegistry::new();
    let body = registry.spawn(Transform::default());
    set_faction(&mut registry, body, DEFAULT_ENEMY_FACTION_INDEX);
    super::allegiance::stamp_spawn_faction(
        &mut registry,
        body,
        DescriptorSpawnPath::MapPlacement,
        Some(&prop),
    );
    assert_eq!(entity_faction(&registry, body), None);
    super::allegiance::stamp_spawn_faction(
        &mut registry,
        body,
        DescriptorSpawnPath::NetworkSlot,
        None,
    );
    assert_eq!(entity_faction(&registry, body), Some(PLAYER_FACTION_INDEX));
}

// An impact policy's `adjustSentimentToward` on each pawn moves the
// player faction's sentiment toward its attacker's faction.
#[test]
fn impact_sentiment_step_reaches_every_pawn() {
    let ctx = ScriptCtx::new();
    let factions = FactionRegistry::from_descriptors(vec![FactionDescriptor {
        name: "drones".to_string(),
    }])
    .expect("the faction is valid");
    let drones = factions.index_for_name("drones").unwrap();
    ctx.data_registry.borrow_mut().replace_factions(
        factions.clone(),
        &mut ctx.faction_sentiment.borrow_mut(),
        &mut ctx.friendly_fire.borrow_mut(),
    );
    let mut policies = ImpactPolicyRuntime::new(ctx.clone());
    policies.replace_global_events(vec![ImpactEventDescriptor {
        id: "probe.sentiment".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: None,
        policy: vec![json!({
            "primitive": "adjustSentiment",
            "target": "@impact.target",
            "args": { "toward": "@impact.source", "delta": { "op": "const", "value": 0.25 } },
        })],
    }]);
    // Both levels' pawns in one registry, so one pair accumulates each step.
    let pawns = {
        let mut registry = ctx.registry.borrow_mut();
        let mut pawns = spawn_pawns(&mut registry, None).to_vec();
        pawns.extend(spawn_pawns(&mut registry, Some(&CarriedState::default())));
        pawns
    };
    let baseline = factions.sentiment(PLAYER_FACTION_INDEX, drones);
    assert_eq!(baseline, -1.0);

    for (step, pawn) in pawns.into_iter().enumerate() {
        let mut registry = ctx.registry.borrow_mut();
        let drone = registry.spawn(Transform::default());
        set_faction(&mut registry, drone, drones);
        let weapon = registry.spawn(Transform::default());
        assert!(apply_authorized_weapon_impact_damage(
            &mut registry,
            LiveFriendlyFire::with_empty_overlay(&factions),
            weapon,
            Some(drone),
            &WeaponImpact {
                point: Vec3::ZERO,
                normal: Vec3::Z,
                direction: Vec3::ZERO,
                target: Some(pawn),
                zone: None,
                outcome: ActivationOutcome::Hit(DamagePayload {
                    amount: 1.0,
                    impulse: Vec3::ZERO,
                    damage_type: None,
                }),
            },
            "weapon.test.drone".to_string(),
            1.0,
        ));
        policies.evaluate_pending_in_registry(&mut registry);
        let live = ctx
            .faction_sentiment
            .borrow()
            .get(PLAYER_FACTION_INDEX, drones)
            .expect("the impact writes the player → drones pair");
        assert!(
            (live - (baseline + 0.25 * (step + 1) as f32)).abs() < 1.0e-5,
            "pawn {step} moves the pair to {live}"
        );
    }
}

// An NPC authored into `@postretro.player` is still an NPC: `npcs()`
// resolves it and `players()` does not, and its death settles as an NPC's,
// firing no `playerDied`.
#[test]
fn player_faction_npc_is_still_an_npc() {
    let mut ally = behavior_enemy_descriptor("ally_npc");
    ally.faction = Some(PLAYER_FACTION_INDEX);
    ally.health = Some(HealthDescriptor {
        max: 50.0,
        ..Default::default()
    });
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, npc) = {
        let mut registry = registry.borrow_mut();
        let [pawn, _] = spawn_pawns(&mut registry, None);
        apply_data_archetype_dispatch(
            &[placement("ally_npc", &[])],
            &[ally],
            &HashSet::new(),
            &mut registry,
            None,
        );
        let npc = registry
            .iter_with_kind(postretro_entities::ComponentKind::Transform)
            .map(|(id, _)| id)
            .find(|id| {
                registry
                    .get_component::<DescriptorProvenance>(*id)
                    .is_ok_and(|provenance| provenance.canonical_name == "ally_npc")
            })
            .expect("the ally NPC spawns");
        (pawn, npc)
    };
    {
        let registry = registry.borrow();
        assert_eq!(entity_faction(&registry, npc), Some(PLAYER_FACTION_INDEX));
        let npcs = resolve_group(
            &registry,
            &GroupTarget {
                kind: GroupKind::Npc,
                tag: None,
            },
        );
        assert!(npcs.contains(&npc), "npcs() resolves the ally");
        let players = resolve_group(
            &registry,
            &GroupTarget {
                kind: GroupKind::Player,
                tag: None,
            },
        );
        assert!(!players.contains(&npc), "players() does not");
        assert!(players.contains(&pawn));
    }

    {
        let mut registry = registry.borrow_mut();
        let mut health = registry
            .get_component::<HealthComponent>(npc)
            .unwrap()
            .clone();
        health.current = 0.0;
        registry.set_component(npc, health).unwrap();
    }
    let (death, _) =
        super::run_death_sweep_with_progress(&registry, &mut ProgressTracker::new(), None);
    assert!(death.is_empty(), "no playerDied: {death:?}");
    assert!(registry.borrow().npc_is_dead(npc), "it settles as an NPC");
    assert_eq!(health(&registry.borrow(), pawn), 100.0);
}
