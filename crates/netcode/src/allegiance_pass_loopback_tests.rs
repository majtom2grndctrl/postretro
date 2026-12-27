//! Shots through protected bodies on the host, in a loopback client's
//! prediction and in the host's validation of what the client declares. The
//! client derives each replicated body's faction from its class, so every
//! machine passes the same bodies and picks the same victim.
//! See: context/lib/entity_model.md §Components (Allegiance) ·
//! context/lib/networking.md §Combat authority

use std::cell::RefCell;
use std::rc::Rc;

use postretro_combat_model::AuthorizedShot;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::{HealthDescriptor, HitboxDescriptor};
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, FactionDescriptor, FactionRegistry,
    FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor, FriendlyFireRowDescriptor,
    FriendlyFireShots, LiveFriendlyFire, PLAYER_FACTION_INDEX, PLAYER_FACTION_NAME,
};
use postretro_foundation::{
    ActivationLane, ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual, ShotId,
    WeaponPlacementDescriptor,
};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::collision::MovingBody;
use postretro_physics::collision::moving::CombinedCollisionWorld;

use super::*;
use crate::client::ArmedLocalPawn;
use crate::remote_materialize::materialize_armed_local_pawn;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::{entity_faction, spawn_faction};
use crate::state_slots::mend_coop_test;
use crate::weapon::{FireButtonState, ProjectileLaunch, resolve_test_client_shot};

const DRONES: f32 = 2.0;
const DRONE: &str = "drone";
const DRONE_PROP: &str = "drone_beacon";
const HOSTILE: &str = "raider";
const BREAKABLE: &str = "breakable";
/// Lane a: a protected body at z = -5 before a hostile at z = -8. Lane b, at
/// x = 3: a body at z = -5 alone.
const LANE_B: Vec3 = Vec3::new(3.0, 0.0, 0.0);

/// The mod's factions with the player → drones `row`.
fn factions(row: FriendlyFireRowDescriptor) -> FactionRegistry {
    FactionRegistry::from_descriptors(vec![FactionDescriptor {
        name: "drones".to_string(),
    }])
    .expect("factions are valid")
    .with_friendly_fire(
        [FriendlyFireDescriptor {
            from_faction: PLAYER_FACTION_NAME.to_string(),
            to_faction: "drones".to_string(),
            row,
        }],
        &FriendlyFireDefaultsDescriptor::default(),
    )
    .expect("the row is valid")
}

/// The engine defaults with the player → player `row`.
fn player_row(row: FriendlyFireRowDescriptor) -> FactionRegistry {
    FactionRegistry::default()
        .with_friendly_fire(
            [FriendlyFireDescriptor {
                from_faction: PLAYER_FACTION_NAME.to_string(),
                to_faction: PLAYER_FACTION_NAME.to_string(),
                row,
            }],
            &FriendlyFireDefaultsDescriptor::default(),
        )
        .expect("the row is valid")
}

fn protected() -> FactionRegistry {
    factions(FriendlyFireRowDescriptor::damage(0.0))
}

fn exposed() -> FactionRegistry {
    factions(FriendlyFireRowDescriptor::damage(1.0))
}

/// A row that lands in full on whatever reaches the body, yet passes shots.
fn passing() -> FactionRegistry {
    factions(FriendlyFireRowDescriptor {
        shots: Some(FriendlyFireShots::Pass),
        ..FriendlyFireRowDescriptor::damage(1.0)
    })
}

fn health() -> HealthDescriptor {
    HealthDescriptor {
        max: 48.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [0.5, 1.0, 0.5],
            offset: None,
        }),
        ..Default::default()
    }
}

