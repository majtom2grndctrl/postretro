//! Cross-stage remote FIRE/HIT coverage owned by netcode.
//!
//! The ingester names sim-owned collision types, so these tests live above sim
//! and exercise one type identity through production FIRE, HIT readiness,
//! ingestion, and fixed-tick AI ordering.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use glam::{Vec2, Vec3};
use postretro_combat_model::{OpenAuthorizedShot, ShotId};
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{
    DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath,
};
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, EntityId, EntityRegistry, EntityTypeDescriptor, FactionRegistry,
    FactionSentimentState, Transform,
};
use postretro_foundation::{
    BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope, MotionVerb,
    PlacementOffset, PlacementRotation, ProjectileBodyVisual, ProjectileDescriptor,
    ProjectileVisual, ResolutionMode, RetaliationDescriptor, SplashDescriptor, WeaponDescriptor,
    WeaponPlacementDescriptor,
};
use postretro_net::wire::{self, ClientMessage, HitDeclaration, HitRecord};
use postretro_scripting_core::data_descriptors::{
    AirParams, CapsuleParams, FallParams, GroundParams, PlayerMovementDescriptor, SlopeParams,
    SpeedParams,
};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

use crate::collision::CollisionWorld;
use crate::kinematic_mover::MoverTickStateTable;
use crate::movement::MovementInput;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::touch::TouchSystem;
use crate::sim::{
    PostMovementCommand, RemotePawnCommand, SimCommand, TickEvents,
    simulate_tick_with_presentation_aim,
};
use crate::weapon::FireButtonState;
use crate::{
    HIT_RANGE_TOLERANCE, HostCommandQueues, MovementOwners, NetworkIdAllocator,
    OpenAuthorizedShots, PendingHitDeclarations, host_take_ready_hit_declarations,
    ingest_hit_declaration_for_test,
};
use postretro_ai::AiRuntime;

const CLIENT_ID: u64 = 7;
const TICK_DT: f32 = 1.0 / 60.0;

struct HostSimulation {
    registry: Rc<RefCell<EntityRegistry>>,
    world: CollisionWorld,
    hit_zones: HitZoneStore,
    descriptors: Vec<EntityTypeDescriptor>,
    progress: ProgressTracker,
    ai: AiRuntime,
    movers: MoverTickStateTable,
    touch: TouchSystem,
    factions: FactionRegistry,
    sentiment: RefCell<FactionSentimentState>,
}

impl HostSimulation {
    fn new(
        registry: Rc<RefCell<EntityRegistry>>,
        world: CollisionWorld,
        descriptors: Vec<EntityTypeDescriptor>,
    ) -> Self {
        Self {
            registry,
            world,
            hit_zones: HitZoneStore::new(),
            descriptors,
            progress: ProgressTracker::new(),
            ai: AiRuntime::noticing_on_sight(),
            movers: MoverTickStateTable::default(),
            touch: TouchSystem::default(),
            factions: FactionRegistry::default(),
            sentiment: RefCell::new(FactionSentimentState::default()),
        }
    }

    fn tick(
        &mut self,
        remote: &[RemotePawnCommand],
        mut ingest: impl FnMut(&mut EntityRegistry, &mut dyn FnMut(&mut EntityRegistry)),
    ) -> TickEvents {
        simulate_tick_with_presentation_aim(
            self.registry.clone(),
            &self.world,
            &self.hit_zones,
            None,
            postretro_collision::EnvironmentView::level_only(0.0),
            false,
            0.0,
            (0.0, 0.0),
            &mut self.progress,
            postretro_ai::tick_runner!(&mut self.ai),
            &[],
            &mut self.movers,
            remote,
            &neutral_command(),
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            TICK_DT,
            &mut self.touch,
            &mut Default::default(),
            &self.descriptors,
            0,
            &self.factions,
            &self.sentiment,
            &Default::default(),
            None,
            &Default::default(),
            None,
            |registry, _, on_impact| ingest(registry, on_impact),
            |_| {},
            crate::sim::TimingGate::OFF,
        )
    }
}

fn neutral_command() -> SimCommand {
    SimCommand {
        quick_button: Default::default(),
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        assist_held: false,
        input_tick: 0,
        secondary_button: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        activation: postretro_foundation::ActivationInput::default(),
        movement: MovementInput {
            wish_dir: Vec2::ZERO,
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        },
        fire_button: FireButtonState {
            pressed: false,
            active: false,
        },
        reload: false,
        firing_slot: 0,
        select_slot: None,
        use_pressed: false,
        drop_pressed: false,
        trade_pressed: false,
    }
}

fn remote_fire(pawn: EntityId, weapon: EntityId, shot_id: ShotId) -> RemotePawnCommand {
    RemotePawnCommand {
        quick: None,
        reload_press_tick: None,
        equip: Default::default(),
        real_command: true,
        rejected_activation: None,
        pawn,
        owner_client_id: CLIENT_ID,
        weapon: Some(weapon),
        shot_id: Some(shot_id),
        fire_tick: 10,
        client_tick: shot_id.client_tick(),
        aim_pitch: 0.0,
        start_aim: None,
        command: SimCommand {
            input_tick: 0,
            activation: postretro_foundation::ActivationInput {
                initiation: Some(shot_id.activation().token),
                ..Default::default()
            },
            fire_button: FireButtonState {
                pressed: true,
                active: true,
            },
            ..neutral_command()
        },
    }
}

