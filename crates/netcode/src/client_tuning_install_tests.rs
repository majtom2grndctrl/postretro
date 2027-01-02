// A connected client's pawn inventory composes only from the host's tuning
// payload, whichever of baseline and payload lands first.
// See: context/lib/networking.md §What gates, and what replicates instead

use super::*;
use postretro_combat_model::CarriedState;
use postretro_entities::components::inventory::{Inventory, WIELDABLE_SLOT_CAPACITY};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{ComponentKind, Transform};
use postretro_foundation::{ResolutionMode, WeaponDescriptor};
use postretro_test_log_capture::LogCapture;
use std::net::{Ipv4Addr, SocketAddr};

mod life_state_backlog;
mod life_state_pin;

const PAWN: NetworkId = NetworkId(7);
/// The only weapon in the client's own player loadout; the host never names it.
const CLIENT_OWN_WEAPON: &str = "local_pistol";

fn weapon(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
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
            range: 64.0,
            primary: postretro_foundation::WeaponActivationDescriptor::single(
                postretro_foundation::ActivationTrigger::Press,
                120.0,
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
            ammo: None,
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

fn player(loadout: &[&str]) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some("player".to_string()),
        inventory: Some(postretro_entities::InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: loadout.iter().map(|name| (*name).to_string()).collect(),
            slots: None,
            when_full: Default::default(),
        }),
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

/// Every weapon either peer names, under the client's own player loadout.
fn client_descriptors() -> Vec<EntityTypeDescriptor> {
    [CLIENT_OWN_WEAPON, "shotgun", "rifle", "plasma"]
        .into_iter()
        .map(weapon)
        .chain([player(&[CLIENT_OWN_WEAPON])])
        .collect()
}

fn environment() -> EnvironmentTuning {
    EnvironmentTuning {
        level_gravity: -9.81,
        fluids: Default::default(),
        status_names: Vec::new(),
    }
}

/// The payload the host builds for a pawn it composed from `slots`, active on
/// `active` (a carried selection), with every weapon's range set to `range`.
fn host_payload(slots: &[(usize, &str)], active: usize, range: f32) -> TuningPayload {
    host_payload_with(slots, active, |weapon| weapon.range = range)
}

/// [`host_payload`] with `author` applied to every weapon the host registers.
fn host_payload_with(
    slots: &[(usize, &str)],
    active: usize,
    author: impl Fn(&mut WeaponDescriptor),
) -> TuningPayload {
    let descriptors: Vec<_> = slots
        .iter()
        .map(|&(_, name)| {
            let mut descriptor = weapon(name);
            author(descriptor.weapon.as_mut().unwrap());
            descriptor
        })
        .chain([player(&[])])
        .collect();
    let carried = CarriedState {
        wieldables: std::array::from_fn(|slot| {
            slots
                .iter()
                .find(|&&(at, _)| at == slot)
                .map(|&(_, name)| name.to_string())
        }),
        active_slot: active,
        ..Default::default()
    };
    let mut host = EntityRegistry::new();
    let pawn =
        crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn_with_carried_loadout(
            &crate::scripting::map_entity::MapEntity {
                map_ordinal: None,
                classname: "player_spawn".into(),
                origin: glam::Vec3::ZERO,
                angles: glam::Vec3::ZERO,
                key_values: Default::default(),
                tags: Vec::new(),
            },
            &descriptors,
            &mut host,
            None,
            Some(&carried),
        )
        .expect("the host composes its copy of the pawn");
    tuning_payload_for_pawn(&host, pawn, &descriptors, None, &environment(), &[], 0)
}

fn bytes(payload: &TuningPayload) -> Vec<u8> {
    tuning_payload::encode_tuning_payload(payload)
}

#[test]
fn tuning_payload_built_from_a_weapon_with_a_motion_profile_is_byte_identical() {
    use postretro_foundation::{
        ViewmodelKick, ViewmodelMotionDescriptor, ViewmodelMotionGroup, ViewmodelMotionPose,
    };
    let slots = [(0, "shotgun"), (1, "rifle")];
    let profiled = host_payload_with(&slots, 0, |weapon| {
        weapon.viewmodel_motion = Some(ViewmodelMotionDescriptor {
            lowered: Some(ViewmodelMotionGroup::Off),
            fire_kick: Some(ViewmodelMotionGroup::On(ViewmodelKick {
                pose: ViewmodelMotionPose::default(),
                tension: 18.0,
            })),
            ..Default::default()
        });
    });
    let plain = host_payload_with(&slots, 0, |_| {});
    let text = String::from_utf8(bytes(&profiled)).unwrap();
    assert_eq!(
        text,
        String::from_utf8(bytes(&plain)).unwrap(),
        "motion is local presentation: a profile never changes what the host sends"
    );
    assert!(!text.contains("iewmodel"), "{text}");
}

fn client_endpoint() -> NetEndpoint {
    NetEndpoint::from_role(
        &NetRole::Connect {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
        },
        None,
    )
    .unwrap()
    .unwrap()
}

fn installed(endpoint: &NetEndpoint) -> Option<&TuningPayload> {
    match endpoint {
        NetEndpoint::Client { tuning, .. } => tuning.as_deref(),
        NetEndpoint::Host { .. } => None,
    }
}

/// Arm a fresh local pawn as an applied `local_player` record does: map it,
/// then materialize it against whatever payload the endpoint holds.
fn arm(endpoint: &mut NetEndpoint, registry: &mut EntityRegistry) -> EntityId {
    let pawn = registry.spawn(Transform::default());
    let NetEndpoint::Client { replication, .. } = endpoint else {
        unreachable!();
    };
    replication.arm_local_pawn_for_test(PAWN, pawn);
    rearm(endpoint, registry);
    pawn
}

/// Re-apply the armed pawn's record, as every later `local_player` snapshot
/// and a full baseline refresh do.
fn rearm(endpoint: &NetEndpoint, registry: &mut EntityRegistry) {
    let NetEndpoint::Client { replication, .. } = endpoint else {
        unreachable!();
    };
    let armed = replication.armed_local_pawn().unwrap();
    let tuning = installed(endpoint);
    remote_materialize::materialize_armed_local_pawn(
        &armed,
        &client_descriptors(),
        registry,
        tuning.and_then(|payload| payload.movement.as_ref()),
        tuning,
        false,
        &Default::default(),
    );
}

fn install(endpoint: &mut NetEndpoint, registry: &mut EntityRegistry, payload: &[u8]) {
    endpoint.install_tuning_payload(payload, registry, &client_descriptors());
}

fn inventory(registry: &EntityRegistry, pawn: EntityId) -> Option<Inventory> {
    registry.get_component::<Inventory>(pawn).ok().cloned()
}

/// The canonical name in each slot of `pawn`'s inventory.
fn layout(registry: &EntityRegistry, pawn: EntityId) -> Vec<Option<String>> {
    inventory(registry, pawn)
        .expect("the pawn holds an inventory")
        .wieldables
        .iter()
        .map(|weapon| {
            weapon.map(|weapon| {
                registry
                    .get_component::<DescriptorProvenance>(weapon)
                    .unwrap()
                    .canonical_name
                    .clone()
            })
        })
        .collect()
}

fn expected_layout(slots: &[(usize, &str)]) -> Vec<Option<String>> {
    (0..WIELDABLE_SLOT_CAPACITY)
        .map(|slot| {
            slots
                .iter()
                .find(|&&(at, _)| at == slot)
                .map(|&(_, name)| name.to_string())
        })
        .collect()
}

/// No weapon instance anywhere in the client registry, so nothing came from
/// its own loadout either.
fn assert_no_weapon(registry: &EntityRegistry, when: &str) {
    assert_eq!(
        registry.iter_with_kind(ComponentKind::Weapon).count(),
        0,
        "{when}: a weapon instance exists"
    );
}

const HOST_SLOTS: [(usize, &str); 2] = [(0, "shotgun"), (2, "plasma")];

// Regression: a pawn baseline that armed before the host's payload composed
// from the client's own descriptor, and the late payload then adopted its
// spawn slot. The armed pawn now holds nothing until the payload installs,
// which composes the host's layout once, on its spawn slot.
#[test]
fn late_tuning_install_composes_from_the_payload_alone() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    assert!(
        inventory(&registry, pawn).is_none(),
        "armed, payload in flight"
    );
    assert_no_weapon(&registry, "before the payload");
    rearm(&endpoint, &mut registry);
    assert!(
        inventory(&registry, pawn).is_none(),
        "a re-arm composes nothing"
    );

    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );

    assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));
    let composed = inventory(&registry, pawn).unwrap();
    assert_eq!((composed.active_slot, composed.spawn_active_slot), (2, 2));
    assert_eq!(registry.iter_with_kind(ComponentKind::Weapon).count(), 2);
}