/// Both peers' descriptors: a drone NPC, a beacon prop in the drones'
/// faction, a default-faction raider, a breakable with no faction and the
/// player.
fn descriptors() -> Vec<EntityTypeDescriptor> {
    let npc = |class: &str, faction: Option<f32>| {
        let mut descriptor = enemy_descriptor(class);
        descriptor.health = Some(health());
        descriptor.faction = faction;
        descriptor
    };
    let prop = |class: &str, faction: Option<f32>| {
        let mut descriptor = prop_descriptor(class);
        descriptor.health = Some(health());
        descriptor.faction = faction;
        descriptor
    };
    let mut player = prop_descriptor("player");
    // The mesh carries no hit zones, as the dev player's model does not.
    player.health = Some(health());
    player.movement = Some(shooter_movement_descriptor());
    vec![
        npc(DRONE, Some(DRONES)),
        npc(HOSTILE, None),
        prop(DRONE_PROP, Some(DRONES)),
        prop(BREAKABLE, None),
        player,
    ]
}

struct Scene {
    h: EnemyReplicationHarness,
    host_shooter: EntityId,
    client_shooter: EntityId,
}

impl Scene {
    /// The host map-places each `(class, position)` through the production
    /// dispatch and replicates it; the client arms its own pawn at the origin.
    fn new(placements: &[(&str, Vec3)]) -> Self {
        let mut h = EnemyReplicationHarness::new(perfect_link());
        h.descriptors = descriptors();
        let placements: Vec<_> = placements
            .iter()
            .map(|(class, origin)| {
                let mut placement = placement(class);
                placement.origin = *origin;
                placement
            })
            .collect();
        crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch(
            &placements,
            &h.descriptors,
            &HashSet::new(),
            &mut h.host_registry,
            None,
        );
        h.host_register_descriptors();
        let placed: Vec<EntityId> = h
            .host_registry
            .iter_with_kind(ComponentKind::DescriptorProvenance)
            .map(|(id, _)| id)
            .collect();
        for id in placed {
            let network_id = h.allocator.stamp(id);
            h.step_until_client_maps(network_id, 16);
        }

        let host_shooter = h.host_registry.spawn(Transform::default());
        crate::sim::allegiance::stamp_spawn_faction(
            &mut h.host_registry,
            host_shooter,
            DescriptorSpawnPath::NetworkSlot,
            None,
        );
        let client_shooter = h.client_registry.spawn(Transform::default());
        materialize_armed_local_pawn(
            &ArmedLocalPawn {
                network_id: NetworkId(900),
                entity_id: client_shooter,
                entity_class: Some("pawn:player".to_string()),
            },
            &h.descriptors,
            &mut h.client_registry,
            None,
            None,
            false,
            &Default::default(),
        );
        Self {
            h,
            host_shooter,
            client_shooter,
        }
    }

    fn host_body(&self, class: &str) -> EntityId {
        self.h
            .host_registry
            .iter_with_kind(ComponentKind::DescriptorProvenance)
            .find_map(|(id, value)| {
                matches!(value, ComponentValue::DescriptorProvenance(provenance)
                    if provenance.canonical_name == class)
                .then_some(id)
            })
            .unwrap_or_else(|| panic!("the host placed `{class}`"))
    }

    /// Another player's pawn, spawned on the host through the production slot
    /// spawn with its transform at `position` and replicated: its host body
    /// and the client's copy of it.
    fn host_pawn(&mut self, position: Vec3) -> (EntityId, EntityId) {
        let pawn =
            crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout(
                &placement("player"),
                &self.h.descriptors,
                &mut self.h.host_registry,
                None,
                None,
            )
            .expect("the player class spawns");
        self.h
            .host_registry
            .set_component(
                pawn,
                Transform {
                    position,
                    ..Transform::default()
                },
            )
            .expect("the pawn is live");
        self.h.replicable.register(pawn);
        let network_id = self.h.allocator.stamp(pawn);
        self.h.step_until_client_maps(network_id, 16);
        let copy = self
            .h
            .client_mapped_entity(network_id)
            .expect("the client maps the pawn");
        (pawn, copy)
    }

    fn client_body(&mut self, class: &str) -> EntityId {
        let network_id = self.h.allocator.stamp(self.host_body(class));
        self.h
            .client_mapped_entity(network_id)
            .unwrap_or_else(|| panic!("the client maps `{class}`"))
    }