fn movement() -> PlayerMovementComponent {
    PlayerMovementComponent::from_descriptor(&PlayerMovementDescriptor {
        sounds: None,
        shared: SlopeParams::footing_only(45.0).into(),
        capsule: CapsuleParams {
            radius: 0.4,
            half_height: 0.8,
            eye_height: 0.5,
        },
        ground: GroundParams {
            speed: SpeedParams {
                walk: 7.0,
                run: 11.0,
                crouch: 3.0,
            },
            accel: 10.0,
            step_height: 0.3,
            friction: GroundParams::DEFAULT_FRICTION,
            stop_speed: GroundParams::DEFAULT_STOP_SPEED,
        },
        air: AirParams {
            forward_steer: 0.0,
            accel: 0.7,
            max_control_speed: 0.5,
            bunny_hop: false,
            jumps: 0,
            jump_velocity: 5.5,
            climb_jump_cap: 5.5,
            jump_ceiling: 0.0,
        },
        fall: FallParams {
            terminal_velocity: 40.0,
        },
        stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
        stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
        dash: None,
        forgiveness: None,
        crouch: None,
        slide: None,
        swim: None,
        vault: None,
        view_feel: None,
    })
}

fn health(hitbox: Option<Hitbox>) -> HealthComponent {
    HealthComponent {
        max: 100.0,
        current: 100.0,
        hitbox,
        death_handled: false,
        pending_kill_credit: None,
        zone_multipliers: Default::default(),
        contributor_ledger: Default::default(),
    }
}

fn target(registry: &mut EntityRegistry, position: Vec3, half_extents: Vec3) -> EntityId {
    let id = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry
        .set_component(
            id,
            health(Some(Hitbox {
                half_extents,
                offset: Vec3::ZERO,
            })),
        )
        .unwrap();
    id
}

fn projectile_weapon(source: &str) -> WeaponComponent {
    WeaponComponent::from_descriptor(&WeaponDescriptor {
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
        range: 100.0,
        primary: postretro_foundation::WeaponActivationDescriptor::single(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        ),
        secondary: None,
        resolution: ResolutionMode::Projectile,
        projectile: Some(ProjectileDescriptor {
            ghost: false,
            speed: 1.0,
            radius: 0.0,
            lifetime_ms: 5_000.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Sprite {
                    sprite: "sprites/projectiles/test.png".into(),
                    size: 0.25,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0; 3],
                    emissive: 0.0,
                    frame_duration_ms: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
        }),
        splash: None,
        credit_source: Some(source.into()),
        viewmodel: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee: Default::default(),
        clips: None,
        glow: None,
        impact: None,
        muzzle_offset: None,
        ammo: None,
        heat: None,
        lower_ms: 0,
        raise_ms: 0,
        block_during_reload: None,
        damage_type: None,
        modes: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
    })
}

fn descriptor(name: &str, placement: WeaponPlacementDescriptor) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.into()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: Some(WeaponDescriptor {
            placement: Some(placement),
            ..projectile_descriptor()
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

fn projectile_descriptor() -> WeaponDescriptor {
    WeaponDescriptor {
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
        range: 2.0,
        primary: postretro_foundation::WeaponActivationDescriptor::single(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        ),
        secondary: None,
        resolution: ResolutionMode::Projectile,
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
        ammo: None,
        heat: None,
        lower_ms: 0,
        raise_ms: 0,
        block_during_reload: None,
        damage_type: None,
        modes: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
    }
}

fn provenance(name: &str) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: name.into(),
        owned_components: BTreeSet::from([DescriptorComponentKind::Weapon]),
        map_overrides: BTreeSet::new(),
        spawn_path: DescriptorSpawnPath::DefaultWeapon,
    }
}

fn wall(z: f32) -> CollisionWorld {
    CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-1.0, -1.0, z),
            Vec3::new(1.0, -1.0, z),
            Vec3::new(1.0, 1.0, z),
            Vec3::new(-1.0, 1.0, z),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

fn authorization(events: &TickEvents) -> OpenAuthorizedShot {
    let [shot] = events.authorized_shots.as_slice() else {
        panic!("production remote FIRE must mint one authorization");
    };
    shot.clone()
}

fn delivered(declaration: HitDeclaration) -> HitDeclaration {
    let ClientMessage::HitDeclaration(result) =
        wire::decode(&wire::encode(&ClientMessage::HitDeclaration(declaration))).unwrap()
    else {
        panic!("wire retains HIT message variant");
    };
    result
}

fn ingest(
    registry: &mut EntityRegistry,
    world: &CollisionWorld,
    allocator: &NetworkIdAllocator,
    owners: &MovementOwners,
    open: &mut OpenAuthorizedShots,
    declaration: &HitDeclaration,
) -> (bool, bool) {
    ingest_under(
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        registry,
        world,
        allocator,
        owners,
        open,
        declaration,
    )
}

