// Client apply of in-flight baseline resends: a resend heals a lost first
// record, and a resend for a mapped entity updates it in place.
// See: context/lib/networking.md §Join baseline budget.

use super::*;

fn ack_into(server: &mut ServerReplication, outcome: &ApplyOutcome) {
    let ack = outcome.ack.as_ref().expect("the apply acks");
    server.apply_ack(
        CLIENT,
        ack.latest_snapshot_sequence,
        &ack.entity_baselines,
        &ack.despawn_tombstones,
    );
}

fn x_of(registry: &EntityRegistry, id: EntityId) -> f32 {
    registry.get_component::<Transform>(id).unwrap().position.x
}

// Research O4: the snapshot carrying a moving entity's first baseline is lost.
// Its next resend spawns it, and that resend's ack closes the flight.
#[test]
fn lost_first_baseline_spawns_from_next_resend() {
    let mut server = producer(vec![entity(7, 0.0)]);
    let _lost = server.encode_for_client(CLIENT, 100).unwrap();
    server.ingest_tick(vec![entity(7, 1.0)]);
    let resend = server.encode_for_client(CLIENT, 102).unwrap();
    assert_eq!(resend.records.len(), 1);
    assert_eq!(
        resend.records[0].record_kind,
        wire::RECORD_KIND_FULL_BASELINE
    );

    let mut registry = EntityRegistry::new();
    let mut client = ClientReplication::new();
    let outcome = receive(
        &mut client,
        &mut registry,
        &resend,
        &mut NoPresentationBindings,
    );
    let id = client
        .entity_for_network_id(NetworkId(7))
        .expect("the resend spawns the entity");
    assert!((x_of(&registry, id) - 1.0).abs() < 1.0e-6);
    assert_eq!(client.sample_count(NetworkId(7)), 1);
    ack_into(&mut server, &outcome);

    server.ingest_tick(vec![entity(7, 2.0)]);
    let delta = server.encode_for_client(CLIENT, 104).unwrap();
    assert_eq!(delta.records[0].record_kind, wire::RECORD_KIND_DELTA);
    receive(
        &mut client,
        &mut registry,
        &delta,
        &mut NoPresentationBindings,
    );
    assert_eq!(client.entity_for_network_id(NetworkId(7)), Some(id));
    assert_eq!(client.sample_count(NetworkId(7)), 2);
}

// A resend for an entity the client already mapped updates it in place: same
// entity, a new interpolation sample, and an ack of the resend's id.
#[test]
fn mapped_entity_takes_resend_in_place() {
    let mut server = producer(vec![entity(7, 0.0)]);
    let first = server.encode_for_client(CLIENT, 100).unwrap();
    server.ingest_tick(vec![entity(7, 1.0)]);
    let resend = server.encode_for_client(CLIENT, 102).unwrap();

    let mut registry = EntityRegistry::new();
    let mut client = ClientReplication::new();
    receive(
        &mut client,
        &mut registry,
        &first,
        &mut NoPresentationBindings,
    );
    let id = client.entity_for_network_id(NetworkId(7)).unwrap();
    let outcome = receive(
        &mut client,
        &mut registry,
        &resend,
        &mut NoPresentationBindings,
    );
    assert_eq!(client.entity_for_network_id(NetworkId(7)), Some(id));
    assert_eq!(
        registry.iter_with_kind(ComponentKind::Transform).count(),
        1,
        "no respawn"
    );
    assert!(outcome.remote_entities.is_empty());
    assert_eq!(client.sample_count(NetworkId(7)), 2);
    assert_eq!(
        outcome.ack.unwrap().entity_baselines,
        vec![(7, resend.records[0].baseline_id_or_ref)]
    );
}

// AC: a bound presentation record and a mover take an in-flight resend in
// place, keeping their binding, with no respawn, acked like any record.
#[test]
fn bound_record_and_mover_take_in_flight_resend_in_place() {
    // Bound presentation record.
    let mut registry = EntityRegistry::new();
    let light_id = light(&mut registry);
    let mut resolver = LightResolver {
        entity: Some(light_id),
        ..LightResolver::default()
    };
    let mut server = producer(vec![bound(7)]);
    let first = server.encode_for_client(CLIENT, 100).unwrap();
    let mut changed = bound(7);
    let ComponentPayload::LightState(state) = &mut changed.components[0] else {
        unreachable!("bound() carries a light state");
    };
    state.intensity = 3.0;
    server.ingest_tick(vec![changed]);
    let resend = server.encode_for_client(CLIENT, 102).unwrap();
    assert_eq!(
        resend.records[0].record_kind,
        wire::RECORD_KIND_FULL_BASELINE
    );
    let mut client = ClientReplication::new();
    receive(&mut client, &mut registry, &first, &mut resolver);
    let outcome = receive(&mut client, &mut registry, &resend, &mut resolver);
    assert_eq!(client.entity_for_network_id(NetworkId(7)), Some(light_id));
    assert!(client.bindings.is_presentation_bound(NetworkId(7)));
    assert_eq!(
        registry.iter_with_kind(ComponentKind::Transform).count(),
        1,
        "no respawn"
    );
    assert_eq!(
        outcome.ack.unwrap().entity_baselines,
        vec![(7, resend.records[0].baseline_id_or_ref)]
    );

    // Mover.
    let mut registry = EntityRegistry::new();
    let authored = super::super::tests::spawn_loaded_mover(&mut registry, 3);
    let mover = |x: f32| {
        let mut mover = entity(8, x);
        mover.components.push(super::super::tests::mover_payload(3));
        mover
    };
    let mut server = producer(vec![mover(0.0)]);
    let first = server.encode_for_client(CLIENT, 100).unwrap();
    server.ingest_tick(vec![mover(0.5)]);
    let resend = server.encode_for_client(CLIENT, 102).unwrap();
    assert_eq!(
        resend.records[0].record_kind,
        wire::RECORD_KIND_FULL_BASELINE
    );
    let mut client = ClientReplication::new();
    receive(
        &mut client,
        &mut registry,
        &first,
        &mut NoPresentationBindings,
    );
    assert_eq!(client.entity_for_network_id(NetworkId(8)), Some(authored));
    let outcome = receive(
        &mut client,
        &mut registry,
        &resend,
        &mut NoPresentationBindings,
    );
    assert_eq!(client.entity_for_network_id(NetworkId(8)), Some(authored));
    assert_eq!(
        registry
            .iter_with_kind(ComponentKind::KinematicMover)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        vec![authored],
        "no duplicate mover"
    );
    assert_eq!(
        outcome.ack.unwrap().entity_baselines,
        vec![(8, resend.records[0].baseline_id_or_ref)]
    );
}
