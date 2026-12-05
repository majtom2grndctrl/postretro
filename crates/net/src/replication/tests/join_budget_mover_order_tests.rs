// Join baseline budget order: the joiner's own pawn, then movers, then other
// unbound entities, then bound presentation records.
// See: context/lib/networking.md §Join baseline budget.

use super::*;
use crate::wire::WireKinematicMoverState;

/// A replicated mover's first baseline: a Transform anchor and its phase.
fn mover(network_id: u32) -> EntitySnapshot {
    entity(
        network_id,
        vec![
            transform(network_id as f32),
            ComponentPayload::KinematicMoverState(WireKinematicMoverState {
                mover_id: network_id + 1000,
                segment_index: 0,
                direction: 1,
                mode: 1,
                segment_elapsed_ms: 0.0,
                wait_remaining_ms: 0.0,
                started: true,
                completed: false,
                blocked: false,
                velocity: [1.0, 0.0, 0.0],
                target_segment: None,
                spin_angle_rad: 0.0,
                spin_angle_before_tick_rad: 0.0,
                was_active_this_tick: true,
                spin_rate_rad_s: 0.0,
                spin_target_rate_rad_s: 0.0,
            }),
        ],
    )
}

// Movers bind in the entry snapshot unless the movers alone exceed the budget:
// with enemies and props over it, every mover is admitted first, whatever its
// network id, after the own pawn.
#[test]
fn join_budget_admits_movers_before_enemies_and_props_after_the_own_pawn() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![
        // Enemies and props with low ids, each three fifths of the budget.
        join_budget_sized_entity(1, JOIN_BASELINE_BUDGET_BYTES * 3 / 5),
        join_budget_sized_entity(2, JOIN_BASELINE_BUDGET_BYTES * 3 / 5),
        join_budget_sized_entity(3, JOIN_BASELINE_BUDGET_BYTES * 3 / 5),
        join_budget_bound(4),
        mover(40),
        owned_movement(50, CLIENT_A, Some(1), 0.0),
        mover(30),
    ]);

    let first = server.encode_for_client(CLIENT_A, 0).unwrap();
    assert!(first.validate().is_ok());
    let ids = join_budget_ids(&first);
    assert_eq!(
        ids[..3],
        [50, 30, 40],
        "the own pawn, then every mover in id order"
    );
    assert!(first.records[0].local_player);
    assert_eq!(
        ids[3..],
        [1],
        "the budget then admits what fits of the rest"
    );
    assert_eq!(server.deferred_baseline_count(CLIENT_A), 3);

    // The own pawn resends outside the budget while its cursor is unacked.
    let second = server.encode_for_client(CLIENT_A, 1).unwrap();
    assert_eq!(
        join_budget_ids(&second),
        [50, 2, 3, 4],
        "bound presentation records still go last"
    );
}

/// A mover whose first baseline encodes to about two thirds of the budget.
fn big_mover(network_id: u32) -> EntitySnapshot {
    let mut snapshot = mover(network_id);
    snapshot.entity_class = Some("x".repeat(JOIN_BASELINE_BUDGET_BYTES * 2 / 3));
    snapshot
}

// With no own pawn pending, the first mover takes the exempt slot, and movers
// that alone exceed the budget spill into later snapshots in id order, still
// ahead of everything else.
#[test]
fn join_budget_movers_over_the_budget_spill_ahead_of_everything_else() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![
        entity(1, vec![transform(1.0)]),
        big_mover(20),
        big_mover(10),
        big_mover(30),
    ]);

    let first = server.encode_for_client(CLIENT_A, 0).unwrap();
    assert_eq!(
        join_budget_ids(&first),
        [10, 20],
        "the first mover is exempt; the second fits the budget"
    );
    let second = server.encode_for_client(CLIENT_A, 1).unwrap();
    assert_eq!(join_budget_ids(&second), [30, 1]);
}