#[test]
fn late_tuning_install_with_an_empty_spawn_slot_composes_on_the_first_populated_slot() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    let payload = host_payload(&HOST_SLOTS, 2, 96.0).with_spawn_active_slot(1);

    install(&mut endpoint, &mut registry, &bytes(&payload));

    let composed = inventory(&registry, pawn).unwrap();
    assert_eq!((composed.active_slot, composed.spawn_active_slot), (0, 0));
}

// P9: an all-empty payload composes an empty inventory; a later payload that
// adds a weapon fills that slot through the merge and makes it active, while
// `spawn_active_slot` keeps its composed value.
#[test]
fn late_empty_payload_composes_every_slot_empty_and_a_later_fill_activates_it() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);

    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&[], 0, 96.0)),
    );
    let empty = inventory(&registry, pawn).expect("an empty payload still composes");
    assert!(empty.wieldables.iter().all(Option::is_none));
    assert_eq!(empty.active_slot, 0);
    assert_no_weapon(&registry, "after an empty payload");

    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&[(2, "plasma")], 2, 96.0)),
    );
    let filled = inventory(&registry, pawn).unwrap();
    assert_eq!(layout(&registry, pawn), expected_layout(&[(2, "plasma")]));
    assert_eq!(filled.active_slot, 2, "the first weapon becomes active");
    assert_eq!(
        filled.spawn_active_slot, 0,
        "filled by the merge, not recomposed"
    );
}