/// [`ingest`] reading `friendly_fire`'s rows.
fn ingest_under(
    friendly_fire: postretro_entities::LiveFriendlyFire<'_>,
    registry: &mut EntityRegistry,
    world: &CollisionWorld,
    allocator: &NetworkIdAllocator,
    owners: &MovementOwners,
    open: &mut OpenAuthorizedShots,
    declaration: &HitDeclaration,
) -> (bool, bool) {
    ingest_hit_declaration_for_test(
        registry,
        friendly_fire,
        world,
        &HitZoneStore::new(),
        allocator,
        owners,
        open,
        CLIENT_ID,
        declaration,
    )
}

fn opened(shot: OpenAuthorizedShot) -> OpenAuthorizedShots {
    let mut open = OpenAuthorizedShots::new();
    open.record(shot.shot, shot.owner_client_id);
    open
}

#[test]
fn connected_obstructed_muzzle_declaration_marches_host_splash_from_eye() {
    let name = "weapon.test.obstructed";
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, splash_target) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon(name);
        component.range = 2.0;
        component.muzzle_offset = Some(Vec3::new(0.0, 0.0, -0.8));
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 1.0,
            min_fraction: 0.2,
            self_damage: false,
        });
        component.projectile.as_mut().unwrap().speed = 60.0;
        r.set_component(weapon, component).unwrap();
        r.set_component(weapon, provenance(name)).unwrap();
        let victim = target(&mut r, Vec3::new(0.4, 0.5, -0.2), Vec3::splat(0.1));
        (pawn, weapon, victim)
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let mut host = HostSimulation::new(
        registry.clone(),
        wall(-0.5),
        vec![descriptor(name, WeaponPlacementDescriptor::default())],
    );
    let events = host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {});
    let shot = authorization(&events);
    assert_eq!(shot.shot.fire_origin, Vec3::new(0.0, 0.5, 0.0));
    assert_eq!(
        events.remote_projectile_presentation_launches[0].origin,
        shot.shot.fire_origin
    );

    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    let mut open = opened(shot);
    let declaration = delivered(HitDeclaration {
        shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
        records: vec![HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: u32::MAX,
            point: Vec3::new(0.0, 0.5, -0.5).to_array(),
            zone: None,
        }],
        client_tick: 0,
    });
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &declaration,
        ),
        (true, true)
    );
    assert!(
        registry
            .borrow()
            .get_component::<HealthComponent>(splash_target)
            .unwrap()
            .current
            < 100.0
    );
}

#[test]
fn connected_lateral_muzzle_convergence_matches_host_splash_march() {
    let name = "weapon.test.lateral";
    let placement = WeaponPlacementDescriptor {
        offset: PlacementOffset {
            right: 0.25,
            up: 0.0,
            forward: 0.0,
        },
        rotation: PlacementRotation::default(),
    };
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, direct_target, splash_target) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon(name);
        component.range = 6.0;
        component.muzzle_offset = Some(Vec3::new(1.0, 0.0, -0.5));
        component.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 1.0,
            min_fraction: 1.0,
            self_damage: false,
        });
        component.projectile.as_mut().unwrap().speed = 360.0;
        r.set_component(weapon, component).unwrap();
        r.set_component(weapon, provenance(name)).unwrap();
        let direct = target(&mut r, Vec3::new(0.0, 0.5, -4.0), Vec3::splat(0.2));
        let splash = target(&mut r, Vec3::new(0.75, 0.5, -3.8), Vec3::splat(0.1));
        (pawn, weapon, direct, splash)
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let direct_network_id = allocator.stamp(direct_target);
    let mut host = HostSimulation::new(
        registry.clone(),
        CollisionWorld::new(),
        vec![descriptor(name, placement)],
    );
    let events = host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {});
    let shot = authorization(&events);
    let direction = shot.shot.projectile_direction.unwrap();
    assert!(direction.distance(Vec3::NEG_Z) > 0.1);
    assert_eq!(
        events.remote_projectile_presentation_launches[0].direction,
        direction
    );

    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    let mut open = opened(shot);
    let declaration = delivered(HitDeclaration {
        shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
        records: vec![HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: direct_network_id.0,
            point: Vec3::new(0.0, 0.5, -3.8).to_array(),
            zone: None,
        }],
        client_tick: 0,
    });
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &declaration,
        ),
        (true, true)
    );
    assert_eq!(
        registry
            .borrow()
            .get_component::<HealthComponent>(splash_target)
            .unwrap()
            .current,
        90.0
    );
}