    fn host_health(&self, class: &str) -> f32 {
        self.h
            .host_registry
            .get_component::<HealthComponent>(self.host_body(class))
            .expect("the body keeps its health")
            .current
    }

    /// The client's predicted hitscan down -Z from `origin`: the body it names.
    fn client_hitscan(&self, table: &FactionRegistry, origin: Vec3) -> Option<EntityId> {
        hitscan(&self.h.client_registry, self.client_shooter, table, origin)
    }

    /// The host's own hitscan down -Z from `origin`: the body it stops on.
    fn host_hitscan(&self, table: &FactionRegistry, origin: Vec3) -> Option<EntityId> {
        hitscan(&self.h.host_registry, self.host_shooter, table, origin)
    }

    /// The client's predicted rocket down -Z from `origin`: the body its
    /// declaration names.
    fn client_rocket(&mut self, table: &FactionRegistry, origin: Vec3) -> Option<EntityId> {
        let shooter = self.client_shooter;
        rocket_contact(&mut self.h.client_registry, shooter, table, origin, true)
    }

    /// The host's own rocket down -Z from `origin`: the body it stops on.
    fn host_rocket(&mut self, table: &FactionRegistry, origin: Vec3) -> Option<EntityId> {
        let shooter = self.host_shooter;
        rocket_contact(&mut self.h.host_registry, shooter, table, origin, false)
    }

    /// The host validates a client's declared hit naming `class`'s body
    /// against its live `table`. Returns whether it landed and the impact
    /// dispatches it queued.
    fn declare(
        &mut self,
        table: &FactionRegistry,
        class: &str,
        is_projectile: bool,
    ) -> (bool, usize) {
        let target = self.client_body(class);
        let shot = self.shot(is_projectile);
        let landed = self.declare_shot(table, target, &shot);
        (landed, self.h.host_registry.take_impact_dispatches().len())
    }

    /// The host validates `shot`'s declared hit naming the client's copy
    /// `target`. Returns whether it landed; its dispatches stay queued.
    fn declare_shot(
        &mut self,
        table: &FactionRegistry,
        target: EntityId,
        shot: &AuthorizedShot,
    ) -> bool {
        let records = crate::local_hits_to_wire_records(
            &[crate::weapon::LocalHitRecord {
                target,
                point: Vec3::new(0.0, 0.0, -4.5),
                normal: Vec3::Z,
                zone: None,
            }],
            &[],
            |id| self.h.client_replication.network_id_for_entity(id),
        );
        // Only this declaration's dispatches count.
        self.h.host_registry.take_impact_dispatches();
        crate::apply_valid_hit_record(
            &mut self.h.host_registry,
            LiveFriendlyFire::with_empty_overlay(table),
            &CollisionWorld::new(),
            &self.h.allocator,
            shot,
            &records[0],
            &mut Vec::new(),
        )
    }

    /// A client hitscan or rocket the host authorized at FIRE from the origin,
    /// stamped with the player faction.
    fn shot(&mut self, is_projectile: bool) -> AuthorizedShot {
        let pawn = self.host_shooter;
        let _ = self.h.host_registry.set_component(pawn, shooter_movement());
        let weapon = self.h.host_registry.spawn(Transform::default());
        AuthorizedShot {
            sounds: None,
            action: None,
            source_weapon: None,
            knockback: None,
            shot_id: ShotId::from_parts(pawn.to_raw(), 1, ActivationLane::Primary, 0),
            pawn,
            pawn_life: 0,
            pawn_faction: entity_faction(&self.h.host_registry, pawn),
            weapon,
            fire_tick: 1,
            damage: 48.0,
            range: 20.0,
            pellet_count: 1,
            credit_source: "weapon.test.net".into(),
            splash: None,
            projectile_radius: is_projectile.then_some(0.0),
            projectile_direction: is_projectile.then_some(Vec3::NEG_Z),
            projectile_speed: None,
            projectile_lifetime_seconds: None,
            projectile_tick_seconds: None,
            splash_on_path_tolerance: None,
            is_projectile,
            fire_origin: Vec3::ZERO,
            facing_yaw: 0.0,
            timeout_budget_ticks: 180,
            melee: None,
            damage_type: None,
        }
    }
}