// P1: Control drains before Snapshot, so a payload in the same frame as the
// baseline installs with no armed pawn and the arm composes once from it.
#[test]
fn payload_before_the_arm_composes_once_on_the_spawn_slot() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );
    assert_no_weapon(&registry, "no pawn to compose for");

    let pawn = arm(&mut endpoint, &mut registry);

    assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));
    let composed = inventory(&registry, pawn).unwrap();
    assert_eq!((composed.active_slot, composed.spawn_active_slot), (2, 2));
    rearm(&endpoint, &mut registry);
    assert_eq!(
        inventory(&registry, pawn).unwrap().wieldables,
        composed.wieldables
    );
}

// P4: a second payload retunes each same-canonical instance in place, keeping
// its magazine and live timers, and never re-applies its spawn slot to the
// selection the player left untouched.
#[test]
fn second_payload_retunes_in_place_and_leaves_the_active_slot() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );
    let composed = inventory(&registry, pawn).unwrap();
    let plasma = composed.wieldables[2].unwrap();
    let mut live = registry
        .get_component::<WeaponComponent>(plasma)
        .unwrap()
        .clone();
    live.magazine = 3;
    live.cooldown_remaining_ms = 47.0;
    registry.set_component(plasma, live).unwrap();

    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 0, 140.0)),
    );

    let after = inventory(&registry, pawn).unwrap();
    assert_eq!(after.wieldables, composed.wieldables, "same instances");
    assert_eq!(
        (after.active_slot, after.spawn_active_slot),
        (2, 2),
        "a later payload never moves the selection"
    );
    let retuned = registry.get_component::<WeaponComponent>(plasma).unwrap();
    assert_eq!(retuned.range, 140.0, "the new tuning applied");
    assert_eq!(retuned.magazine, 3);
    assert_eq!(retuned.cooldown_remaining_ms, 47.0);
}

