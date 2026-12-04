// Client apply and sampling through the presentation gate: which mapped remote
// entities draw, and from which frame.
// See: context/lib/networking.md §Time sync (Remote entities live on the render
// tick)

use super::*;

fn draws(registry: &EntityRegistry, client: &ClientReplication, network_id: u32) -> bool {
    let id = client
        .entity_for_network_id(NetworkId(network_id))
        .expect("mapped");
    registry.presentation().draws(id)
}

fn x_of(registry: &EntityRegistry, client: &ClientReplication, network_id: u32) -> f32 {
    let id = client.entity_for_network_id(NetworkId(network_id)).unwrap();
    registry.get_component::<Transform>(id).unwrap().position.x
}

/// A client past its opening window: the epoch's first snapshot (tick 10)
/// mapped entity 1, and the render tick has reached tick 10.
fn past_window() -> (EntityRegistry, ClientReplication) {
    let mut registry = EntityRegistry::new();
    let mut client = ClientReplication::new();
    receive(
        &mut client,
        &mut registry,
        &packet(1, vec![entity(1, 1.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 10.0, 0.0, 1.0);
    (registry, client)
}

#[test]
fn entity_mapped_after_window_draws_nothing_until_render_tick_reaches_first_sample() {
    let (mut registry, mut client) = past_window();
    // Mapped from a sample at tick 30, acked on its apply frame.
    let outcome = receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(2, 3.0)]),
        &mut NoPresentationBindings,
    );
    assert_eq!(outcome.ack.unwrap().entity_baselines.len(), 1);
    assert!(!draws(&registry, &client, 2), "hidden on its mapping frame");
    // A later record still applies while hidden.
    receive(
        &mut client,
        &mut registry,
        &packet(4, vec![entity(2, 4.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 29.9, 0.0, 1.0);
    assert!(!draws(&registry, &client, 2));
    assert!(
        draws(&registry, &client, 1),
        "an ordinary remote keeps drawing"
    );
    // Emerges at its pose sampled at the render tick, not a back-filled one.
    client.sample_into_registry(&mut registry, 35.0, 0.0, 1.0);
    assert!(draws(&registry, &client, 2));
    assert!((x_of(&registry, &client, 2) - 3.5).abs() < 1.0e-5);
}

// Research O1/O8: entities mapped inside the opening window draw their baseline
// pose at once, before the clock names a tick and after a reset re-arms the
// window while the clock keeps running.
#[test]
fn entities_mapped_inside_opening_window_draw_on_their_mapping_frame() {
    let mut registry = EntityRegistry::new();
    let mut client = ClientReplication::new();
    receive(
        &mut client,
        &mut registry,
        &packet(5, vec![entity(1, 1.0)]),
        &mut NoPresentationBindings,
    );
    assert!(draws(&registry, &client, 1), "first join, before the clock");
    // A newer snapshot before the render tick reaches the first one's tick.
    client.sample_into_registry(&mut registry, 40.0, 0.0, 1.0);
    receive(
        &mut client,
        &mut registry,
        &packet(6, vec![entity(2, 2.0)]),
        &mut NoPresentationBindings,
    );
    assert!(draws(&registry, &client, 2), "still inside the window");

    for demotion in [false, true] {
        let (mut registry, mut client) = past_window();
        if demotion {
            client.despawn_all_mapped(&mut registry);
            client.reset_for_demotion();
        } else {
            client.reset_for_level_unload();
            registry.clear_for_level_unload();
        }
        // The clock keeps naming a tick across the reset.
        client.sample_into_registry(&mut registry, 50.0, 0.0, 1.0);
        receive(
            &mut client,
            &mut registry,
            &packet(7, vec![entity(3, 7.0)]),
            &mut NoPresentationBindings,
        );
        assert!(
            draws(&registry, &client, 3),
            "re-armed window (demotion: {demotion})"
        );
        client.sample_into_registry(&mut registry, 70.0, 0.0, 1.0);
        receive(
            &mut client,
            &mut registry,
            &packet(8, vec![entity(4, 8.0)]),
            &mut NoPresentationBindings,
        );
        assert!(
            !draws(&registry, &client, 4),
            "gated once the window closes"
        );
    }
}

#[test]
fn gate_never_hides_mover_bound_record_or_local_pawn() {
    let (mut registry, mut client) = past_window();
    let light_id = light(&mut registry);
    let mut resolver = LightResolver {
        entity: Some(light_id),
        ..LightResolver::default()
    };
    let authored = super::super::tests::spawn_loaded_mover(&mut registry, 3);
    let mut mover = entity(5, 0.0);
    mover.components.push(super::super::tests::mover_payload(3));
    let mut own = EntitySnapshot::unowned(
        6,
        vec![
            ComponentPayload::Transform(WireTransform {
                position: [6.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            }),
            super::super::tests::movement_payload(),
        ],
    );
    own.owner_client_id = Some(CLIENT);
    own.last_processed_client_tick = Some(1);
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![bound(4), mover, own]),
        &mut resolver,
    );
    assert_eq!(client.entity_for_network_id(NetworkId(4)), Some(light_id));
    assert_eq!(client.entity_for_network_id(NetworkId(5)), Some(authored));
    for network_id in [4, 5, 6] {
        assert!(
            draws(&registry, &client, network_id),
            "{network_id} draws on its mapping frame"
        );
    }
}

#[test]
fn tombstone_for_a_hidden_entity_despawns_it_and_forgets_its_gate() {
    let (mut registry, mut client) = past_window();
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(2, 3.0)]),
        &mut NoPresentationBindings,
    );
    let hidden = client.entity_for_network_id(NetworkId(2)).unwrap();
    let mut gone = packet(4, vec![]);
    gone.records.push(tombstone(2));
    let outcome = receive(
        &mut client,
        &mut registry,
        &gone,
        &mut NoPresentationBindings,
    );
    assert_eq!(outcome.ack.unwrap().despawn_tombstones.len(), 1);
    assert!(!registry.exists(hidden));
    assert!(!client.presentation_gate.is_hidden(NetworkId(2)));
}

