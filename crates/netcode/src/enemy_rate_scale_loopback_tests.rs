// An enemy the host already plays at a scale when a client first maps it.
// See: context/lib/networking.md §Time sync (Enemy animation)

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