// P3: every applied local record re-arms. After the player switched off the
// composed slot, a re-arm merges only: no recompose, no move.
#[test]
fn rearm_after_a_switch_neither_recomposes_nor_moves_the_active_slot() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );
    let mut switched = inventory(&registry, pawn).unwrap();
    switched.active_slot = 0;
    switched.switch_origin = Some(2);
    registry.set_component(pawn, switched.clone()).unwrap();

    for _ in 0..3 {
        rearm(&endpoint, &mut registry);
    }
    // The same payload resent: an unchanged pawn tuning installs nothing.
    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );

    let after = inventory(&registry, pawn).unwrap();
    assert_eq!(after.wieldables, switched.wieldables);
    assert_eq!(after.active_slot, 0);
    assert_eq!(registry.iter_with_kind(ComponentKind::Weapon).count(), 2);
}

// P6–P8: a payload failing its epoch check before composition composes
// nothing and logs; the next good one composes from itself; a failure after
// composition keeps the inventory (E16 O42).
#[test]
fn tuning_failure_before_composition_composes_nothing_and_after_keeps_the_inventory() {
    let capture = LogCapture::start();
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    let mut stale: serde_json::Value =
        serde_json::from_slice(&bytes(&host_payload(&HOST_SLOTS, 2, 96.0))).unwrap();
    stale["epoch"] = serde_json::json!(postretro_combat_model::TUNING_PAYLOAD_EPOCH - 1);
    let stale = serde_json::to_vec(&stale).unwrap();

    install(&mut endpoint, &mut registry, &stale);
    capture.assert_logged(
        log::Level::Error,
        "[Net] tuning payload epoch/decode failure",
    );
    assert!(installed(&endpoint).is_none());
    assert!(inventory(&registry, pawn).is_none());
    assert_no_weapon(&registry, "after a failed payload");

    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
    );
    assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));
    let composed = inventory(&registry, pawn).unwrap();
    assert_eq!(composed.active_slot, 2);

    install(&mut endpoint, &mut registry, &stale);
    assert!(installed(&endpoint).is_none());
    assert_eq!(
        inventory(&registry, pawn).unwrap(),
        composed,
        "kept as it was"
    );
}

// P12, P13: a demotion or level unload drops the installed payload. A pawn
// armed after either holds nothing until the next payload installs; it never
// composes from the previous payload or the client's own descriptor.
#[test]
fn client_demotion_or_unload_before_the_payload_composes_nothing_until_the_next() {
    for demote in [true, false] {
        let mut registry = EntityRegistry::new();
        let mut endpoint = client_endpoint();
        let old = arm(&mut endpoint, &mut registry);
        install(
            &mut endpoint,
            &mut registry,
            &bytes(&host_payload(&[(0, "rifle")], 0, 96.0)),
        );
        assert_eq!(layout(&registry, old), expected_layout(&[(0, "rifle")]));

        if demote {
            endpoint.demote_client_state(&mut registry);
            assert!(!registry.exists(old), "demotion despawns the mapped pawn");
        } else {
            endpoint.reset_level_scoped_client_state(&mut registry);
            // Level unload clears the registry.
            registry = EntityRegistry::new();
        }
        assert!(installed(&endpoint).is_none(), "the payload is dropped");

        let pawn = arm(&mut endpoint, &mut registry);
        assert!(inventory(&registry, pawn).is_none(), "demote {demote}");
        assert_no_weapon(&registry, "re-armed before the next payload");

        install(
            &mut endpoint,
            &mut registry,
            &bytes(&host_payload(&HOST_SLOTS, 2, 96.0)),
        );
        assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));
        assert_eq!(inventory(&registry, pawn).unwrap().active_slot, 2);
    }
}

// With adoption gone, a host that drops its active weapon and the client agree
// only because the merge's release repoints to the first populated slot, the
// same rule the host's drop applies.
#[test]
fn later_payload_dropping_the_active_weapon_lands_where_the_host_does() {
    let three = [(0, "shotgun"), (1, "rifle"), (2, "plasma")];
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    install(
        &mut endpoint,
        &mut registry,
        &bytes(&host_payload(&three, 2, 96.0)),
    );
    let plasma = inventory(&registry, pawn).unwrap().wieldables[2].unwrap();

    // The host dropped the plasma: its slot empties and the host repoints to
    // the first populated slot, 0.
    let mut dropped = host_payload(&three, 2, 96.0);
    dropped.wieldables[2] = None;
    install(&mut endpoint, &mut registry, &bytes(&dropped));

    assert_eq!(layout(&registry, pawn), expected_layout(&three[..2]));
    assert_eq!(inventory(&registry, pawn).unwrap().active_slot, 0);
    assert!(
        !registry.exists(plasma),
        "the released instance is despawned"
    );
}

