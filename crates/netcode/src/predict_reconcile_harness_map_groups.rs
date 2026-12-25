// Co-op map groups: a client's press on one copy of a lift moves that copy on
// both peers and leaves the other still.
// See: context/lib/build_pipeline.md §Map groups

use postretro_entities::{EntityId, EntityRegistry, KinematicMoverComponent, Transform};

use super::predict_reconcile_harness_test_fixtures::{
    LoopbackHarness, idle_command, light_link, use_command,
};

fn position(registry: &EntityRegistry, lift: EntityId) -> glam::Vec3 {
    registry.get_component::<Transform>(lift).unwrap().position
}

fn started(registry: &EntityRegistry, lift: EntityId) -> bool {
    registry
        .get_component::<KinematicMoverComponent>(lift)
        .unwrap()
        .started
}

#[test]
fn a_clients_press_moves_only_its_own_copy_on_both_peers() {
    let (mut h, [(host_mine, client_mine), (host_other, client_other)]) =
        LoopbackHarness::with_copied_lift(light_link());
    h.step_until_armed(&idle_command());
    let peers = |h: &LoopbackHarness, host: EntityId, client: EntityId| {
        [
            position(&h.host_registry, host),
            position(&h.client_registry, client),
        ]
    };
    let mine_closed = peers(&h, host_mine, client_mine);
    let other_closed = peers(&h, host_other, client_other);
    assert!(!started(&h.host_registry, host_mine), "still until pressed");

    h.step(&use_command());
    for _ in 0..120 {
        h.step(&idle_command());
    }

    for (peer, (now, closed)) in ["host", "client"].into_iter().zip(
        peers(&h, host_mine, client_mine)
            .into_iter()
            .zip(mine_closed),
    ) {
        assert!(
            now.distance(closed) > 1.0,
            "the pressed lift moved on the {peer}: {now}"
        );
    }
    assert_eq!(peers(&h, host_other, client_other), other_closed);
    assert!(!started(&h.host_registry, host_other));
    assert!(!started(&h.client_registry, client_other));
}
