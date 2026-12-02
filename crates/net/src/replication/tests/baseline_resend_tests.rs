// In-flight first baselines: a changed entity is resent as a FullBaseline, an
// unchanged one is not, and any acked send closes the flight.
// See: context/lib/networking.md §Join baseline budget.

use super::*;
use crate::wire::{
    RECORD_KIND_DELTA, RECORD_KIND_FULL_BASELINE, RawEntityRecord, WireProjectilePresentation,
    WireShotId,
};

fn ids_and_kinds(snapshot: &RawSnapshotMessage) -> Vec<(u32, u16)> {
    snapshot
        .records
        .iter()
        .map(|record| (record.network_id, record.record_kind))
        .collect()
}

fn position_x(record: &RawEntityRecord) -> f32 {
    record
        .components
        .iter()
        .find_map(|component| component.transform)
        .expect("a Transform payload")
        .position[0]
}

/// A projectile-shaped entity: class, projectile facts and a Transform.
fn projectile(network_id: u32, x: f32) -> EntitySnapshot {
    let mut snapshot = entity(network_id, vec![transform(x)]);
    snapshot.entity_class = Some("projectile:plasma".to_string());
    snapshot.projectile_presentation = Some(WireProjectilePresentation {
        sprite_size: None,
        model_scale: 1.5,
        shot_id: Some(WireShotId {
            pawn: 40,
            start_tick: 900,
            lane: 1,
            ordinal: 2,
        }),
    });
    snapshot
}

#[test]
fn in_flight_entity_that_moves_is_resent_and_a_still_one_is_not() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![projectile(1, 0.0), entity(2, vec![transform(5.0)])]);
    let first = server.encode_for_client(CLIENT_A, 0).unwrap();
    assert_eq!(
        ids_and_kinds(&first),
        [
            (1, RECORD_KIND_FULL_BASELINE),
            (2, RECORD_KIND_FULL_BASELINE)
        ]
    );

    server.ingest_tick(vec![projectile(1, 1.0), entity(2, vec![transform(5.0)])]);
    let next = server.encode_for_client(CLIENT_A, 2).unwrap();
    assert_eq!(ids_and_kinds(&next), [(1, RECORD_KIND_FULL_BASELINE)]);
    assert_eq!(position_x(&next.records[0]), 1.0);
    assert_eq!(
        next.records[0].baseline_id_or_ref,
        server.current_baseline_id(1).unwrap()
    );
}

// Research O9: one change, then still. Resent once; later snapshots carry
// nothing until an ack closes the flight.
#[test]
fn in_flight_entity_changing_once_is_resent_once() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![projectile(1, 0.0)]);
    server.encode_for_client(CLIENT_A, 0).unwrap();
    server.ingest_tick(vec![projectile(1, 1.0)]);
    let resend = server.encode_for_client(CLIENT_A, 2).unwrap();
    assert_eq!(ids_and_kinds(&resend), [(1, RECORD_KIND_FULL_BASELINE)]);
    for tick in [4, 6] {
        server.ingest_tick(vec![projectile(1, 1.0)]);
        assert!(
            server
                .encode_for_client(CLIENT_A, tick)
                .unwrap()
                .records
                .is_empty()
        );
    }
    join_budget_ack(&mut server, &resend);
    server.ingest_tick(vec![projectile(1, 1.0)]);
    assert!(
        server
            .encode_for_client(CLIENT_A, 8)
            .unwrap()
            .records
            .is_empty()
    );
}

#[test]
fn resends_do_not_count_against_join_budget() {
    let admitted = |moved: bool| {
        let mut server = ServerReplication::new();
        server.register_client(CLIENT_A);
        server.ingest_tick(vec![projectile(1, 0.0)]);
        server.encode_for_client(CLIENT_A, 0).unwrap();
        server.ingest_tick(vec![
            projectile(1, if moved { 9.0 } else { 0.0 }),
            join_budget_sized_entity(2, JOIN_BASELINE_BUDGET_BYTES + 100),
            join_budget_sized_entity(3, JOIN_BASELINE_BUDGET_BYTES),
            entity(4, vec![transform(4.0)]),
        ]);
        let raw = server.encode_for_client(CLIENT_A, 2).unwrap();
        let pending: Vec<_> = raw
            .records
            .iter()
            .map(|record| record.network_id)
            .filter(|id| *id != 1)
            .collect();
        let resent = raw.records.iter().any(|record| record.network_id == 1);
        (pending, resent, server.deferred_baseline_count(CLIENT_A))
    };
    let (still, still_resent, still_deferred) = admitted(false);
    let (moving, moving_resent, moving_deferred) = admitted(true);
    assert!(!still_resent && moving_resent);
    assert_eq!(still, [2, 3]);
    assert_eq!(
        moving, still,
        "a resend admits the same pending first sends"
    );
    assert_eq!(moving_deferred, still_deferred);
}