fn tuning_generation(endpoint: &NetEndpoint) -> u64 {
    match endpoint {
        NetEndpoint::Client {
            tuning_generation, ..
        } => *tuning_generation,
        NetEndpoint::Host { .. } => unreachable!(),
    }
}

// O17: a host selection resends the payload with only the slot's applied
// mode changed, and a same-weapon pickup with only its host instance and mode
// changed. Neither is pawn tuning: the generation holds, so the pawn's
// movement and bindings are not rebuilt, and the compare allocates nothing.
// The pickup's row still reaches the slot on arrival.
#[test]
fn host_instance_and_mode_resends_keep_the_tuning_generation() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    let first = host_payload(&HOST_SLOTS, 0, 96.0);
    install(&mut endpoint, &mut registry, &bytes(&first));
    let generation = tuning_generation(&endpoint);
    let shotgun = inventory(&registry, pawn).unwrap().wieldables[0].unwrap();
    let host_instance = first.wieldables[0].as_ref().unwrap().instance;
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(shotgun)
            .unwrap()
            .host_instance,
        Some(host_instance)
    );

    let mut selected = first.clone();
    selected.wieldables[0].as_mut().unwrap().applied_mode = 7;
    let probe = postretro_sim::alloc_probe::AllocSnapshot::arm();
    let same = first.same_pawn_tuning(&selected);
    assert_eq!(probe.allocs_since(), 0, "the compare allocates nothing");
    assert!(same);
    install(&mut endpoint, &mut registry, &bytes(&selected));
    assert_eq!(tuning_generation(&endpoint), generation, "a host selection");

    let mut picked_up = selected.clone();
    picked_up.wieldables[0].as_mut().unwrap().instance = host_instance.wrapping_add(1);
    install(&mut endpoint, &mut registry, &bytes(&picked_up));
    assert_eq!(tuning_generation(&endpoint), generation, "a pickup");
    assert_eq!(
        inventory(&registry, pawn).unwrap().wieldables[0],
        Some(shotgun),
        "the same weapon keeps its local instance"
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(shotgun)
            .unwrap()
            .host_instance,
        Some(host_instance.wrapping_add(1)),
        "the pickup reaches the slot without a rebuild"
    );

    let mut retuned = picked_up.clone();
    retuned.wieldables[0].as_mut().unwrap().range = 140.0;
    install(&mut endpoint, &mut registry, &bytes(&retuned));
    assert_ne!(tuning_generation(&endpoint), generation, "gameplay tuning");
}

