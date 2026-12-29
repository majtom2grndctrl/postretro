// The allegiance gate on host hitscan and splash under the engine's default
// rows and a declared same-faction row, and what a row's scales and dispatch
// do to a direct hit and a rocket's blast once the gate lets it through.
// See: context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::defense_layers::{DefenseLayer, DefenseLayersComponent};
use postretro_entities::components::health::{HealthComponent, Hitbox, ImpactDispatch};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::{
    EntityId, EntityRegistry, FactionDescriptor, FactionRegistry, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireDispatch, FriendlyFireRowDescriptor, LiveFriendlyFire,
    Transform,
};
use postretro_foundation::defense::{
    DamageTypeDeclaration, DefenseVocabulary, HEALTH_POOL, PoolMultiplier,
};
use postretro_foundation::{
    DamagePayload, FACTION_STATE_FIELD, KnockbackDescriptor, SplashDescriptor,
    SplashKnockbackDescriptor,
};

use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::AllegianceStamp;
use crate::sim::splash::emit_shot_splash_damage;
use crate::sim::tests::{idle_brain, trigger_movement, weapon_component};
use crate::sim::weapon_stage::{apply_authorized_weapon_impact_damage, run_local_weapon_command};
use crate::weapon::{ActivationOutcome, FireButtonState, WeaponFireCommand, WeaponImpact};

pub(super) const SHOOTER_FACTION: f32 = 2.0;
pub(super) const RIVAL_FACTION: f32 = 3.0;
pub(super) const HITSCAN_DAMAGE: f32 = 10.0;

pub(super) fn set_faction(registry: &mut EntityRegistry, entity: EntityId, faction: f32) {
    registry
        .entity_state_mut(entity)
        .expect("entity is live")
        .set(FACTION_STATE_FIELD, faction);
}