#[test]
fn remote_projectile_contact_within_muzzle_range_validates() {
    let name = "weapon.test.range";
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, victim) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon(name);
        component.range = 2.0;
        component.muzzle_offset = Some(Vec3::new(0.0, 0.0, -1.0));
        r.set_component(weapon, component).unwrap();
        r.set_component(weapon, provenance(name)).unwrap();
        (
            pawn,
            weapon,
            target(&mut r, Vec3::new(0.0, 0.5, -3.49), Vec3::splat(0.5)),
        )
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut host = HostSimulation::new(
        registry.clone(),
        CollisionWorld::new(),
        vec![descriptor(name, WeaponPlacementDescriptor::default())],
    );
    let shot = authorization(&host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {}));
    let max = shot.shot.range * HIT_RANGE_TOLERANCE;
    let contact = shot.shot.fire_origin + Vec3::NEG_Z * (max - 0.01);
    assert!(Vec3::new(0.0, 0.5, 0.0).distance(contact) > max);
    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    let mut open = opened(shot);
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
                records: vec![HitRecord {
                    normal: [0.0, 1.0, 0.0],
                    target: victim_network_id.0,
                    point: contact.to_array(),
                    zone: None,
                }],
                client_tick: 0,
            },
        ),
        (true, true)
    );
}

#[test]
fn rejected_remote_projectile_fire_cannot_later_declare_plausible_damage() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, victim) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon("weapon.test.rejected");
        component.cooldown_remaining_ms = 100.0;
        r.set_component(weapon, component).unwrap();
        (
            pawn,
            weapon,
            target(&mut r, Vec3::new(0.0, 0.5, -5.0), Vec3::splat(0.5)),
        )
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
    let events = host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {});
    assert!(events.authorized_shots.is_empty());
    assert_eq!(
        events.remote_activation_progress[0].advance.rejected,
        Some(shot_id.activation().token)
    );
    assert!(
        events.remote_activation_progress[0]
            .advance
            .attempted
            .is_none()
    );
    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut OpenAuthorizedShots::new(),
            &HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
                records: vec![HitRecord {
                    normal: [0.0, 1.0, 0.0],
                    target: victim_network_id.0,
                    point: Vec3::new(0.0, 0.5, -5.0).to_array(),
                    zone: None,
                }],
                client_tick: 0,
            },
        ),
        (false, false)
    );
    assert_eq!(
        registry
            .borrow()
            .get_component::<HealthComponent>(victim)
            .unwrap()
            .current,
        100.0
    );
}

#[test]
fn connected_client_projectile_declares_later_and_host_applies_authorized_credit() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, victim) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        r.set_component(weapon, projectile_weapon("weapon.test.projectile"))
            .unwrap();
        (
            pawn,
            weapon,
            target(&mut r, Vec3::new(0.0, 0.5, -2.0), Vec3::splat(0.5)),
        )
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
    let shot = authorization(&host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {}));
    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    let mut open = opened(shot);
    let declaration = delivered(HitDeclaration {
        shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
        records: vec![HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: victim_network_id.0,
            point: Vec3::new(0.0, 0.5, -2.0).to_array(),
            zone: None,
        }],
        client_tick: 0,
    });
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &declaration,
        ),
        (true, true)
    );
    let r = registry.borrow();
    let health = r.get_component::<HealthComponent>(victim).unwrap();
    assert_eq!(health.current, 90.0);
    assert_eq!(
        health
            .contributor_ledger
            .recorded_damage_by_source("weapon.test.projectile"),
        Some(10.0)
    );
    let credit = health.contributor_ledger.entries().first().unwrap();
    assert_eq!(credit.last_attacker, Some(pawn));
    assert_eq!(credit.last_weapon, Some(weapon));
}

pub(crate) fn retaliation_graph() -> BehaviorGraphDescriptor {
    BehaviorGraphDescriptor {
        ai: Default::default(),
        envelope: BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "engaged".into(),
            activities: BTreeMap::from([(
                "engaged".into(),
                BehaviorActivityDescriptor {
                    pose: None,
                    flinch_to: None,
                    staggered: false,
                    passes: None,
                    sound: None,
                    animation: None,
                    motion: Some(MotionVerb::ChaseTarget),
                    action: None,
                    on_enter: None,
                    facing: None,
                    reposition: None,
                    attack_turn: None,
                    speed: None,
                    layers: BTreeMap::new(),
                },
            )]),
            transitions: BTreeMap::new(),
        },
        candidate_filter: None,
        retaliation: Some(RetaliationDescriptor::default()),
        patrol: None,
        attacks: BTreeMap::new(),
        engagement_radius: None,
        move_speed: 0.0,
    }
}

fn ai_pawn(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    let id = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    registry.set_component(id, movement()).unwrap();
    registry.set_component(id, health(None)).unwrap();
    id
}

/// Crossfire content between default-enemy NPCs: the mod's same-faction row
/// of 1 keeps their hits on each other landing.
fn infighting_factions() -> postretro_entities::FactionRegistry {
    postretro_entities::FactionRegistry::default()
        .with_friendly_fire(
            Vec::<postretro_entities::FriendlyFireDescriptor>::new(),
            &postretro_entities::FriendlyFireDefaultsDescriptor {
                same_faction: Some(postretro_entities::FriendlyFireRowDescriptor::damage(1.0)),
                cross_faction: None,
            },
        )
        .expect("the infighting default row is valid")
}

fn ai_enemy(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    let id = registry.spawn(Transform {
        position,
        ..Transform::default()
    });
    let mut brain = BrainComponent::from_graph(&retaliation_graph());
    brain.home_anchor = position;
    registry.set_component(id, brain).unwrap();
    registry
        .entity_state_mut(id)
        .unwrap()
        .set("faction", DEFAULT_ENEMY_FACTION_INDEX);
    registry.set_component(id, health(None)).unwrap();
    id
}