#[test]
fn life_state_o14_profile_only_payload_restamps_rebuild_before_or_after_snapshots_without_reset() {
    use crate::predict_reconcile_harness_test_fixtures::{GRAVITY, floor_world, player_descriptor};
    use postretro_foundation::{LifeStateProfile, PlayerMovementComponent};

    for snapshots_first in [false, true] {
        let mut endpoint = client_endpoint();
        let mut registry = EntityRegistry::new();
        let mut previous_profile = LifeStateProfile::default();
        previous_profile.movement.speed_scale = 0.3;
        previous_profile.fire = false;
        let mut initial = TuningPayload::new(
            Some(player_descriptor()),
            TuningPayload::empty_wieldables(),
            environment(),
        );
        initial.life_state_names = vec![(0, "alive".into()), (1, "down".into())];
        initial.life_state_profiles = vec![(1, previous_profile)];
        initial.life_state_table_revision = 9;
        install(&mut endpoint, &mut registry, &bytes(&initial));
        let pawn = arm(&mut endpoint, &mut registry);
        let NetEndpoint::Client { prediction, .. } = &mut endpoint else {
            unreachable!()
        };
        prediction.arm(PAWN, pawn);
        prediction.mark_first_record_adopted();

        let world = floor_world();
        let merge = |endpoint: &mut NetEndpoint, registry: &mut EntityRegistry, elapsed: u32| {
            let mut wire = movement_state::movement_state_to_wire(
                registry
                    .get_component::<PlayerMovementComponent>(pawn)
                    .unwrap(),
                0.0,
            );
            wire.life_state = 1;
            wire.life_state_table_revision = 9;
            wire.life_state_elapsed_ticks = elapsed;
            let transform = *registry.get_component::<Transform>(pawn).unwrap();
            let NetEndpoint::Client {
                prediction,
                life_state_tables,
                ..
            } = endpoint
            else {
                unreachable!()
            };
            reconcile::reconcile_local_pawn_with_mover_history(
                registry,
                prediction,
                pawn,
                transform,
                Some(&wire),
                Some(0),
                elapsed,
                None,
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                postretro_foundation::TICK_DURATION.as_secs_f32(),
                life_state_tables,
            )
            .unwrap();
        };
        merge(&mut endpoint, &mut registry, 123);
        assert!(
            !registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .life_fire
        );
        let generation_before = match &endpoint {
            NetEndpoint::Client {
                tuning_generation, ..
            } => *tuning_generation,
            NetEndpoint::Host { .. } => unreachable!(),
        };
        let mut changed = initial.clone();
        changed.life_state_profiles[0].1.movement.speed_scale = 0.6;
        changed.life_state_profiles[0].1.fire = true;
        assert_ne!(initial, changed);
        assert_eq!(
            initial.life_state_table_revision,
            changed.life_state_table_revision
        );
        assert_eq!(
            initial.movement, changed.movement,
            "only life profiles changed"
        );
        let mut elapsed_at_install = 123;
        if snapshots_first {
            // A profile-only reload keeps the revision, so these records still
            // resolve under the old installed profile until Control arrives.
            for elapsed in [125, 127] {
                merge(&mut endpoint, &mut registry, elapsed);
                let movement = registry
                    .get_component::<PlayerMovementComponent>(pawn)
                    .unwrap();
                assert!(!movement.life_fire);
                assert!((movement.life_speed_scale - 0.3).abs() < f32::EPSILON);
            }
            elapsed_at_install = 127;
        }
        install(&mut endpoint, &mut registry, &bytes(&changed));
        let NetEndpoint::Client {
            tuning_generation,
            applied_movement_tuning_generation,
            ..
        } = &endpoint
        else {
            unreachable!()
        };
        assert_ne!(
            *tuning_generation, generation_before,
            "profile-only payload must drive the production tuning rebuild"
        );
        assert_eq!(tuning_generation, applied_movement_tuning_generation);
        let rebuilt = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap();
        assert_eq!(
            (
                rebuilt.life_state,
                rebuilt.life_state_table_revision,
                rebuilt.life_state_elapsed_ticks
            ),
            (1, 9, elapsed_at_install)
        );
        assert!(rebuilt.life_fire);
        assert!((rebuilt.life_speed_scale - 0.6).abs() < f32::EPSILON);
        merge(&mut endpoint, &mut registry, 129);
        let merged = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap();
        assert_eq!(
            (
                merged.life_state,
                merged.life_state_table_revision,
                merged.life_state_elapsed_ticks
            ),
            (1, 9, 129)
        );
        assert!(merged.life_fire);
        assert!((merged.life_speed_scale - 0.6).abs() < f32::EPSILON);
    }
}

/// The quick-melee weapon's name on `pawn`, and the instance.
fn quick_melee(registry: &EntityRegistry, pawn: EntityId) -> Option<(String, EntityId)> {
    let weapon = inventory(registry, pawn)?.quick_melee()?;
    let provenance = registry.get_component::<DescriptorProvenance>(weapon);
    Some((provenance.unwrap().canonical_name.clone(), weapon))
}

