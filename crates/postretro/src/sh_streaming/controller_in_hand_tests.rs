//! The in-hand cap's one rule at the controller seam: the riders the
//! renderer is still working on ride, and every other ready cluster, rider
//! or offer, is taken in one order while it fits, a lone cluster on an
//! empty stream apart. The seeded mix is `controller_in_hand_mix_tests.rs`.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::in_hand::MAX_SH_IN_HAND_BYTES;
use super::stream_tests::{
    MIB, hand_off, hand_off_within_cap, ids, independent, ready_all, reply_placed, view,
};
use super::tests::{controller, hinted_topology};
use super::*;

/// An optional cluster over the cap, its placement open, yields to
/// mandatory work it holds out; back to wait, it is held while that work
/// is in hand, rides alone once the stream is empty, and the optional
/// offers behind it resume once it lands. Uncharged throughout.
#[test]
fn an_optional_cluster_over_the_cap_yields_then_rides_alone() {
    let cap = MAX_SH_IN_HAND_BYTES;
    let big = cap + 8 * MIB;
    let mut c = independent(3);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[big, 0, 0]);
    // Out of view: optional (hysteresis).
    view(&mut c, &[], 0.1);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0], "alone on an empty stream");
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        open_placement: Some(0),
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[0].placing);

    // M arrives: the open placement leaves it no room, so it is named.
    view(&mut c, &[1], 0.2);
    ready_all(&mut c, &[0, 4 * MIB, 0]);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0), "the placement rides");
    assert!(batch.mandatory_cap_held, "named for the renderer to yield");
    assert!(c.states[1].cap_held);
    // The renderer yields: the big cluster waits, its placement undone.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[0].waiting && !c.states[0].placing);

    // M takes the room; an optional offer read meanwhile waits behind the
    // big rider, in today's order.
    view(&mut c, &[1, 2], 0.3);
    ready_all(&mut c, &[0, 0, 2 * MIB]);
    view(&mut c, &[1], 0.4);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 4 * MIB), "M alone");
    assert!(!batch.mandatory_cap_held);
    assert!(c.states[0].cap_held && c.states[2].cap_held);
    reply_placed(&mut c, &batch, &[]);
    // M in hand: the stream is not empty, so nothing over the cap goes.
    let (batch, _) = hand_off_within_cap(&mut c);
    assert!(batch.ready.is_empty());
    reply_placed(&mut c, &batch, &[1]);

    // M landed: the big rider goes alone, uncharged; the offer behind it
    // stays held.
    assert_eq!(c.in_hand_bytes(), 0);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0), "alone, riding");
    assert!(c.states[2].cap_held);
    reply_placed(&mut c, &batch, &[]);
    assert_eq!(c.in_hand_bytes(), big);
    let (batch, _) = hand_off(&mut c);
    assert!(
        batch.ready.is_empty(),
        "nothing beside it while it is in hand"
    );
    reply_placed(&mut c, &batch, &[0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!(
        (ids(&batch), charged),
        (vec![2], 2 * MIB),
        "optional offers resume"
    );
}

/// An optional rider the cap holds back that turns mandatory does not ride
/// past the cap: it is taken in today's order like any other cluster, held
/// while the placed bytes leave it no room, and rides, uncharged, once
/// they land.
#[test]
fn a_held_optional_rider_turned_mandatory_waits_for_room() {
    let mut c = independent(3);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c, &[10 * MIB, 8 * MIB, 0]);
    // Out of view, 1 is optional (hysteresis).
    view(&mut c, &[0], 0.1);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [0], "the budget's first item");
    reply_placed(&mut c, &batch, &[]);
    // 1 is handed and returned untried: an optional rider.
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        waiting_blocked: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    // M takes 16 MiB of the room; the rider no longer fits beside it.
    view(&mut c, &[0, 2], 0.2);
    ready_all(&mut c, &[0, 0, 16 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [2]);
    assert!(c.states[1].cap_held);
    reply_placed(&mut c, &batch, &[]);
    assert_eq!(c.in_hand_bytes(), 26 * MIB);

    // In view again: mandatory, but 6 MiB of room is all there is.
    view(&mut c, &[0, 1, 2], 0.3);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert!(batch.ready.is_empty(), "{:?}", ids(&batch));
    assert_eq!(charged, 0);
    assert!(!batch.mandatory_cap_held, "no optional placement holds it");
    let rider = &c.states[1];
    assert!(rider.waiting && rider.cap_held, "still waiting, uncharged");
    reply_placed(&mut c, &batch, &[0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 0), "room returned");
}