/// A hitscan from `shooter` down -Z from `origin`, resolved through the fire
/// path host and client share: the body it stops on.
fn hitscan(
    registry: &EntityRegistry,
    shooter: EntityId,
    table: &FactionRegistry,
    origin: Vec3,
) -> Option<EntityId> {
    let weapon = descriptor_world_harness_tests::wieldable_descriptor();
    hitscan_with(&weapon, registry, shooter, table, origin)
}

/// [`hitscan`] with `weapon`.
fn hitscan_with(
    weapon: &postretro_foundation::WeaponDescriptor,
    registry: &EntityRegistry,
    shooter: EntityId,
    table: &FactionRegistry,
    origin: Vec3,
) -> Option<EntityId> {
    let resolution = resolve_test_client_shot(
        Some(shooter),
        &mut WeaponComponent::from_descriptor(weapon),
        "weapon.test.net",
        0,
        FireButtonState {
            pressed: true,
            active: true,
        },
        origin,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        None,
        1,
        &[],
        &[],
        &CombinedCollisionWorld::static_only(&CollisionWorld::new(), MovingBody::Nobody),
        registry,
        &HitZoneStore::new(),
        LiveFriendlyFire::with_empty_overlay(table),
        0.0,
        1.0 / 60.0,
    )
    .expect("the shooter fires");
    resolution.hits.first().map(|hit| hit.target)
}

/// A rocket from `shooter` down -Z from `origin`, flown until it stops: the
/// host's own flight, or with `predicted` a client's declaring one.
fn rocket_contact(
    registry: &mut EntityRegistry,
    shooter: EntityId,
    table: &FactionRegistry,
    origin: Vec3,
    predicted: bool,
) -> Option<EntityId> {
    let shared = Rc::new(RefCell::new(std::mem::replace(
        registry,
        EntityRegistry::new(),
    )));
    {
        let mut registry = shared.borrow_mut();
        let weapon = registry.spawn(Transform::default());
        crate::sim::spawn_projectile(
            &mut registry,
            shooter,
            weapon,
            ProjectileLaunch::for_test(
                origin,
                Vec3::NEG_Z,
                180.0,
                0.0,
                20.0,
                10.0,
                10.0,
                Vec3::ZERO,
                "weapon.test.net".to_string(),
                ProjectileDescriptor {
                    ghost: false,
                    speed: 180.0,
                    radius: 0.0,
                    lifetime_ms: 10_000.0,
                    visual: ProjectileVisual {
                        body: ProjectileBodyVisual::Sprite {
                            sprite: "sprites/projectiles/test.png".to_string(),
                            size: 0.2,
                            opacity: 1.0,
                            rotation: 0.0,
                            tint: [1.0, 1.0, 1.0],
                            emissive: 0.0,
                            frame_duration_ms: None,
                        },
                        trail: None,
                        light: None,
                        impact_light: None,
                    },
                },
                None,
            ),
            predicted.then(|| ShotId::from_parts(1, 1, ActivationLane::Primary, 0)),
            Default::default(),
        )
        .expect("the rocket spawns");
    }
    let world = CollisionWorld::new();
    let world = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
    let friendly_fire = LiveFriendlyFire::with_empty_overlay(table);
    let mut contact = None;
    for _ in 0..8 {
        if predicted {
            crate::sim::advance_predicted(
                &shared,
                friendly_fire,
                &world,
                &HitZoneStore::new(),
                0.0,
                1.0 / 60.0,
                &mut |resolution| {
                    if let crate::sim::PredictedProjectileResolution::Impact { impact, .. } =
                        resolution
                    {
                        contact = Some(impact.target);
                    }
                },
            );
        } else {
            contact = contact.or(crate::sim::advance(
                &shared,
                friendly_fire,
                &world,
                &HitZoneStore::new(),
                0.0,
                1.0 / 60.0,
                &mut |_| {},
            )
            .pop()
            .map(|contact| contact.target));
        }
        if contact.is_some() {
            break;
        }
    }
    *registry = Rc::into_inner(shared)
        .expect("the stage released the registry")
        .into_inner();
    contact.flatten()
}