#[test]
fn resend_record_matches_post_ack_delta_except_kind_and_ids() {
    // Two hosts take the same entity history; one acks the first send before
    // the move, the other does not.
    let run = |ack_first: bool| {
        let mut server = ServerReplication::new();
        server.register_client(CLIENT_A);
        let mut pawn = owned_movement(1, CLIENT_B, Some(7), 1.0);
        pawn.active_weapon_archetype = Some("plasma_rifle".to_string());
        server.ingest_tick(vec![pawn.clone(), projectile(2, 0.0), join_budget_bound(3)]);
        let first = server.encode_for_client(CLIENT_A, 0).unwrap();
        if ack_first {
            join_budget_ack(&mut server, &first);
        }
        pawn.components = vec![transform(3.0), movement(2.0)];
        pawn.last_processed_client_tick = Some(9);
        let mut bound = join_budget_bound(3);
        bound.components = vec![ComponentPayload::EmitterState(
            crate::wire::WireEmitterState {
                rate: 12.0,
                spin_rate: 0.0,
                spin_animation: None,
                anim_start: None,
            },
        )];
        server.ingest_tick(vec![pawn, projectile(2, 4.0), bound]);
        server.encode_for_client(CLIENT_A, 2).unwrap()
    };
    let resent = run(false);
    let delta = run(true);
    assert_eq!(resent.records.len(), 3);
    assert_eq!(delta.records.len(), 3);
    for (resend, delta) in resent.records.iter().zip(&delta.records) {
        assert_eq!(resend.record_kind, RECORD_KIND_FULL_BASELINE);
        assert_eq!(delta.record_kind, RECORD_KIND_DELTA);
        assert_eq!(
            resend.baseline_id_or_ref,
            delta.new_baseline_id_or_tombstone_id
        );
        let mut normalized = resend.clone();
        normalized.record_kind = delta.record_kind;
        normalized.baseline_id_or_ref = delta.baseline_id_or_ref;
        normalized.new_baseline_id_or_tombstone_id = delta.new_baseline_id_or_tombstone_id;
        assert_eq!(&normalized, delta, "only kind and baseline ids differ");
    }
}

// A bound presentation record resends with its binding, so the client updates
// the authored entity in place.
#[test]
fn bound_presentation_record_resends_with_its_binding() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![join_budget_bound(3)]);
    let first = server.encode_for_client(CLIENT_A, 0).unwrap();
    let mut bound = join_budget_bound(3);
    bound.components = vec![ComponentPayload::EmitterState(
        crate::wire::WireEmitterState {
            rate: 12.0,
            spin_rate: 0.0,
            spin_animation: None,
            anim_start: None,
        },
    )];
    server.ingest_tick(vec![bound]);
    let resend = server.encode_for_client(CLIENT_A, 2).unwrap();
    assert_eq!(ids_and_kinds(&resend), [(3, RECORD_KIND_FULL_BASELINE)]);
    assert_eq!(
        resend.records[0].presentation_binding,
        first.records[0].presentation_binding
    );
}

// Once acked, the entity returns to one delta per change, and no snapshot
// carries two records for it.
#[test]
fn acked_entity_returns_to_one_delta_per_change() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    let mut sent = Vec::new();
    server.ingest_tick(vec![projectile(1, 0.0)]);
    sent.push(server.encode_for_client(CLIENT_A, 0).unwrap());
    // Two resends before the first send's ack lands.
    for (tick, x) in [(2, 1.0), (4, 2.0)] {
        server.ingest_tick(vec![projectile(1, x)]);
        sent.push(server.encode_for_client(CLIENT_A, tick).unwrap());
    }
    join_budget_ack(&mut server, &sent[0]);
    let mut changes = 0;
    for (step, x) in [3.0, 3.0, 4.0, 4.0, 5.0].into_iter().enumerate() {
        let before = server.current_baseline_id(1);
        server.ingest_tick(vec![projectile(1, x)]);
        let changed = server.current_baseline_id(1) != before;
        let raw = server
            .encode_for_client(CLIENT_A, 6 + 2 * step as u32)
            .unwrap();
        assert!(raw.records.len() <= 1, "one record per entity per snapshot");
        if changed {
            changes += 1;
            assert_eq!(ids_and_kinds(&raw), [(1, RECORD_KIND_DELTA)]);
            assert_eq!(position_x(&raw.records[0]), x);
        } else {
            assert!(
                raw.records.is_empty(),
                "an unchanged acked entity sends nothing"
            );
        }
        join_budget_ack(&mut server, &raw);
    }
    assert_eq!(changes, 3);
}

// Research O3: a resend overtakes the original. The client maps from it and
// acks its id; that ack closes the flight although the original was never
// acked.
#[test]
fn resend_ack_closes_flight_before_the_original_is_acked() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![projectile(1, 0.0)]);
    let original = server.encode_for_client(CLIENT_A, 0).unwrap();
    server.ingest_tick(vec![projectile(1, 1.0)]);
    let resend = server.encode_for_client(CLIENT_A, 2).unwrap();
    join_budget_ack(&mut server, &resend);
    server.ingest_tick(vec![projectile(1, 2.0)]);
    let next = server.encode_for_client(CLIENT_A, 4).unwrap();
    assert_eq!(ids_and_kinds(&next), [(1, RECORD_KIND_DELTA)]);
    assert_eq!(
        next.records[0].baseline_id_or_ref,
        resend.records[0].baseline_id_or_ref
    );
    // The overtaken original's late ack changes nothing.
    join_budget_ack(&mut server, &next);
    join_budget_ack(&mut server, &original);
    assert!(
        server
            .encode_for_client(CLIENT_A, 6)
            .unwrap()
            .records
            .is_empty()
    );
}