/// A swap's charged waiter is taken ahead of every other cluster: a cluster
/// of a higher class taking its room first would ask a growth the renderer
/// defers until the waiter has tried, and so keep it out drain after drain.
#[test]
fn a_charged_waiter_takes_the_cap_ahead_of_a_higher_class_cluster() {
    // 0 and 2 are drawn (Visible); 1 is pinned (Pinned, below Visible).
    let mut c = controller(hinted_topology(
        vec![0, 1, 2],
        vec![vec![]; 3],
        Vec::new(),
        std::collections::BTreeSet::from([1]),
        Vec::new(),
    ));
    view(&mut c, &[], 0.0);
    ready_all(&mut c, &[0, 20 * MIB, 0]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    // 1 tried and waits on a growth: it rides every hand-off.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    view(&mut c, &[2], 0.1);
    ready_all(&mut c, &[0, 0, 8 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1, 2]);
    let back: Vec<_> = batch
        .ready
        .into_iter()
        .filter(|prepared| prepared.chunk.cluster_id == 1)
        .collect();
    c.apply_drain_outcome(ShDrainOutcome {
        placed: vec![2],
        waiting: back,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    // 0 in view, 8 MiB: no room beside the riding waiter. The swap's
    // drain names 1 for the charge.
    view(&mut c, &[0, 2], 0.2);
    ready_all(&mut c, &[8 * MIB, 0, 0]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    assert!(c.states[0].cap_held);
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        growth_waiters: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[1].growth_charged && !c.states[1].waiting);

    // 24 MiB of room: in today's order 0 would take 8 and leave the waiter
    // out. The waiter goes first.
    assert_eq!(c.in_hand_bytes(), 8 * MIB);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 20 * MIB));
    assert!(c.states[0].cap_held, "0 waits for room");
}

/// Mandatory work that tried and still waits, its room being made by a
/// placement the renderer does not name, keeps riding ahead of a cluster
/// that outranks it, so its placement is never undone for room; one held
/// back before its try is taken in today's order like any other.
#[test]
fn a_mandatory_cluster_whose_room_is_being_made_keeps_riding() {
    let mut c = independent(2);
    view(&mut c, &[1], 0.0);
    ready_all(&mut c, &[0, 20 * MIB]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    // 1 tried: its room is being made, the placement unnamed.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(c.states[1].waiting_tried);
    // 0 outranks it in today's order and would take its room.
    view(&mut c, &[0, 1], 0.1);
    ready_all(&mut c, &[20 * MIB, 0]);
    let (batch, charged) = hand_off_within_cap(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 0), "the rider rides");
    assert!(c.states[0].cap_held);
    // Held back before its try this time: taken in today's order.
    c.apply_drain_outcome(ShDrainOutcome {
        waiting: batch.ready,
        waiting_blocked: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert!(!c.states[1].waiting_tried);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [0], "0 first in today's order");
    assert!(c.states[1].cap_held);
}

/// The drain that at last carries a cluster the cap held back past the trigger
/// still names its wait: that hand-off's own offer never hides it, so the
/// raised budget is there to place it.
#[test]
fn the_drain_that_takes_a_long_held_mandatory_cluster_names_its_wait() {
    use super::waits::SH_WAIT_BUDGET_TRIGGER_DRAINS as TRIGGER;
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[20 * MIB, 0]);
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [0]);
    reply_placed(&mut c, &batch, &[]);
    view(&mut c, &[0, 1], 0.1);
    ready_all(&mut c, &[0, 16 * MIB]);
    for drain in 0..=TRIGGER + 1 {
        let (batch, _) = hand_off_within_cap(&mut c);
        assert!(batch.ready.is_empty() && c.states[1].cap_held);
        // 0 lands in the last of them and returns its room.
        let landed: &[u32] = if drain > TRIGGER { &[0] } else { &[] };
        reply_placed(&mut c, &batch, landed);
    }
    let (batch, _) = hand_off_within_cap(&mut c);
    assert_eq!(ids(&batch), [1]);
    assert!(batch.mandatory_wait_past_trigger);
}