pub(crate) fn corpse_shot_rule(shots_pass: bool) -> postretro_entities::LifeStatesDescriptor {
    use postretro_entities::{LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};

    LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: BTreeMap::from([
            ("alive".into(), NpcLifeStateProfile::default()),
            (
                "down".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Down,
                    ..Default::default()
                },
            ),
            (
                "dead".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    shots_pass,
                    splash_pass: false,
                },
            ),
        ])
        .into(),
        rejoin: Default::default(),
        state_ids: BTreeMap::from([("alive".into(), 0), ("dead".into(), 1), ("down".into(), 2)])
            .into(),
        table_revision: 1,
    }
}

#[test]
fn stale_hitscan_uses_current_target_permission_without_recasting_entity_occlusion() {
    for client_shots_pass in [false, true] {
        verify_npc_hitscan("dead", client_shots_pass, false, Some(!client_shots_pass));
    }
}

#[test]
fn loopback_hitscan_reaches_the_selected_corpse_or_down_body() {
    for (state, shots_pass, queued_despawn) in [
        ("dead", true, false),
        ("dead", false, false),
        ("dead", false, true),
        ("down", false, false),
    ] {
        verify_npc_hitscan(state, shots_pass, queued_despawn, None);
    }
}

fn verify_npc_hitscan(
    state: &str,
    client_shots_pass: bool,
    queued_despawn: bool,
    rebound_shots_pass: Option<bool>,
) {
    use crate::collision::MovingBody;
    use crate::collision::moving::CombinedCollisionWorld;
    use crate::weapon::resolve_test_client_shot;

    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let near_position = Vec3::new(0.0, 0.5, -2.0);
    let far_position = Vec3::new(0.0, 0.5, -4.0);
    let mut hitscan = projectile_weapon("weapon.test.corpse_hit");
    hitscan.resolution = ResolutionMode::Hitscan;
    hitscan.projectile = None;
    let (attacker, weapon, near, far) = {
        let mut r = registry.borrow_mut();
        let attacker = ai_pawn(&mut r, Vec3::ZERO);
        let weapon = r.spawn(Transform::default());
        r.set_component(weapon, hitscan.clone()).unwrap();
        let near = ai_enemy(&mut r, near_position);
        let far = ai_enemy(&mut r, far_position);
        r.bind_npc_life_states(near, Some(&corpse_shot_rule(client_shots_pass)), None);
        assert!(r.enter_npc_life_state(near, state));
        assert_eq!(r.rays_pass(near), client_shots_pass);
        if queued_despawn {
            postretro_sim::impact_effects::despawn(&mut r, near, Some(4000.0));
        }
        (attacker, weapon, near, far)
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        allocator.stamp(attacker).0,
        11,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let near_net = allocator.stamp(near);
    let far_net = allocator.stamp(far);
    let mut owners = MovementOwners::new();
    owners.set(attacker, CLIENT_ID);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
    let shot = authorization(&host.tick(&[remote_fire(attacker, weapon, shot_id)], |_, _| {}));
    assert!(!shot.shot.is_projectile);

    let mut client = EntityRegistry::new();
    let client_near = target(&mut client, near_position, Vec3::splat(0.5));
    let client_far = target(&mut client, far_position, Vec3::splat(0.5));
    client.set_replicated_rays_pass(client_near, client_shots_pass);
    let resolution = resolve_test_client_shot(
        None,
        &mut hitscan,
        "weapon.test.corpse_hit",
        0,
        FireButtonState {
            pressed: true,
            active: true,
        },
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        None,
        shot_id.client_tick(),
        &[],
        &[],
        &CombinedCollisionWorld::static_only(&host.world, MovingBody::Nobody),
        &client,
        &HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        TICK_DT,
    )
    .expect("client fires");
    let records =
        crate::local_hits_to_wire_records(&resolution.hits, &resolution.world_contacts, |id| {
            if id == client_near {
                Some(near_net)
            } else if id == client_far {
                Some(far_net)
            } else {
                None
            }
        });
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].target,
        if client_shots_pass {
            far_net.0
        } else {
            near_net.0
        }
    );
    let declaration = delivered(HitDeclaration {
        shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
        records,
        client_tick: 0,
    });
    let mut registry = registry.borrow_mut();
    if let Some(shots_pass) = rebound_shots_pass {
        // The profile changes after the client casts and before its HIT lands.
        registry.bind_npc_life_states(near, Some(&corpse_shot_rule(shots_pass)), Some(state));
    }
    let expected_hit = if client_shots_pass {
        Some(far)
    } else if rebound_shots_pass == Some(true) {
        None
    } else {
        Some(near)
    };
    let mut open = opened(shot);
    assert_eq!(
        ingest(
            &mut registry,
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &declaration
        ),
        (true, expected_hit.is_some())
    );
    for id in [near, far] {
        assert_eq!(
            registry
                .get_component::<HealthComponent>(id)
                .unwrap()
                .current,
            if expected_hit == Some(id) {
                90.0
            } else {
                100.0
            },
            "{state}, queued despawn={queued_despawn}, rebound={rebound_shots_pass:?}",
        );
    }
    let dispatches = registry.take_impact_dispatches();
    assert!(
        dispatches
            .iter()
            .map(|dispatch| dispatch.target)
            .eq(expected_hit)
    );
}

