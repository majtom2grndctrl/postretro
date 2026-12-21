// The allegiance gate on host hitscan and splash under the engine's default
// rows and a declared same-faction row.
// See: context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::{
    EntityId, EntityRegistry, FactionDescriptor, FactionRegistry, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireRowDescriptor, LiveFriendlyFire, Transform,
};
use postretro_foundation::{
    FACTION_STATE_FIELD, KnockbackDescriptor, SplashDescriptor, SplashKnockbackDescriptor,
};

use crate::collision::CollisionWorld;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::splash::emit_shot_splash_damage;
use crate::sim::tests::{trigger_movement, weapon_component};
use crate::sim::weapon_stage::run_local_weapon_command;
use crate::weapon::{FireButtonState, WeaponFireCommand};

const SHOOTER_FACTION: f32 = 2.0;
const RIVAL_FACTION: f32 = 3.0;
const HITSCAN_DAMAGE: f32 = 10.0;

fn set_faction(registry: &mut EntityRegistry, entity: EntityId, faction: f32) {
    registry
        .entity_state_mut(entity)
        .expect("entity is live")
        .set(FACTION_STATE_FIELD, faction);
}

/// A damageable body with a 1 m hitbox that takes knockback.
fn spawn_body(registry: &mut EntityRegistry, position: Vec3, faction: Option<f32>) -> EntityId {
    let body = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(
            body,
            HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: Some(Hitbox {
                    half_extents: Vec3::splat(0.5),
                    offset: Vec3::ZERO,
                }),
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .expect("body health attaches");
    registry
        .set_component(body, trigger_movement())
        .expect("body movement attaches");
    if let Some(faction) = faction {
        set_faction(registry, body, faction);
    }
    body
}

struct Landed {
    health: f32,
    velocity: Vec3,
    ledger_entries: usize,
}

fn landed(registry: &EntityRegistry, body: EntityId) -> Landed {
    let health = registry
        .get_component::<HealthComponent>(body)
        .expect("body survives");
    Landed {
        health: health.current,
        velocity: registry
            .get_component::<PlayerMovementComponent>(body)
            .expect("body keeps its movement")
            .velocity,
        ledger_entries: health.contributor_ledger.entries().len(),
    }
}

/// One host hitscan with knockback from a faction-2 shooter at the origin
/// into `victim_faction`'s body 5 m down -Z. Returns the victim's state and
/// the impact dispatches the shot queued.
fn host_hitscan_into(victim_faction: Option<f32>) -> (Landed, usize) {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (shooter, victim) = {
        let mut registry = registry.borrow_mut();
        let shooter = registry.spawn(Transform::default());
        set_faction(&mut registry, shooter, SHOOTER_FACTION);
        let weapon = registry.spawn(Transform::default());
        let mut component = weapon_component("weapon.test.allegiance");
        component.knockback = Some(KnockbackDescriptor {
            speed: 8.0,
            upward_bias: 0.0,
        });
        registry.set_component(weapon, component).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(shooter, inventory).unwrap();
        let victim = spawn_body(&mut registry, Vec3::new(0.0, 0.0, -5.0), victim_faction);
        (shooter, victim)
    };
    run_local_weapon_command(
        &registry,
        Some(shooter),
        false,
        None,
        &fire(),
        false,
        &CollisionWorld::new(),
        &HitZoneStore::new(),
        0.0,
        0.0,
        &mut |_| {},
    );
    let mut registry = registry.borrow_mut();
    let dispatches = registry.take_impact_dispatches().len();
    (landed(&registry, victim), dispatches)
}

fn fire() -> WeaponFireCommand {
    WeaponFireCommand {
        button: FireButtonState {
            pressed: true,
            active: true,
        },
        aim_origin: Vec3::ZERO,
        aim_direction: Vec3::NEG_Z,
        can_fire: true,
    }
}

#[test]
fn same_faction_host_hitscan_lands_nothing_under_the_engine_default() {
    let (victim, dispatches) = host_hitscan_into(Some(SHOOTER_FACTION));
    assert_eq!(victim.health, 100.0);
    assert_eq!(victim.velocity, Vec3::ZERO, "no push lands");
    assert_eq!(victim.ledger_entries, 0, "no credit is recorded");
    assert_eq!(dispatches, 0, "no impact dispatch is queued");
}

#[test]
fn cross_faction_and_unaligned_host_hitscan_land_in_full() {
    for victim_faction in [Some(RIVAL_FACTION), None] {
        let (victim, dispatches) = host_hitscan_into(victim_faction);
        assert_eq!(victim.health, 100.0 - HITSCAN_DAMAGE, "{victim_faction:?}");
        assert!(victim.velocity.z < 0.0, "{victim_faction:?} is pushed away");
        assert_eq!(victim.ledger_entries, 1, "{victim_faction:?}");
        assert_eq!(dispatches, 1, "{victim_faction:?}");
    }
}

struct Blast {
    hit_accepted: bool,
    drains: usize,
    dispatches: usize,
}

/// One splash with knockback from a faction-2 owner, centred between bodies
/// 1 m either side of the origin.
fn blast(registry: &mut EntityRegistry, friendly_fire: LiveFriendlyFire<'_>) -> Blast {
    let owner = registry.spawn(Transform {
        position: Vec3::new(0.0, 0.0, 20.0),
        ..Transform::default()
    });
    set_faction(registry, owner, SHOOTER_FACTION);
    let weapon = registry.spawn(Transform::default());
    let splash = SplashDescriptor {
        radius: 4.0,
        min_fraction: 1.0,
        self_damage: false,
        knockback: Some(SplashKnockbackDescriptor {
            speed: 6.0,
            upward_bias: 0.0,
            min_fraction: 1.0,
            self_scale: 1.0,
        }),
    };
    let world = CollisionWorld::new();
    let mut drains = 0;
    let hit_accepted = emit_shot_splash_damage(
        registry,
        friendly_fire,
        &HitZoneStore::new(),
        &CombinedCollisionWorld::static_only(&world),
        Vec3::ZERO,
        Vec3::ZERO,
        &splash,
        30.0,
        weapon,
        owner,
        None,
        true,
        "weapon.test.blast".to_string(),
        None,
        &mut |_| drains += 1,
        &mut |_, _| {},
    );
    Blast {
        hit_accepted,
        drains,
        dispatches: registry.take_impact_dispatches().len(),
    }
}

#[test]
fn mixed_blast_damages_only_the_cross_faction_receiver_and_drains_once() {
    let mut registry = EntityRegistry::new();
    let ally = spawn_body(
        &mut registry,
        Vec3::new(-1.0, 0.0, 0.0),
        Some(SHOOTER_FACTION),
    );
    let rival = spawn_body(&mut registry, Vec3::new(1.0, 0.0, 0.0), Some(RIVAL_FACTION));

    let blast = blast(&mut registry, LiveFriendlyFire::engine_defaults());

    assert!(blast.hit_accepted);
    assert_eq!(blast.drains, 1, "the landed receiver drains policies once");
    assert_eq!(blast.dispatches, 1, "only the rival's hit dispatches");
    let ally = landed(&registry, ally);
    assert_eq!(ally.health, 100.0);
    assert_eq!(ally.velocity, Vec3::ZERO);
    assert_eq!(ally.ledger_entries, 0);
    let rival = landed(&registry, rival);
    assert_eq!(rival.health, 70.0);
    assert!(rival.velocity.x > 0.0, "the rival is pushed outward");
}

#[test]
fn blast_holding_only_protected_receivers_dispatches_and_drains_nothing() {
    let mut registry = EntityRegistry::new();
    let allies = [-1.0, 1.0]
        .map(|x| spawn_body(&mut registry, Vec3::new(x, 0.0, 0.0), Some(SHOOTER_FACTION)));

    let blast = blast(&mut registry, LiveFriendlyFire::engine_defaults());

    assert!(!blast.hit_accepted, "a protected-only blast lands no hit");
    assert_eq!(blast.drains, 0, "no impact-policy drain runs");
    assert_eq!(blast.dispatches, 0);
    for ally in allies {
        let ally = landed(&registry, ally);
        assert_eq!((ally.health, ally.velocity), (100.0, Vec3::ZERO));
    }
}

#[test]
fn declared_same_faction_row_restores_the_blast_on_allies() {
    let factions = FactionRegistry::from_descriptors(vec![
        FactionDescriptor {
            name: "raiders".to_string(),
        },
        FactionDescriptor {
            name: "sentinels".to_string(),
        },
    ])
    .expect("factions are valid")
    .with_friendly_fire(
        [FriendlyFireDescriptor {
            from_faction: "raiders".to_string(),
            to_faction: "raiders".to_string(),
            row: FriendlyFireRowDescriptor::damage(1.0),
        }],
        &FriendlyFireDefaultsDescriptor::default(),
    )
    .expect("the infighting row is valid");
    assert_eq!(factions.index_for_name("raiders"), Some(SHOOTER_FACTION));
    let mut registry = EntityRegistry::new();
    let ally = spawn_body(
        &mut registry,
        Vec3::new(-1.0, 0.0, 0.0),
        Some(SHOOTER_FACTION),
    );

    let blast = blast(&mut registry, LiveFriendlyFire::new(&factions));

    assert!(blast.hit_accepted);
    assert_eq!((blast.drains, blast.dispatches), (1, 1));
    let ally = landed(&registry, ally);
    assert_eq!(ally.health, 70.0);
    assert!(ally.velocity.x < 0.0);
}
