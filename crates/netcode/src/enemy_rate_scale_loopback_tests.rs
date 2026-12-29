// An enemy the host already plays at a scale when a client first maps it.
// See: context/lib/networking.md §Time sync (Enemy animation)

use postretro_entities::components::brain::AttackPace;
use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn};

use super::*;

// The one snapshot this client has carries the state and the scale in its
// baseline: no later delta may be what brings the scale. An enemy without a
// walk playback reference takes it too.
#[test]
fn a_late_joiner_draws_a_scaled_enemy_at_its_scale() {
    const SCALE: f32 = 0.6;
    for has_walk_reference in [true, false] {
        let graph = paced_graph("windup", 1.0, false);
        let states = paced_states("windup", None);
        let mut h = EnemyReplicationHarness::new(perfect_link());
        h.descriptors = vec![paced_descriptor(&graph, &states)];
        let enemy = spawn_host_paced_enemy(&mut h.host_registry, &graph, &states, "windup");
        let mut mesh = h
            .host_registry
            .get_component::<MeshComponent>(enemy)
            .unwrap()
            .clone();
        mesh.animation.as_mut().unwrap().set_rate_scale(SCALE, 0.0);
        h.host_registry.set_component(enemy, mesh).unwrap();
        h.host_register_descriptors();
        let net_id = h.enemy_network_id(enemy);

        let mut remote = None;
        for _ in 0..8 {
            h.host_tick();
            h.client_receive_with_walk_playback();
            remote = h.client_mapped_entity(net_id);
            if remote.is_some() {
                break;
            }
        }
        let remote = remote.expect("the client maps the enemy");
        if !has_walk_reference {
            h.client_replication
                .cache_remote_enemy_walk_playback(net_id, None);
        }
        h.client_replication.sample_into_registry(
            &mut h.client_registry,
            f64::from(h.server_tick),
            1.0,
            1.0,
        );
        let animation = h
            .client_registry
            .get_component::<MeshComponent>(remote)
            .unwrap()
            .animation
            .as_ref()
            .unwrap();
        assert_eq!(animation.current_state, "windup");
        assert_eq!(
            animation.rate_scale, SCALE,
            "walk reference: {has_walk_reference}"
        );
    }
}

/// A host enemy on `windup`, whose scale each host tick's pose stage writes, and
/// the client that draws it.
struct PacedLoopback {
    h: EnemyReplicationHarness,
    enemy: EntityId,
}

impl PacedLoopback {
    fn new() -> Self {
        let graph = paced_graph("windup", 1.0, false);
        let states = paced_states("windup", None);
        let mut h = EnemyReplicationHarness::new(perfect_link());
        h.descriptors = vec![paced_descriptor(&graph, &states)];
        let enemy = spawn_host_paced_enemy(&mut h.host_registry, &graph, &states, "windup");
        Self { h, enemy }
    }

    /// The scale the client draws `windup` at, eight host ticks on.
    fn drawn(&mut self) -> f32 {
        let h = &mut self.h;
        let net_id = h.enemy_network_id(self.enemy);
        for _ in 0..8 {
            let now = f64::from(h.server_tick) * f64::from(TICK_DT);
            crate::sim::update_npc_rate_scales(&mut h.host_registry, now);
            h.host_tick();
            h.client_receive_with_walk_playback();
        }
        let remote = h
            .client_mapped_entity(net_id)
            .expect("the client maps the enemy");
        h.client_replication.sample_into_registry(
            &mut h.client_registry,
            f64::from(h.server_tick),
            1.0,
            1.0,
        );
        let mesh = h.client_registry.get_component::<MeshComponent>(remote);
        let animation = mesh.unwrap().animation.as_ref().unwrap();
        assert_eq!(animation.current_state, "windup");
        animation.rate_scale
    }
}

// The host's whole path to the wire: the speed a switch latched becomes the
// `wield` state's scale at the pose stage, and the snapshot of that tick carries
// it out and, once the activity ends, back to 1.
#[test]
fn a_client_draws_a_hosts_wield_at_the_speed_its_lower_latched() {
    const SPEED: f32 = 2.5;
    let mut run = PacedLoopback::new();
    let enemy = run.enemy;
    let items = NpcEquipmentItems {
        carried_weapons: vec!["rifle".into(), "pistol".into()],
        wielded_weapon: Some("rifle".into()),
        ..Default::default()
    };
    run.h
        .host_registry
        .install_npc_equipment(enemy, items, NpcEquipmentSpawn::default())
        .unwrap();
    run.h.host_register_descriptors();
    assert_eq!(run.drawn(), 1.0);

    let host = &mut run.h.host_registry;
    assert!(host.begin_npc_equipment_switch(enemy, "pistol", None));
    host.latch_npc_equipment_switch(enemy, SPEED, 100);
    host.begin_npc_wield_pace(enemy, 0, "windup");
    assert_eq!(run.drawn(), SPEED);

    run.h.host_registry.end_npc_wield_pace(enemy);
    assert_eq!(run.drawn(), 1.0);
}

// Pinned ordering P27, on the client: the scale of a strike's release, from an
// NPC that carries no equipment, comes through the same field.
#[test]
fn a_client_draws_a_hosts_release_at_the_attack_speed_it_latched() {
    let mut run = PacedLoopback::new();
    run.h.host_register_descriptors();
    let enemy = run.enemy;
    let pace = |run: &mut PacedLoopback, pace: Option<AttackPace>| {
        let host = &mut run.h.host_registry;
        let mut brain = host.get_component::<BrainComponent>(enemy).unwrap().clone();
        brain.attack_pace = pace;
        host.set_component(enemy, brain).unwrap();
        run.drawn()
    };
    assert_eq!(pace(&mut run, None), 1.0);
    let latched = AttackPace {
        attack: 0,
        tell: None,
        speed_thousandths: 2000,
        state: "windup".into(),
    };
    assert_eq!(pace(&mut run, Some(latched)), 2.0);
    assert_eq!(pace(&mut run, None), 1.0);
}
