//! Shared fixtures for authoritative touch and drop tests.

mod drop_state_tests;
mod drop_world_tests;
mod dropped_auto_guard_tests;
mod dropped_scene;
mod dropped_wieldables_cap_tests;
mod dropped_wieldables_despawn_tests;
mod dropped_wieldables_override_tests;
mod dropped_wieldables_visibility_tests;
mod item_point_tests;
mod level_memory_tests;
mod pickup_sound_tests;
mod pickup_tests;
mod player_release_tests;
mod press_choice_tests;
mod press_routing_tests;
mod quick_melee_ownership_tests;
mod shelf_selling_tests;
mod switches;
mod touch_credits_tests;
mod touch_life_gate_tests;
mod touch_medkit_tests;
mod touch_radius_tests;
mod touch_resource_tests;
mod touch_stress_tests;
mod touch_take_when_tests;
mod trade_wieldable_tests;
mod weapon_if_owned_tests;
mod weapon_when_full_tests;
mod weapon_world_attachments_tests;

use std::collections::{BTreeSet, HashMap};

use glam::{Quat, Vec3};
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::MeshDescriptor;
use postretro_entities::provenance::{
    DescriptorComponentKind, DescriptorMapOverride, DescriptorSpawnPath,
};
use postretro_entities::{
    AmmoReserve, DescriptorProvenance, EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx,
    TouchMode, Transform,
};
use postretro_foundation::defense::HandleRef;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{
    AirParams, AmmoResource, AuthoredHandle, CapsuleParams, FallParams, GiveDescriptor,
    GroundParams, NumberOrIr, PlayerMovementComponent, PlayerMovementDescriptor, ReloadStyle,
    ResolutionMode, SlopeParams, SpeedParams, TouchableDescriptor, WeaponDescriptor,
};

use super::*;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::{CollisionWorld, MovingBody};
use crate::trigger_system::{AuthoritativePlayer, PlayerId};