/// A damageable body with a 1 m hitbox that takes knockback.
pub(super) fn spawn_body(
    registry: &mut EntityRegistry,
    position: Vec3,
    faction: Option<f32>,
) -> EntityId {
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

pub(super) struct Landed {
    pub(super) health: f32,
    pub(super) velocity: Vec3,
    pub(super) ledger_entries: usize,
}

pub(super) fn landed(registry: &EntityRegistry, body: EntityId) -> Landed {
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
            direction: None,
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

/// One splash of `damage_type` with knockback from a faction-2 owner, centred
/// between bodies 1 m either side of the origin.
fn blast(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    damage_type: Option<u16>,
) -> Blast {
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
        &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
        Vec3::ZERO,
        Vec3::ZERO,
        &splash,
        30.0,
        weapon,
        owner,
        None,
        true,
        AllegianceStamp::current(registry, owner),
        "weapon.test.blast".to_string(),
        damage_type,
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

    let blast = blast(&mut registry, LiveFriendlyFire::engine_defaults(), None);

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

    let blast = blast(&mut registry, LiveFriendlyFire::engine_defaults(), None);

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

    let blast = blast(
        &mut registry,
        LiveFriendlyFire::with_empty_overlay(&factions),
        None,
    );

    assert!(blast.hit_accepted);
    assert_eq!((blast.drains, blast.dispatches), (1, 1));
    let ally = landed(&registry, ally);
    assert_eq!(ally.health, 70.0);
    assert!(ally.velocity.x < 0.0);
}

// Rows a squad member's hits take on a drone. Factions are squad (2), raiders
// (3) and drones (4); squad → raiders keeps the engine's cross-faction row.

pub(super) const DRONE_FACTION: f32 = 4.0;
const BULLET: u16 = 0;
const MEND: u16 = 1;
const PLASMA: u16 = 2;
pub(super) const ROCKET_DAMAGE: f32 = 30.0;

/// The squad → drones row `damage`, with `knockback` and `dispatch` as authored.
pub(super) fn drone_row(
    damage: f32,
    knockback: Option<f32>,
    dispatch: Option<FriendlyFireDispatch>,
) -> FactionRegistry {
    drone_table(FriendlyFireRowDescriptor {
        damage,
        knockback,
        dispatch,
        shots: None,
    })
}

/// The squad → drones `row` as authored.
pub(super) fn drone_table(row: FriendlyFireRowDescriptor) -> FactionRegistry {
    FactionRegistry::from_descriptors(
        ["squad", "raiders", "drones"]
            .map(|name| FactionDescriptor {
                name: name.to_string(),
            })
            .to_vec(),
    )
    .expect("factions are valid")
    .with_friendly_fire(
        [FriendlyFireDescriptor {
            from_faction: "squad".to_string(),
            to_faction: "drones".to_string(),
            row,
        }],
        &FriendlyFireDefaultsDescriptor::default(),
    )
    .expect("the drone row is valid")
}

/// `bullet` and `mend` at ×1 on every pool, `plasma` at ×3 on health.
pub(super) fn typed_registry() -> EntityRegistry {
    let declaration = |name: &str, health: f32| DamageTypeDeclaration {
        name: name.to_string(),
        matrix: BTreeMap::from([(HEALTH_POOL.to_string(), PoolMultiplier::Scale(health))]),
    };
    let mut registry = EntityRegistry::new();
    registry.set_defense_vocabulary(Arc::new(DefenseVocabulary {
        layers: vec!["shield".to_string()],
        damage_types: vec![
            declaration("bullet", 1.0),
            declaration("mend", 1.0),
            declaration("plasma", 3.0),
        ],
        default_damage_type: None,
        statuses: Vec::new(),
    }));
    registry.advance_host_tick();
    registry
}

/// A drone with an idle brain last hurt 500 ms ago and an empty shield, so a
/// drain reaches health and still stamps the shield's recharge.
pub(super) fn spawn_drone(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    let drone = spawn_body(registry, position, Some(DRONE_FACTION));
    let mut brain = idle_brain();
    brain.time_since_damage_ms = 500.0;
    registry.set_component(drone, brain).unwrap();
    registry
        .set_component(
            drone,
            DefenseLayersComponent {
                layers: vec![DefenseLayer {
                    name: "shield".to_string(),
                    value: 0.0,
                    capacity: 20.0,
                    recharge_delay_ms: 3_000.0,
                    recharge_rate: 10.0,
                    resist: Vec::new(),
                    refill: Default::default(),
                }],
                ..DefenseLayersComponent::default()
            },
        )
        .unwrap();
    drone
}

pub(super) fn spawn_squad_member(registry: &mut EntityRegistry) -> EntityId {
    let member = registry.spawn(Transform {
        position: Vec3::new(0.0, 0.0, 10.0),
        ..Transform::default()
    });
    set_faction(registry, member, SHOOTER_FACTION);
    member
}

/// Everything a hit could change on a drone: health and its ledger, velocity,
/// the brain (awareness meter, damage recency, retaliation record, bearing,
/// last-known position) and the shield's recharge stamp.
#[derive(Debug, PartialEq)]
pub(super) struct DroneState {
    pub(super) health: HealthComponent,
    pub(super) velocity: Vec3,
    pub(super) brain: BrainComponent,
    pub(super) layers: DefenseLayersComponent,
}

pub(super) fn drone_state(registry: &EntityRegistry, drone: EntityId) -> DroneState {
    DroneState {
        health: registry
            .get_component::<HealthComponent>(drone)
            .unwrap()
            .clone(),
        velocity: landed(registry, drone).velocity,
        brain: registry
            .get_component::<BrainComponent>(drone)
            .unwrap()
            .clone(),
        layers: registry
            .get_component::<DefenseLayersComponent>(drone)
            .unwrap()
            .clone(),
    }
}

/// One direct `amount` hit of `damage_type` from `shooter` on `victim` with an
/// (8, 0, 0) push. Returns whether the chokepoint took it as damage.
fn direct_hit(
    registry: &mut EntityRegistry,
    factions: &FactionRegistry,
    shooter: EntityId,
    victim: EntityId,
    damage_type: Option<u16>,
    zone: Option<&str>,
) -> bool {
    let weapon = registry.spawn(Transform::default());
    let impact = WeaponImpact {
        point: Vec3::ZERO,
        normal: Vec3::Y,
        direction: Vec3::ZERO,
        target: Some(victim),
        zone: zone.map(str::to_string),
        outcome: ActivationOutcome::Hit(DamagePayload {
            amount: HITSCAN_DAMAGE,
            impulse: Vec3::X * 8.0,
            damage_type,
        }),
    };
    apply_authorized_weapon_impact_damage(
        registry,
        LiveFriendlyFire::with_empty_overlay(factions),
        weapon,
        Some(shooter),
        &impact,
        "weapon.test.direct".to_string(),
        HITSCAN_DAMAGE,
    )
}

/// A wall across the rocket's path at z = -6.
pub(super) fn wall_behind_the_target() -> CollisionWorld {
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-5.0, -5.0, -6.0),
            Vec3::new(5.0, -5.0, -6.0),
            Vec3::new(5.0, 5.0, -6.0),
            Vec3::new(-5.0, 5.0, -6.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

/// A squad member's rocket in flight down -Z from z = -3 onto a drone at
/// z = -5: a (0, 0, -4) direct push, then a 4 m blast dealing a flat 30 and a
/// flat push of 6. A rocket that passes the drone bursts on the wall behind
/// it, a metre on. Runs one projectile stage and returns its policy drains.
fn rocket_onto_drone(registry: &Rc<RefCell<EntityRegistry>>, factions: &FactionRegistry) -> usize {
    {
        let mut registry = registry.borrow_mut();
        let owner_pawn = spawn_squad_member(&mut registry);
        let owner_weapon = registry.spawn(Transform::default());
        let rocket = registry.spawn(Transform {
            position: Vec3::new(0.0, 0.0, -3.0),
            ..Transform::default()
        });
        registry
            .set_component(
                rocket,
                ProjectileComponent {
                    source_sounds: None,
                    predicted_visible: true,
                    source_action: None,
                    source_shot: None,
                    knockback_impulse: [0.0, 0.0, -4.0],
                    direction: Vec3::NEG_Z.to_array(),
                    speed: 180.0,
                    radius: 0.0,
                    remaining_range: 10.0,
                    remaining_lifetime: 10.0,
                    damage: ROCKET_DAMAGE,
                    credit_source: "weapon.test.rocket".to_string(),
                    owner_pawn,
                    owner_life: 0,
                    owner_faction: Some(SHOOTER_FACTION),
                    owner_weapon,
                    attackerless: false,
                    spawned: false,
                    predicted_shot_id: None,
                    elapsed_flight_age: 0.0,
                    flipbook_active: false,
                    impact_light: None,
                    splash: Some(SplashDescriptor {
                        radius: 4.0,
                        min_fraction: 1.0,
                        self_damage: false,
                        knockback: Some(SplashKnockbackDescriptor {
                            speed: 6.0,
                            upward_bias: 0.0,
                            min_fraction: 1.0,
                            self_scale: 1.0,
                        }),
                    }),
                    source_weapon: None,
                    source_mode: None,
                    activation: None,
                    damage_type: None,
                },
            )
            .unwrap();
    }
    let world = wall_behind_the_target();
    let mut drains = 0;
    crate::sim::advance(
        registry,
        LiveFriendlyFire::with_empty_overlay(factions),
        &CombinedCollisionWorld::static_only(&world, MovingBody::Nobody),
        &HitZoneStore::new(),
        0.0,
        1.0 / 60.0,
        &mut |_| drains += 1,
    );
    drains
}

// A blast holding a protected drone and a hostile lands on the
// hostile alone; the drone's every hit-facing field stays as it was.
#[test]
fn protected_blast_receiver_is_untouched() {
    let factions = drone_row(0.0, None, None);
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (drone, raider, before) = {
        let mut registry = registry.borrow_mut();
        registry.advance_host_tick();
        let drone = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
        let raider = spawn_body(
            &mut registry,
            Vec3::new(1.5, 0.0, -5.0),
            Some(RIVAL_FACTION),
        );
        let before = drone_state(&registry, drone);
        (drone, raider, before)
    };

    let drains = rocket_onto_drone(&registry, &factions);

    let mut registry = registry.borrow_mut();
    assert_eq!(drone_state(&registry, drone), before);
    let dispatches = registry.take_impact_dispatches();
    assert_eq!(
        dispatches.iter().map(|hit| hit.target).collect::<Vec<_>>(),
        [raider],
        "only the raider's hit dispatches"
    );
    assert_eq!(drains, 1);
    let raider = landed(&registry, raider);
    assert_eq!(raider.health, 100.0 - ROCKET_DAMAGE);
    assert!(raider.velocity.x > 0.0, "the raider is pushed outward");
}

// A knockback-only row pushes the drone by the rocket's direct hit
// and again by its blast, and lands nothing else.
#[test]
fn knockback_only_row_pushes_on_direct_and_blast() {
    let factions = drone_row(0.0, Some(1.0), None);
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (drone, before) = {
        let mut registry = registry.borrow_mut();
        registry.advance_host_tick();
        let drone = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
        let before = drone_state(&registry, drone);
        (drone, before)
    };

    rocket_onto_drone(&registry, &factions);

    let mut registry = registry.borrow_mut();
    let after = drone_state(&registry, drone);
    // The direct push of 4 and the blast's outward push of 6 both run -Z.
    assert!(
        (after.velocity - Vec3::new(0.0, 0.0, -10.0)).length() < 1.0e-4,
        "{:?}",
        after.velocity
    );
    assert_eq!(
        DroneState {
            velocity: before.velocity,
            ..after
        },
        before,
        "nothing but the push lands"
    );
    assert!(registry.take_impact_dispatches().is_empty());
}

// A half row halves a direct hit's damage and push, and a blast's, after
// the hit zone and damage type have scaled it; the hit still registers.
#[test]
fn half_row_scales_damage_and_push_and_composes_multipliers() {
    let factions = drone_row(0.5, None, None);
    let mut registry = typed_registry();
    let shooter = spawn_squad_member(&mut registry);
    let drone = spawn_drone(&mut registry, Vec3::new(-1.0, 0.0, 0.0));
    let mut health = registry
        .get_component::<HealthComponent>(drone)
        .unwrap()
        .clone();
    health.zone_multipliers.insert("head".to_string(), 2.0);
    registry.set_component(drone, health).unwrap();

    assert!(direct_hit(
        &mut registry,
        &factions,
        shooter,
        drone,
        Some(PLASMA),
        Some("head")
    ));

    // 10 raw, ×2 head = 20; ×3 plasma ×0.5 row = 30 points.
    let state = drone_state(&registry, drone);
    assert_eq!(state.health.current, 70.0);
    assert_eq!(state.velocity, Vec3::X * 4.0, "half the push of 8");
    assert_eq!(state.health.contributor_ledger.entries().len(), 1);
    assert_eq!(state.brain.time_since_damage_ms, 0.0, "the hit registers");
    let dispatch = registry.take_impact_dispatches().pop().expect("dispatched");
    assert_eq!(
        (dispatch.raw, dispatch.amount, dispatch.damage_scale),
        (20.0, 30.0, 0.5),
        "raw is the amount before the row"
    );

    let mut movement = registry
        .get_component::<PlayerMovementComponent>(drone)
        .unwrap()
        .clone();
    movement.velocity = Vec3::ZERO;
    registry.set_component(drone, movement).unwrap();
    let blast = blast(
        &mut registry,
        LiveFriendlyFire::with_empty_overlay(&factions),
        Some(PLASMA),
    );
    // 30 raw ×3 plasma ×0.5 row = 45 points; half the outward push of 6.
    let state = drone_state(&registry, drone);
    assert_eq!(state.health.current, 70.0 - 45.0);
    assert!((state.velocity - Vec3::NEG_X * 3.0).length() < 1.0e-4);
    assert!(blast.hit_accepted);
    assert_eq!((blast.drains, blast.dispatches), (1, 1));
}

// `dispatch: false` lands the damage and push but nothing registers: no
// awareness, recency, retaliation, contributor ledger or impact dispatch.
#[test]
fn dispatch_false_damages_without_registering() {
    let factions = drone_row(1.0, None, Some(FriendlyFireDispatch::None));
    let mut registry = typed_registry();
    let shooter = spawn_squad_member(&mut registry);
    let drone = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
    let before = drone_state(&registry, drone);

    assert!(direct_hit(
        &mut registry,
        &factions,
        shooter,
        drone,
        Some(BULLET),
        None
    ));

    let after = drone_state(&registry, drone);
    assert_eq!(after.health.current, 100.0 - HITSCAN_DAMAGE);
    assert_eq!(after.velocity, Vec3::X * 8.0);
    assert!(after.health.contributor_ledger.entries().is_empty());
    assert_eq!(after.brain, before.brain);
    assert!(registry.take_impact_dispatches().is_empty());
}

// Under `dispatch: [mend]` a bullet damages the drone without
// registering, and a mend hit damages it and registers.
#[test]
fn dispatch_type_list_registers_listed_types_only() {
    let factions = drone_row(
        1.0,
        None,
        Some(FriendlyFireDispatch::Types(vec!["mend".into()])),
    );
    let mut registry = typed_registry();
    let shooter = spawn_squad_member(&mut registry);
    let drone = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
    let before = drone_state(&registry, drone);

    assert!(direct_hit(
        &mut registry,
        &factions,
        shooter,
        drone,
        Some(BULLET),
        None
    ));
    let after_bullet = drone_state(&registry, drone);
    assert_eq!(after_bullet.health.current, 100.0 - HITSCAN_DAMAGE);
    assert!(after_bullet.health.contributor_ledger.entries().is_empty());
    assert_eq!(after_bullet.brain, before.brain);
    assert!(registry.take_impact_dispatches().is_empty());

    assert!(direct_hit(
        &mut registry,
        &factions,
        shooter,
        drone,
        Some(MEND),
        None
    ));
    let after_mend = drone_state(&registry, drone);
    assert_eq!(after_mend.health.current, 100.0 - 2.0 * HITSCAN_DAMAGE);
    assert_eq!(after_mend.health.contributor_ledger.entries().len(), 1);
    assert_eq!(after_mend.brain.time_since_damage_ms, 0.0);
    let dispatches: Vec<ImpactDispatch> = registry.take_impact_dispatches();
    assert_eq!(dispatches.len(), 1);
    assert_eq!(dispatches[0].damage_type, Some(MEND));
}

// A registered hit at damage scale 0 only publishes its impact dispatch,
// for impact policies. On a drone holding a target and on one holding none,
// health, push, ledger, awareness, recency, bearing, last-known position and
// the shield's recharge stamp stay as they were.
#[test]
fn scale_zero_registered_hit_runs_policies_only() {
    let factions = drone_row(
        0.0,
        None,
        Some(FriendlyFireDispatch::Types(vec!["mend".into()])),
    );
    let mut registry = typed_registry();
    let shooter = spawn_squad_member(&mut registry);
    let raider = spawn_body(
        &mut registry,
        Vec3::new(4.0, 0.0, -5.0),
        Some(RIVAL_FACTION),
    );
    let idle = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
    let engaged = spawn_drone(&mut registry, Vec3::new(-2.0, 0.0, -5.0));
    let mut brain = registry
        .get_component::<BrainComponent>(engaged)
        .unwrap()
        .clone();
    brain.acquired_target = Some(raider);
    brain.last_known_target_pos = Some(Vec3::new(4.0, 0.0, -5.0));
    brain.damage_bearing = 0.25;
    registry.set_component(engaged, brain).unwrap();

    for drone in [idle, engaged] {
        let before = drone_state(&registry, drone);

        assert!(
            !direct_hit(&mut registry, &factions, shooter, drone, Some(MEND), None),
            "a dispatch-only hit is not damage"
        );

        assert_eq!(drone_state(&registry, drone), before);
        let dispatches = registry.take_impact_dispatches();
        assert_eq!(dispatches.len(), 1, "the hit reaches impact policies");
        let dispatch = &dispatches[0];
        assert_eq!(dispatch.target, drone);
        assert_eq!(dispatch.source, Some(shooter));
        assert_eq!(dispatch.damage_type, Some(MEND));
        assert_eq!(
            (dispatch.raw, dispatch.amount, dispatch.damage_scale),
            (HITSCAN_DAMAGE, 0.0, 0.0)
        );
        assert_eq!(
            (dispatch.health_before, dispatch.health_after),
            (100.0, 100.0)
        );
    }

    // A bullet under the same row is reduced to nothing: no dispatch at all.
    assert!(!direct_hit(
        &mut registry,
        &factions,
        shooter,
        idle,
        Some(BULLET),
        None
    ));
    assert!(registry.take_impact_dispatches().is_empty());
}