fn shooter_movement() -> PlayerMovementComponent {
    PlayerMovementComponent::from_descriptor(&shooter_movement_descriptor())
}

fn shooter_movement_descriptor() -> PlayerMovementDescriptor {
    PlayerMovementDescriptor {
        sounds: None,
        shared: SlopeParams::footing_only(45.0).into(),
        capsule: CapsuleParams {
            radius: 0.35,
            half_height: 0.9,
            eye_height: 0.0,
        },
        ground: GroundParams {
            speed: SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 12.0,
            step_height: 0.35,
            friction: GroundParams::DEFAULT_FRICTION,
            stop_speed: GroundParams::DEFAULT_STOP_SPEED,
        },
        air: AirParams {
            forward_steer: 0.0,
            accel: 0.7,
            max_control_speed: 0.5,
            bunny_hop: false,
            jumps: 1,
            jump_velocity: 5.0,
            climb_jump_cap: 5.0,
            jump_ceiling: 2.0,
        },
        fall: FallParams {
            terminal_velocity: 50.0,
        },
        stuck_stop_enabled: true,
        stuck_stop_threshold: 0.001,
        dash: None,
        forgiveness: None,
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    }
}

/// A body in the drones' faction at z = -5 before a raider at z = -8, under
/// player → drones `{ damage: 0 }`: the host's and the client's hitscan and
/// rocket pass the body and stop on the raider; the host refuses a
/// declaration naming the body, with no damage or policy, and lands one
/// naming the raider.
fn protected_body_passes_shots_everywhere(class: &str) {
    let mut scene = Scene::new(&[
        (class, Vec3::new(0.0, 0.0, -5.0)),
        (HOSTILE, Vec3::new(0.0, 0.0, -8.0)),
    ]);
    let table = protected();
    let host_raider = scene.host_body(HOSTILE);
    let client_raider = scene.client_body(HOSTILE);

    assert_eq!(scene.host_hitscan(&table, Vec3::ZERO), Some(host_raider));
    assert_eq!(scene.host_rocket(&table, Vec3::ZERO), Some(host_raider));
    assert_eq!(
        scene.client_hitscan(&table, Vec3::ZERO),
        Some(client_raider)
    );
    assert_eq!(scene.client_rocket(&table, Vec3::ZERO), Some(client_raider));

    let raider_health = scene.host_health(HOSTILE);
    for is_projectile in [false, true] {
        assert_eq!(
            scene.declare(&table, class, is_projectile),
            (false, 0),
            "a declaration naming the protected body is refused"
        );
        assert_eq!(scene.host_health(class), 48.0);
    }
    assert_eq!(scene.declare(&table, HOSTILE, false), (true, 1));
    assert!(scene.host_health(HOSTILE) < raider_health);
}

// A protected drone passes a hitscan and a projectile on the host and in
// a loopback client's prediction, and only the hostile's declaration lands.
#[test]
fn protected_drone_passes_shots_everywhere() {
    protected_body_passes_shots_everywhere(DRONE);
}

// A brainless prop authored into the drones' faction is protected and
// passes shots everywhere, as a drone does; a prop with no faction stops a
// shot and breaks.
#[test]
fn faction_prop_is_protected_and_passes_shots() {
    protected_body_passes_shots_everywhere(DRONE_PROP);

    let mut scene = Scene::new(&[(BREAKABLE, LANE_B + Vec3::new(0.0, 0.0, -5.0))]);
    let table = protected();
    let breakable = scene.client_body(BREAKABLE);
    assert_eq!(scene.client_hitscan(&table, LANE_B), Some(breakable));
    assert_eq!(
        scene.host_hitscan(&table, LANE_B),
        Some(scene.host_body(BREAKABLE))
    );
    assert_eq!(scene.declare(&table, BREAKABLE, false), (true, 1));
    assert_eq!(
        scene.host_health(BREAKABLE),
        0.0,
        "the unaligned prop breaks"
    );
}