// AC 18 (owner ruling, research O7 restated): the render tick is already past
// the first sample when the entity maps (a snap, a hitch, a late first sample).
// With only that sample buffered and no newer snapshot omitting it, it would
// emerge into a hold, so it stays hidden until a second sample arrives, then
// emerges at its pose sampled at the render tick and moves on every frame.
#[test]
fn late_first_sample_stays_hidden_until_a_second_sample_then_moves() {
    let (mut registry, mut client) = past_window();
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(2, 3.0)]),
        &mut NoPresentationBindings,
    );
    for render_tick in [30.0, 40.0, 41.0] {
        client.sample_into_registry(&mut registry, render_tick, 0.0, 1.0);
        assert!(
            !draws(&registry, &client, 2),
            "hidden at {render_tick} on its one sample"
        );
    }
    assert!(client.presentation_gate.is_hidden(NetworkId(2)));
    receive(
        &mut client,
        &mut registry,
        &packet(5, vec![entity(2, 5.0)]),
        &mut NoPresentationBindings,
    );
    let mut previous = None;
    for render_tick in [42.0, 43.0, 44.0] {
        client.sample_into_registry(&mut registry, render_tick, 0.0, 1.0);
        assert!(draws(&registry, &client, 2));
        let x = x_of(&registry, &client, 2);
        let sampled = 3.0 + (render_tick as f32 - 30.0) * 0.1;
        assert!(
            (x - sampled).abs() < 1.0e-5,
            "at {render_tick}: drawn {x}, sampled {sampled}"
        );
        assert!(
            previous.is_none_or(|previous| x > previous),
            "moves every frame"
        );
        previous = Some(x);
    }
    assert!(!client.presentation_gate.is_hidden(NetworkId(2)));
}