#[test]
fn a_clients_quick_melee_is_the_weapon_the_host_names_and_never_its_own() {
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    // One row borrowed from a slot is as good as any for the client's half.
    let naming = |name: Option<&str>, range| {
        let row = name.map(|name| {
            let donor = host_payload(&[(0, name)], 0, range);
            donor.wieldables[0].clone().unwrap()
        });
        bytes(
            &host_payload(&HOST_SLOTS, 2, 96.0)
                .with_quick_melee(name.map(String::from), row.into_iter().collect()),
        )
    };

    install(&mut endpoint, &mut registry, &naming(Some("rifle"), 3.0));
    let (name, composed) = quick_melee(&registry, pawn).expect("the host names one");
    assert_eq!(name, "rifle");
    assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));

    install(&mut endpoint, &mut registry, &naming(Some("rifle"), 4.0));
    assert_eq!(
        quick_melee(&registry, pawn),
        Some((name, composed)),
        "retuned in place"
    );
    let host_instance = |registry: &EntityRegistry| {
        let weapon = registry.get_component::<WeaponComponent>(composed);
        weapon.unwrap().host_instance
    };
    let before = host_instance(&registry).expect("the host's");
    let mut made_anew = host_payload(&HOST_SLOTS, 2, 96.0).with_quick_melee(
        Some("rifle".to_string()),
        vec![
            host_payload(&[(0, "rifle")], 0, 4.0).wieldables[0]
                .clone()
                .unwrap(),
        ],
    );
    made_anew.quick_weapons[0].instance = before + 1;
    install(&mut endpoint, &mut registry, &bytes(&made_anew));
    assert_eq!(
        host_instance(&registry),
        Some(before + 1),
        "one the host made anew, as when its gun is dropped and taken again"
    );
    let retuned = registry.get_component::<WeaponComponent>(composed).unwrap();
    assert_eq!(retuned.range, 4.0);

    install(&mut endpoint, &mut registry, &naming(None, 0.0));
    assert_eq!(quick_melee(&registry, pawn), None, "the host names none");
    assert!(!registry.exists(composed));
    assert_eq!(layout(&registry, pawn), expected_layout(&HOST_SLOTS));
}

#[test]
fn a_client_swings_over_each_weapon_what_its_host_says_that_weapon_names() {
    use postretro_foundation::QuickMeleeChoice;
    let mut registry = EntityRegistry::new();
    let mut endpoint = client_endpoint();
    let pawn = arm(&mut endpoint, &mut registry);
    let row = |name: &str| {
        let donor = host_payload(&[(0, name)], 0, 3.0);
        donor.wieldables[0].clone().unwrap()
    };
    // `choice` on the weapon in the first of the host's slots, "off" on the next.
    let naming = |choice: QuickMeleeChoice, quick: Vec<_>| {
        let mut payload = host_payload(&HOST_SLOTS, 2, 96.0);
        let mut slots = payload.wieldables.iter_mut().flatten();
        slots.next().unwrap().quick_melee = choice;
        slots.next().unwrap().quick_melee = QuickMeleeChoice::Off;
        bytes(&payload.with_quick_melee(Some(CLIENT_OWN_WEAPON.to_string()), quick))
    };
    let mut slots: Vec<usize> = HOST_SLOTS.iter().map(|(slot, _)| *slot).collect();
    slots.sort_unstable();
    let swung = |registry: &EntityRegistry, slot: usize| {
        let weapon = inventory(registry, pawn)?.quick_melee_over_slot(slot)?;
        let provenance = registry.get_component::<DescriptorProvenance>(weapon);
        Some((provenance.unwrap().canonical_name.clone(), weapon))
    };

    let both = vec![row(CLIENT_OWN_WEAPON), row("rifle")];
    let rifle = QuickMeleeChoice::Weapon("rifle".to_string());
    install(&mut endpoint, &mut registry, &naming(rifle, both));
    let (name, named) = swung(&registry, slots[0]).expect("the slot's own");
    assert_eq!(name, "rifle");
    let tuned = registry.get_component::<WeaponComponent>(named).unwrap();
    assert_eq!(tuned.range, 3.0, "by the host's tuning");
    assert_eq!(swung(&registry, slots[1]), None);
    let (own, _) = swung(&registry, WIELDABLE_SLOT_CAPACITY).expect("an empty hand's");
    assert_eq!(own, CLIENT_OWN_WEAPON);

    let own_only = naming(QuickMeleeChoice::Omitted, vec![row(CLIENT_OWN_WEAPON)]);
    install(&mut endpoint, &mut registry, &own_only);
    assert_eq!(swung(&registry, slots[0]).unwrap().0, CLIENT_OWN_WEAPON);
    assert!(!registry.exists(named), "nothing names it any more");
}