// The client predicts with the table it holds while the host has
// changed the row. A declaration naming the drone the host's table now
// passes is refused; one naming the raider behind a drone that now stops
// shots lands, since validation checks no entity occlusion.
#[test]
fn declaration_validates_against_the_live_table() {
    let mut scene = Scene::new(&[
        (DRONE, Vec3::new(0.0, 0.0, -5.0)),
        (HOSTILE, Vec3::new(0.0, 0.0, -8.0)),
    ]);
    let client_drone = scene.client_body(DRONE);
    let client_raider = scene.client_body(HOSTILE);

    assert_eq!(
        scene.client_hitscan(&exposed(), Vec3::ZERO),
        Some(client_drone)
    );
    // A row that would land the hit, were the shot not to pass, refuses it
    // all the same.
    for live in [protected(), passing()] {
        assert_eq!(scene.declare(&live, DRONE, false), (false, 0));
        assert_eq!(scene.host_health(DRONE), 48.0);
    }

    assert_eq!(
        scene.client_hitscan(&protected(), Vec3::ZERO),
        Some(client_raider)
    );
    let raider_health = scene.host_health(HOSTILE);
    assert_eq!(scene.declare(&exposed(), HOSTILE, false), (true, 1));
    assert!(scene.host_health(HOSTILE) < raider_health);
}

// Under the engine's same-faction row a client's hitscan and projectile
// pass its teammate's pawn and name the raider behind, which the host lands.
// A shot down a lane holding only a breakable still stops on it.
#[test]
fn teammate_passes_shots_breakable_stops_them() {
    let mut scene = Scene::new(&[
        (HOSTILE, Vec3::new(0.0, 0.0, -8.0)),
        (BREAKABLE, LANE_B + Vec3::new(0.0, 0.0, -5.0)),
    ]);
    let (_, client_teammate) = scene.host_pawn(Vec3::new(0.0, 0.0, -5.0));
    // Control: the client's shot does meet the body it must pass.
    let friendly_fire_on = player_row(FriendlyFireRowDescriptor::damage(1.0));
    assert_eq!(
        scene.client_hitscan(&friendly_fire_on, Vec3::ZERO),
        Some(client_teammate)
    );
    let engine_defaults = FactionRegistry::default();
    let raider = scene.client_body(HOSTILE);

    assert_eq!(
        scene.client_hitscan(&engine_defaults, Vec3::ZERO),
        Some(raider)
    );
    assert_eq!(
        scene.client_rocket(&engine_defaults, Vec3::ZERO),
        Some(raider)
    );
    assert_eq!(scene.declare(&engine_defaults, HOSTILE, false), (true, 1));
    assert_eq!(scene.declare(&engine_defaults, HOSTILE, true), (true, 1));

    let breakable = scene.client_body(BREAKABLE);
    assert_eq!(
        scene.client_hitscan(&engine_defaults, LANE_B),
        Some(breakable)
    );
    assert_eq!(
        scene.client_rocket(&engine_defaults, LANE_B),
        Some(breakable)
    );
}