// With one sample past the render tick, a second sample the render tick already
// passed still emerges it: extrapolated from the pair, not held.
#[test]
fn late_first_sample_emerges_extrapolated_once_a_pair_exists() {
    let (mut registry, mut client) = past_window();
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(2, 3.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 39.0, 0.0, 1.0);
    assert!(!draws(&registry, &client, 2));
    receive(
        &mut client,
        &mut registry,
        &packet(4, vec![entity(2, 4.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 42.0, 0.0, 1.0);
    assert!(draws(&registry, &client, 2));
    assert!((x_of(&registry, &client, 2) - 4.2).abs() < 1.0e-4);
}

// A newer snapshot that omits the entity says it is unchanged: still. Holding it
// is truthful, so it emerges held.
#[test]
fn late_first_sample_omitted_by_a_newer_snapshot_emerges_held() {
    let (mut registry, mut client) = past_window();
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(2, 3.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 40.0, 0.0, 1.0);
    assert!(!draws(&registry, &client, 2));
    receive(
        &mut client,
        &mut registry,
        &packet(4, vec![entity(1, 1.0)]),
        &mut NoPresentationBindings,
    );
    for render_tick in [41.0, 42.0] {
        let stats = client.sample_into_registry(&mut registry, render_tick, 0.0, 1.0);
        assert!(
            draws(&registry, &client, 2),
            "emerges held at {render_tick}"
        );
        assert!((x_of(&registry, &client, 2) - 3.0).abs() < 1.0e-5);
        assert_eq!(stats.starvation_feedback, 0, "an omitted hold is expected");
    }
}

// A remote pawn first mapped mid-session (a second client joining) is gated
// like any interpolated remote.
#[test]
fn remote_pawn_mapped_after_window_is_hidden_until_its_first_sample() {
    let (mut registry, mut client) = past_window();
    let mut pawn = EntitySnapshot::unowned(
        7,
        vec![
            ComponentPayload::Transform(WireTransform {
                position: [3.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            }),
            super::super::tests::movement_payload(),
        ],
    );
    pawn.owner_client_id = Some(CLIENT + 1);
    pawn.last_processed_client_tick = Some(1);
    pawn.entity_class = Some("pawn:player".to_string());
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![pawn]),
        &mut NoPresentationBindings,
    );
    assert!(!draws(&registry, &client, 7));
    client.sample_into_registry(&mut registry, 29.0, 0.0, 1.0);
    assert!(!draws(&registry, &client, 7));
    // At its one sample while fresher data may come: it would hold there.
    client.sample_into_registry(&mut registry, 30.0, 0.0, 1.0);
    assert!(!draws(&registry, &client, 7));
    // Omitted by the next snapshot: standing still, so it emerges held.
    receive(
        &mut client,
        &mut registry,
        &packet(4, vec![entity(1, 1.0)]),
        &mut NoPresentationBindings,
    );
    client.sample_into_registry(&mut registry, 30.5, 0.0, 1.0);
    assert!(draws(&registry, &client, 7));
}

// A record that mapped gated as a remote and later arms as the local pawn is
// drawn from its arming: prediction draws it, never the gate.
#[test]
fn gated_entity_armed_as_local_pawn_is_drawn() {
    let (mut registry, mut client) = past_window();
    receive(
        &mut client,
        &mut registry,
        &packet(3, vec![entity(6, 3.0)]),
        &mut NoPresentationBindings,
    );
    assert!(!draws(&registry, &client, 6));
    let mut own = EntitySnapshot::unowned(
        6,
        vec![
            ComponentPayload::Transform(WireTransform {
                position: [3.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            }),
            super::super::tests::movement_payload(),
        ],
    );
    own.owner_client_id = Some(CLIENT);
    own.last_processed_client_tick = Some(1);
    receive(
        &mut client,
        &mut registry,
        &packet(4, vec![own]),
        &mut NoPresentationBindings,
    );
    assert!(draws(&registry, &client, 6));
    client.sample_into_registry(&mut registry, 35.0, 0.0, 1.0);
    assert!(draws(&registry, &client, 6));
}