// Regression: ready remote damage must land before this tick's AI candidate snapshot.
#[test]
fn ready_remote_hit_reaches_retaliation_selection_in_the_same_simulation_tick() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (player, victim, attacker, weapon) = {
        let mut r = registry.borrow_mut();
        let player = ai_pawn(&mut r, Vec3::new(3.0, 0.0, 0.0));
        let victim = ai_enemy(&mut r, Vec3::ZERO);
        r.entity_state_mut(victim)
            .unwrap()
            .set("archetype_tolerance", 4.0);
        let attacker = ai_enemy(&mut r, Vec3::new(10.0, 0.0, 0.0));
        r.set_component(attacker, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon("test.crossfire.remote");
        component.resolution = ResolutionMode::Hitscan;
        component.projectile = None;
        component.damage = 8.0;
        component.range = 20.0;
        r.set_component(weapon, component).unwrap();
        (player, victim, attacker, weapon)
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(attacker)).0,
        11,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut owners = MovementOwners::new();
    owners.set(attacker, CLIENT_ID);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
    // The row pins same-tick ordering: the victim decides on every tick.
    host.ai = AiRuntime::deciding_every_tick();
    host.tick(&[], |_, _| {});
    assert_eq!(
        registry
            .borrow()
            .get_component::<BrainComponent>(victim)
            .unwrap()
            .acquired_target,
        Some(player)
    );

    let shot = authorization(&host.tick(&[remote_fire(attacker, weapon, shot_id)], |_, _| {}));
    assert!(!shot.shot.is_projectile);
    let mut open = opened(shot);
    let mut pending = PendingHitDeclarations::new();
    pending.push(
        CLIENT_ID,
        HitDeclaration {
            shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
            records: vec![HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: victim_network_id.0,
                point: Vec3::new(0.0, 0.5, 0.0).to_array(),
                zone: None,
            }],
            client_tick: 0,
        },
    );
    let mut ready =
        host_take_ready_hit_declarations(&HostCommandQueues::new(), &mut open, &mut pending, 11);
    assert_eq!(ready.len(), 1);
    let ingest_world = CollisionWorld::new();
    // Both NPCs carry the default-enemy faction; the crossfire this row pins
    // lands through a declared same-faction row.
    let factions = infighting_factions();
    host.tick(&[], |registry, _| {
        let declaration = ready.pop().unwrap().declaration;
        assert_eq!(
            ingest_under(
                postretro_entities::LiveFriendlyFire::with_empty_overlay(&factions),
                registry,
                &ingest_world,
                &allocator,
                &owners,
                &mut open,
                &declaration,
            ),
            (true, true)
        );
    });

    let r = registry.borrow();
    assert_eq!(
        r.get_component::<HealthComponent>(victim).unwrap().current,
        92.0
    );
    let brain = r.get_component::<BrainComponent>(victim).unwrap();
    assert_eq!(brain.acquired_target, Some(attacker));
    assert_eq!(brain.retaliation_acquired_target, Some(attacker));
}