pub(super) fn movement() -> PlayerMovementComponent {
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

/// Broad walkable floor for drop tests. Keeping it explicit makes the
/// drop contract physical: a drop only succeeds when a forward floor can
/// actually receive the touchable sphere.
pub(super) fn floor_world() -> CollisionWorld {
    let points = vec![
        Vec3::new(-100.0, 0.0, -100.0),
        Vec3::new(100.0, 0.0, -100.0),
        Vec3::new(100.0, 0.0, 100.0),
        Vec3::new(-100.0, 0.0, 100.0),
    ];
    CollisionWorld::from_triangles_for_test(points, vec![[0, 1, 2], [0, 2, 3]])
}

pub(super) fn spawn_player(registry: &mut EntityRegistry, position: Vec3) -> EntityId {
    let pawn = registry.spawn(Transform {
        position,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    registry.set_component(pawn, movement()).unwrap();
    registry.set_component(pawn, Inventory::default()).unwrap();
    registry
        .set_component(pawn, AmmoReserve::default())
        .unwrap();
    pawn
}

pub(super) fn weapon(canonical_name: &str, magazine: u32) -> WeaponComponent {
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
        resolution: ResolutionMode::Hitscan,
        projectile: None,
        splash: None,
        credit_source: Some(canonical_name.to_string()),
        viewmodel: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee: Default::default(),
        clips: None,
        glow: None,
        impact: None,
        muzzle_offset: None,
        ammo: Some(AmmoResource {
            resource: AmmoResource::resource_handle("cells"),
            magazine: Some(magazine),
            cost_per_shot: 1,
            reserve: 0,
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
    })
}

pub(super) fn provenance(canonical_name: &str) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: canonical_name.to_string(),
        owned_components: BTreeSet::from([
            DescriptorComponentKind::Weapon,
            DescriptorComponentKind::Touchable,
        ]),
        map_overrides: BTreeSet::<DescriptorMapOverride>::new(),
        spawn_path: DescriptorSpawnPath::MapPlacement,
    }
}

pub(super) fn spawn_item(
    registry: &mut EntityRegistry,
    canonical_name: &str,
    position: Vec3,
    mode: TouchMode,
    magazine: u32,
) -> EntityId {
    let item = registry.spawn(Transform {
        position,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    registry
        .set_component(item, TouchableComponent { mode, radius: 1.0 })
        .unwrap();
    registry
        .set_component(item, weapon(canonical_name, magazine))
        .unwrap();
    registry
        .set_component(item, provenance(canonical_name))
        .unwrap();
    registry
        .set_component(item, MeshComponent::stateless("test-item.glb".to_string()))
        .unwrap();
    item
}

pub(super) fn players(pairs: &[(PlayerId, EntityId)]) -> Vec<AuthoritativePlayer> {
    pairs
        .iter()
        .map(|&(id, pawn)| AuthoritativePlayer { id, pawn })
        .collect()
}

pub(super) fn tick(
    system: &mut TouchSystem,
    registry: &mut EntityRegistry,
    players: &[AuthoritativePlayer],
    pressed: &[(PlayerId, bool)],
) -> Vec<EntityId> {
    let pressed = pressed.iter().copied().collect();
    system
        .run_authoritative_tick(
            registry,
            &CombinedCollisionWorld::static_only(&floor_world(), MovingBody::Player),
            &[],
            players,
            &pressed,
            &HashMap::new(),
            None,
        )
        .repointed_pawns
}

pub(super) fn tick_with_edges(
    system: &mut TouchSystem,
    registry: &mut EntityRegistry,
    collision_world: &CollisionWorld,
    descriptors: &[EntityTypeDescriptor],
    players: &[AuthoritativePlayer],
    use_pressed: &[(PlayerId, bool)],
    drop_pressed: &[(PlayerId, bool)],
) -> TouchTickEvents {
    let use_pressed = use_pressed.iter().copied().collect();
    let drop_pressed = drop_pressed.iter().copied().collect();
    system.run_authoritative_tick(
        registry,
        &CombinedCollisionWorld::static_only(collision_world, MovingBody::Player),
        descriptors,
        players,
        &use_pressed,
        &drop_pressed,
        None,
    )
}

/// What a press of `use` would take for the local player of `pawn`.
pub(super) fn prompted(system: &TouchSystem, pawn: EntityId) -> Option<EntityId> {
    let choice = system.choice(PlayerId::Local(pawn));
    choice.by_use.map(|choice| choice.item)
}

/// A tick of `ctx`'s registry, whose items read and give its slots.
pub(super) fn tick_scripted(
    system: &mut TouchSystem,
    ctx: &ScriptCtx,
    descriptors: &[EntityTypeDescriptor],
    pawns: &[EntityId],
    pressed: &[EntityId],
) -> TouchTickEvents {
    let roster: Vec<_> = pawns
        .iter()
        .map(|&pawn| (PlayerId::Local(pawn), pawn))
        .collect();
    let pressed = pressed
        .iter()
        .map(|&pawn| (PlayerId::Local(pawn), true))
        .collect();
    system.run_authoritative_tick(
        &mut ctx.registry.borrow_mut(),
        &CombinedCollisionWorld::static_only(&floor_world(), MovingBody::Player),
        descriptors,
        &players(&roster),
        &pressed,
        &HashMap::new(),
        Some(ctx),
    )
}

pub(super) fn drop_descriptor(
    canonical_name: &str,
    mode: TouchMode,
    radius: f32,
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
            range: 100.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                100.0,
            ),
            secondary: None,
            resolution: ResolutionMode::Hitscan,
            projectile: None,
            splash: None,
            credit_source: Some(canonical_name.to_string()),
            viewmodel: None,
            placement: None,
            viewmodel_motion: None,
            quick_melee: Default::default(),
            clips: None,
            glow: None,
            impact: None,
            muzzle_offset: None,
            ammo: Some(AmmoResource {
                resource: AmmoResource::resource_handle("cells"),
                magazine: Some(7),
                cost_per_shot: 1,
                reserve: 0,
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
        touchable: Some(TouchableDescriptor {
            mode,
            radius,
            ..TouchableDescriptor::default()
        }),
        mesh: Some(MeshDescriptor {
            model: "dropped-item.glb".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        }),
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(super) fn held_item(registry: &mut EntityRegistry, pawn: EntityId, item: EntityId) {
    let _ = registry.remove_component::<TouchableComponent>(item);
    let _ = registry.remove_component::<MeshComponent>(item);
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(item);
    registry.set_component(pawn, inventory).unwrap();
}

pub(super) fn spawn_player_with_health(
    registry: &mut EntityRegistry,
    position: Vec3,
    current: f32,
    max: f32,
) -> EntityId {
    let pawn = spawn_player(registry, position);
    registry
        .set_component(
            pawn,
            HealthComponent {
                max,
                current,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
    pawn
}

pub(super) fn health_give(amount: f32) -> GiveDescriptor {
    GiveDescriptor::Health {
        amount: NumberOrIr::Literal(amount),
    }
}

pub(super) fn resource_give(name: &str, amount: f32) -> GiveDescriptor {
    GiveDescriptor::Resource {
        resource: AuthoredHandle::from_handle(&HandleRef::Resource {
            name: name.to_string(),
        }),
        amount: NumberOrIr::Literal(amount),
    }
}

pub(super) fn install_resource_limits(registry: &mut EntityRegistry, pairs: &[(&str, f32)]) {
    let declarations = pairs
        .iter()
        .map(|&(name, max)| ResourceDeclaration {
            name: name.to_string(),
            max: NumberOrIr::Literal(max),
            refill: None,
        })
        .collect();
    registry.set_resource_vocabulary(std::sync::Arc::new(ResourceVocabulary {
        resources: declarations,
    }));
}

pub(super) fn non_weapon_descriptor(
    canonical_name: &str,
    mode: TouchMode,
    radius: f32,
    gives: Vec<GiveDescriptor>,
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
        weapon: None,
        weapon_speed: None,
        touchable: Some(TouchableDescriptor {
            mode,
            radius,
            label: None,
            gives,
            ..TouchableDescriptor::default()
        }),
        mesh: Some(MeshDescriptor {
            model: "test-give-item.glb".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        }),
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(super) fn spawn_give_item(
    registry: &mut EntityRegistry,
    descriptor: &EntityTypeDescriptor,
    position: Vec3,
) -> EntityId {
    let canonical_name = descriptor.canonical_name.as_deref().unwrap();
    let touchable = descriptor.touchable.as_ref().unwrap();
    let item = registry.spawn(Transform {
        position,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    registry
        .set_component(item, TouchableComponent::from_descriptor(touchable))
        .unwrap();
    registry
        .set_component(
            item,
            DescriptorProvenance {
                canonical_name: canonical_name.to_string(),
                owned_components: BTreeSet::from([
                    DescriptorComponentKind::Touchable,
                    DescriptorComponentKind::Mesh,
                ]),
                map_overrides: BTreeSet::<DescriptorMapOverride>::new(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
    registry
        .set_component(
            item,
            MeshComponent::stateless("test-give-item.glb".to_string()),
        )
        .unwrap();
    item
}