// Regression: a client's copy of another player's pawn carried no hit volume,
// and a player model carries no hit zones, so a client's mend shot met nothing
// on the host's pawn. The client's hitscan and rocket name that pawn wherever
// the row lets them stop, and the declared mend hit heals it on the host.
#[test]
fn client_mend_hit_heals_the_hosts_pawn() {
    let manifest = mend_coop_test::mend_manifest();
    let vocabulary = std::sync::Arc::new(manifest.defense.clone());
    let pistol = manifest
        .entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some("mend_pistol"))
        .and_then(|entity| entity.weapon.clone())
        .expect("the example declares the mend sidearm");
    let mut scene = Scene::new(&[]);
    for registry in [&mut scene.h.host_registry, &mut scene.h.client_registry] {
        registry.set_defense_vocabulary(vocabulary.clone());
    }
    scene.h.host_registry.advance_host_tick();
    let (host_pawn, copy) = scene.host_pawn(Vec3::new(0.0, 0.0, -5.0));
    let wounded = 20.0;
    let mut host_health = scene
        .h
        .host_registry
        .get_component::<HealthComponent>(host_pawn)
        .expect("the pawn has health")
        .clone();
    host_health.current = wounded;
    scene
        .h
        .host_registry
        .set_component(host_pawn, host_health)
        .unwrap();

    let mend_shot = |scene: &Scene, weapon: &postretro_foundation::WeaponDescriptor| {
        hitscan_with(
            weapon,
            &scene.h.client_registry,
            scene.client_shooter,
            &manifest.factions,
            Vec3::ZERO,
        )
    };
    let mut bullet = pistol.clone();
    bullet.damage_type = None;
    assert_eq!(mend_shot(&scene, &bullet), None, "a bullet passes");
    assert_eq!(mend_shot(&scene, &pistol), Some(copy), "a mend shot stops");
    let friendly_fire_on = player_row(FriendlyFireRowDescriptor::damage(1.0));
    assert_eq!(
        scene.client_rocket(&friendly_fire_on, Vec3::ZERO),
        Some(copy)
    );

    let mut shot = scene.shot(false);
    shot.damage = mend_coop_test::MEND_DAMAGE;
    shot.damage_type = scene.h.host_registry.damage_type_index(
        WeaponComponent::from_descriptor(&pistol)
            .damage_type
            .as_deref(),
    );
    assert!(scene.declare_shot(&manifest.factions, copy, &shot));
    let ctx = postretro_entities::ScriptCtx::new();
    ctx.registry.borrow_mut().set_defense_vocabulary(vocabulary);
    let mut policies = crate::impact_policy::ImpactPolicyRuntime::new(ctx);
    policies.replace_global_events(manifest.events.clone());
    policies.evaluate_pending_in_registry(&mut scene.h.host_registry);
    assert_eq!(
        scene
            .h
            .host_registry
            .get_component::<HealthComponent>(host_pawn)
            .unwrap()
            .current,
        wounded + mend_coop_test::MEND_DAMAGE
    );
}

// Contract 7: the client stamps each replicated body with the faction the
// host's spawn wrote for the same descriptor, from its class alone.
#[test]
fn client_materialize_derives_the_host_spawn_faction() {
    let mut scene = Scene::new(&[
        (DRONE, Vec3::new(0.0, 0.0, -5.0)),
        (HOSTILE, Vec3::new(2.0, 0.0, -5.0)),
        (DRONE_PROP, Vec3::new(4.0, 0.0, -5.0)),
        (BREAKABLE, Vec3::new(6.0, 0.0, -5.0)),
    ]);
    for (class, faction) in [
        (DRONE, Some(DRONES)),
        (HOSTILE, Some(DEFAULT_ENEMY_FACTION_INDEX)),
        (DRONE_PROP, Some(DRONES)),
        (BREAKABLE, None),
    ] {
        let host = entity_faction(&scene.h.host_registry, scene.host_body(class));
        let client_body = scene.client_body(class);
        assert_eq!(host, faction, "{class} on the host");
        assert_eq!(
            entity_faction(&scene.h.client_registry, client_body),
            host,
            "{class} on the client"
        );
    }
    assert_eq!(
        entity_faction(&scene.h.client_registry, scene.client_shooter),
        spawn_faction(DescriptorSpawnPath::NetworkSlot, None),
    );
    assert_eq!(
        entity_faction(&scene.h.client_registry, scene.client_shooter),
        Some(PLAYER_FACTION_INDEX),
    );
}