// AC 12 / P67: a remote shot authorized before its pawn's respawn and declared
// after it still deals its damage, but feeds no NPC's attacker ledger and so
// draws no retaliation, and sets no meter.
#[test]
fn a_remote_shot_declared_before_death_lands_after_the_respawn_and_touches_no_ledger() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (player, victim, attacker, weapon) = {
        let mut r = registry.borrow_mut();
        let player = ai_pawn(&mut r, Vec3::new(3.0, 0.0, 0.0));
        let victim = ai_enemy(&mut r, Vec3::ZERO);
        r.entity_state_mut(victim)
            .unwrap()
            .set("archetype_tolerance", 4.0);
        let attacker = ai_enemy(&mut r, Vec3::new(10.0, 0.0, 0.0));
        r.set_component(attacker, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        let mut component = projectile_weapon("test.crossfire.remote");
        component.resolution = ResolutionMode::Hitscan;
        component.projectile = None;
        component.damage = 8.0;
        component.range = 20.0;
        r.set_component(weapon, component).unwrap();
        (player, victim, attacker, weapon)
    };
    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(attacker)).0,
        11,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut owners = MovementOwners::new();
    owners.set(attacker, CLIENT_ID);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
    // The row pins same-tick ordering: the victim decides on every tick.
    host.ai = AiRuntime::deciding_every_tick();
    host.tick(&[], |_, _| {});
    assert_eq!(
        registry
            .borrow()
            .get_component::<BrainComponent>(victim)
            .unwrap()
            .acquired_target,
        Some(player)
    );

    // The shooter is on its third life when it fires.
    {
        let mut r = registry.borrow_mut();
        let mut movement = r
            .get_component::<PlayerMovementComponent>(attacker)
            .unwrap()
            .clone();
        movement.life_counter = 2;
        r.set_component(attacker, movement).unwrap();
    }
    let shot = authorization(&host.tick(&[remote_fire(attacker, weapon, shot_id)], |_, _| {}));
    assert_eq!(shot.shot.pawn_life, 2, "FIRE stamps the shooter's life");
    assert!(!shot.shot.is_projectile);
    let mut open = opened(shot);
    let mut pending = PendingHitDeclarations::new();
    pending.push(
        CLIENT_ID,
        HitDeclaration {
            shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
            records: vec![HitRecord {
                normal: [0.0, 1.0, 0.0],
                target: victim_network_id.0,
                point: Vec3::new(0.0, 0.5, 0.0).to_array(),
                zone: None,
            }],
            client_tick: 0,
        },
    );
    let mut ready =
        host_take_ready_hit_declarations(&HostCommandQueues::new(), &mut open, &mut pending, 11);
    assert_eq!(ready.len(), 1);
    // The shooter respawns between FIRE and its HIT declaration.
    {
        let mut r = registry.borrow_mut();
        let mut movement = r
            .get_component::<PlayerMovementComponent>(attacker)
            .unwrap()
            .clone();
        movement.life_counter += 1;
        r.set_component(attacker, movement).unwrap();
    }
    let ingest_world = CollisionWorld::new();
    // Both NPCs carry the default-enemy faction; the crossfire this row pins
    // lands through a declared same-faction row.
    let factions = infighting_factions();
    host.tick(&[], |registry, _| {
        let declaration = ready.pop().unwrap().declaration;
        assert_eq!(
            ingest_under(
                postretro_entities::LiveFriendlyFire::with_empty_overlay(&factions),
                registry,
                &ingest_world,
                &allocator,
                &owners,
                &mut open,
                &declaration,
            ),
            (true, true)
        );
    });

    let r = registry.borrow();
    assert_eq!(
        r.get_component::<HealthComponent>(victim).unwrap().current,
        92.0
    );
    let brain = r.get_component::<BrainComponent>(victim).unwrap();
    assert_eq!(brain.recent_attacker(attacker), None, "no ledger entry");
    assert_eq!(brain.awareness.value(attacker), 0.0, "no meter");
    assert_eq!(
        brain.acquired_target,
        Some(player),
        "no retaliation for a shot from before the respawn"
    );
    assert_eq!(brain.retaliation_acquired_target, None);
}

// A player event reads the settled tick: a remote client's HIT that waited on
// this tick's FIRE lands after the fixed-tick sim, with its own death sweep,
// and the frame loop evaluates player events after both. The condition sees
// that damage on the tick it lands, as it sees a host hit.
#[test]
fn a_player_event_sees_a_remote_hit_flushed_after_the_sim_on_the_same_tick() {
    use postretro_entities::ScriptCtx;
    use postretro_foundation::{IrNode, IrValue, Seat};
    use postretro_scripting_core::data_descriptors::{
        NamedReaction, PlayerEventDescriptor, PlayerEventEdge, PlayerEventTrigger,
        PrimitiveDescriptor, ReactionDescriptor,
    };
    use postretro_sim::player_events::{PlayerEventResidual, PlayerEventTable};

    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, weapon, victim) = {
        let mut r = registry.borrow_mut();
        let pawn = r.spawn(Transform::default());
        r.set_component(pawn, movement()).unwrap();
        let weapon = r.spawn(Transform::default());
        r.set_component(weapon, projectile_weapon("weapon.test.projectile"))
            .unwrap();
        // The victim is another seated player.
        let victim = target(&mut r, Vec3::new(0.0, 0.5, -2.0), Vec3::splat(0.5));
        r.set_component(victim, movement()).unwrap();
        r.bind_pawn_seat(victim, Seat(2));
        (pawn, weapon, victim)
    };
    let mut script_ctx = ScriptCtx::new();
    script_ctx.registry = registry.clone();
    {
        let mut data = script_ctx.data_registry.borrow_mut();
        data.set_level_reactions(vec![NamedReaction {
            name: "hurt".to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: "playSound".to_string(),
                target: None,
                kind: None,
                tag: None,
                on_complete: None,
                args: serde_json::json!({ "sound": "hurt" }),
            }),
        }]);
        data.set_level_player_events(vec![PlayerEventDescriptor {
            trigger: PlayerEventTrigger::Edge {
                edge: PlayerEventEdge::Becomes,
                condition: IrNode::Lt {
                    a: Box::new(IrNode::Input {
                        name: "player.health".to_string(),
                        owner: None,
                    }),
                    b: Box::new(IrNode::Const {
                        value: IrValue::Number(95.0),
                    }),
                },
            },
            fire: vec!["hurt".to_string()],
            levels: Vec::new(),
            authored_index: 0,
        }]);
        data.recompose(&[]);
    }
    let mut player_events =
        PlayerEventTable::build(&script_ctx, Default::default(), Default::default(), None);
    let mut residuals: Vec<PlayerEventResidual> = Vec::new();

    let mut allocator = NetworkIdAllocator::new();
    let shot_id = ShotId::from_parts(
        (allocator.stamp(pawn)).0,
        9,
        postretro_foundation::ActivationLane::Primary,
        0,
    );
    let victim_network_id = allocator.stamp(victim);
    let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());

    // Tick N: the sim authorizes the FIRE; the client's HIT waited on it.
    let shot = authorization(&host.tick(&[remote_fire(pawn, weapon, shot_id)], |_, _| {}));
    let mut owners = MovementOwners::new();
    owners.set(pawn, CLIENT_ID);
    let mut open = opened(shot);
    let declaration = delivered(HitDeclaration {
        shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
        records: vec![HitRecord {
            normal: [0.0, 1.0, 0.0],
            target: victim_network_id.0,
            point: Vec3::new(0.0, 0.5, -2.0).to_array(),
            zone: None,
        }],
        client_tick: 0,
    });
    // The post-sim flush and its death sweep, in frame-loop order.
    assert_eq!(
        ingest(
            &mut registry.borrow_mut(),
            &host.world,
            &allocator,
            &owners,
            &mut open,
            &declaration,
        ),
        (true, true)
    );
    let _ = crate::sim::run_death_sweep(&registry);
    // Then the tick settles and player events evaluate.
    player_events.run_tick(&script_ctx, Default::default(), &mut residuals);

    assert_eq!(
        registry
            .borrow()
            .get_component::<HealthComponent>(victim)
            .unwrap()
            .current,
        90.0
    );
    assert_eq!(
        residuals.len(),
        1,
        "the remote hit is seen on the tick it lands"
    );
}

