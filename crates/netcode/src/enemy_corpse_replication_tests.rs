//! Host corpse shot rules through replication and client hitscan.
//! See: context/lib/networking.md §Combat authority.

use std::sync::Arc;

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{LifeStatesDescriptor, NpcBody, NpcLifeStateProfile};
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_physics::collision::{CollisionWorld, moving::CombinedCollisionWorld};
use postretro_sim::scripting_systems::hit_zones::HitZoneStore;
use postretro_sim::weapon::{FireButtonState, resolve_test_client_shot};

use super::*;
use crate::collision::MovingBody;

fn life_states(shots_pass: bool) -> LifeStatesDescriptor {
    LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: Arc::new(
            [
                ("alive".into(), NpcLifeStateProfile::default()),
                (
                    "dead".into(),
                    NpcLifeStateProfile {
                        body: NpcBody::Corpse,
                        shots_pass,
                        splash_pass: false,
                    },
                ),
            ]
            .into(),
        ),
        rejoin: Default::default(),
        state_ids: Arc::new([("alive".into(), 0), ("dead".into(), 1)].into()),
        table_revision: 1,
    }
}

fn client_hit(registry: &EntityRegistry) -> EntityId {
    let resolution = resolve_test_client_shot(
        None,
        &mut WeaponComponent::from_descriptor(
            &descriptor_world_harness_tests::wieldable_descriptor(),
        ),
        "weapon.test.net",
        0,
        FireButtonState {
            pressed: true,
            active: true,
        },
        Vec3::ZERO,
        Vec3::NEG_Z,
        &WeaponPlacementDescriptor::default(),
        None,
        1,
        &[],
        &[],
        &CombinedCollisionWorld::static_only(&CollisionWorld::new(), MovingBody::Nobody),
        registry,
        &HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        1.0 / 60.0,
    )
    .expect("client fires");
    let [hit] = resolution.hits.as_slice() else {
        panic!("one hitscan contact");
    };
    hit.target
}

#[test]
fn late_join_casts_through_corpse_until_stationary_shot_rule_changes() {
    use postretro_entities::data_descriptors::{HealthDescriptor, HitboxDescriptor};

    let mut h = EnemyReplicationHarness::new(perfect_link());
    let descriptor = h
        .descriptors
        .iter_mut()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(ENEMY_CLASS))
        .unwrap();
    descriptor.health = Some(HealthDescriptor {
        max: 30.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [0.5, 1.0, 0.5],
            offset: None,
        }),
        ..Default::default()
    });
    let near = spawn_host_map_ai_enemy(&mut h.host_registry, ENEMY_CLASS, Vec3::NEG_Z * 3.0);
    let far = spawn_host_map_ai_enemy(&mut h.host_registry, ENEMY_CLASS, Vec3::NEG_Z * 7.0);
    h.host_registry
        .bind_npc_life_states(near, Some(&life_states(true)), None);
    assert!(h.host_registry.enter_npc_life_state(near, "dead"));
    h.host_register_descriptors();
    let near_network_id = h.enemy_network_id(near);
    let far_network_id = h.enemy_network_id(far);

    h.server_replication.remove_client(CLIENT_ID);
    h.host_tick();
    h.server_replication.register_client(CLIENT_ID);
    h.step();
    let remote_near = h.client_mapped_entity(near_network_id).unwrap();
    let remote_far = h.client_mapped_entity(far_network_id).unwrap();
    assert!(h.client_registry.rays_pass(remote_near));
    assert_eq!(client_hit(&h.client_registry), remote_far);
    let initial_records = h.transform_samples[&near_network_id].0;

    h.step();
    assert_eq!(h.transform_samples[&near_network_id].0, initial_records);
    // Rebind the retained corpse as a reload does. Its pose and state name
    // stay fixed while its profile changes.
    h.host_registry
        .bind_npc_life_states(near, Some(&life_states(false)), Some("dead"));
    h.step();
    assert_eq!(h.transform_samples[&near_network_id].0, initial_records + 1);
    assert!(!h.client_registry.rays_pass(remote_near));
    assert_eq!(client_hit(&h.client_registry), remote_near);
}
