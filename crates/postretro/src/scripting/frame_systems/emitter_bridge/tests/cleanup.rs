// An emitter that is gone throws nothing more, and leaves nothing behind but
// its particles.

use super::*;

/// A burst now and another half a second on.
fn twice() -> Vec<ParticleLayer> {
    let late = ParticleLayer {
        delay_ms: DrawRange::fixed(500.0),
        ..burst(4)
    };
    vec![burst(3), late]
}

#[test]
fn a_gone_emitter_throws_nothing_more_and_its_particles_live_on() {
    type Leave = fn(&mut Harness, EntityId);
    let leave: [(&str, Leave); 3] = [
        ("despawned", |harness, id| {
            harness.registry.despawn(id).unwrap();
        }),
        ("component removed", |harness, id| {
            harness
                .registry
                .remove_component::<BillboardEmitterComponent>(id)
                .unwrap();
        }),
        ("level cleared", |harness, id| {
            harness.registry.despawn(id).unwrap();
            harness.bridge.clear();
        }),
    ];
    for (how, leave) in leave {
        let mut harness = Harness::new(twice());
        let id = harness.spawn();
        harness.frame(0.1);
        assert_eq!(harness.bridge.tracked_count(), 1);
        leave(&mut harness, id);
        for _ in 0..10 {
            harness.frame(0.1);
        }
        assert_eq!(harness.bridge.tracked_count(), 0, "{how}");
        assert_eq!(harness.pool.len(), 3, "{how}: the burst it threw alone");
    }
}

#[test]
fn no_emitters_pile_up_over_many_spawns_and_despawns() {
    let mut harness = Harness::new(vec![rate(2.0)]);
    for _ in 0..50 {
        let id = harness.spawn();
        harness.frame(0.05);
        harness.registry.despawn(id).unwrap();
        harness.frame(0.05);
    }
    assert_eq!(harness.bridge.tracked_count(), 0);
}