// Regression: pickup can happen after a HIT arrived and before the descriptor
// sweep removes its old NetworkId. Readiness/authorization is not target liveness.
#[test]
fn held_descriptor_ready_and_pending_hits_recheck_ownership_before_sweep() {
    use postretro_entities::components::inventory::Inventory;

    for ready_before_pickup in [true, false] {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let (attacker, weapon, item, holder) = {
            let mut r = registry.borrow_mut();
            let attacker = ai_pawn(&mut r, Vec3::ZERO);
            let weapon = r.spawn(Transform::default());
            let mut component = projectile_weapon("weapon.test.held_hit");
            component.resolution = ResolutionMode::Hitscan;
            component.projectile = None;
            r.set_component(weapon, component.clone()).unwrap();
            let item = target(&mut r, Vec3::new(0.0, 0.5, -2.0), Vec3::splat(0.5));
            r.set_component(item, component).unwrap();
            let holder = r.spawn(Transform::default());
            r.set_component(holder, Inventory::default()).unwrap();
            (attacker, weapon, item, holder)
        };
        let mut allocator = NetworkIdAllocator::new();
        let shot_id = ShotId::from_parts(
            allocator.stamp(attacker).0,
            12,
            postretro_foundation::ActivationLane::Primary,
            0,
        );
        let old_id = allocator.stamp(item);
        let mut owners = MovementOwners::new();
        owners.set(attacker, CLIENT_ID);
        let mut pending = PendingHitDeclarations::new();
        pending.push(
            CLIENT_ID,
            HitDeclaration {
                shot_id: crate::wire_convert::shot_id_to_wire(shot_id),
                records: vec![HitRecord {
                    target: old_id.0,
                    point: [0.0, 0.5, -2.0],
                    normal: [0.0, 0.0, 1.0],
                    zone: None,
                }],
                client_tick: 0,
            },
        );
        let mut host = HostSimulation::new(registry.clone(), CollisionWorld::new(), Vec::new());
        let shot = authorization(&host.tick(&[remote_fire(attacker, weapon, shot_id)], |_, _| {}));
        let mut open = opened(shot);
        let mut ready = if ready_before_pickup {
            host_take_ready_hit_declarations(&HostCommandQueues::new(), &mut open, &mut pending, 12)
        } else {
            Vec::new()
        };
        {
            let mut r = registry.borrow_mut();
            let mut inventory = r.get_component::<Inventory>(holder).unwrap().clone();
            // Inactive slots own their items as strongly as the active slot.
            inventory.wieldables[7] = Some(item);
            r.set_component(holder, inventory).unwrap();
            assert!(r.is_inventory_owned(item));
            r.take_impact_dispatches();
        }
        if !ready_before_pickup {
            ready = host_take_ready_hit_declarations(
                &HostCommandQueues::new(),
                &mut open,
                &mut pending,
                12,
            );
        }
        assert_eq!(ready.len(), 1);
        assert_eq!(allocator.entity_for_network_id(old_id), Some(item));
        let declaration = &ready[0].declaration;
        assert_eq!(
            ingest(
                &mut registry.borrow_mut(),
                &host.world,
                &allocator,
                &owners,
                &mut open,
                declaration
            ),
            (true, false),
            "a ready or post-FIRE pending HIT must refuse the now-held target",
        );
        let mut r = registry.borrow_mut();
        let health = r.get_component::<HealthComponent>(item).unwrap();
        assert!((health.current - 100.0).abs() < f32::EPSILON);
        assert!(health.contributor_ledger.entries().is_empty());
        assert!(r.take_impact_dispatches().is_empty());
    }
}

mod observer_cue_tests;
