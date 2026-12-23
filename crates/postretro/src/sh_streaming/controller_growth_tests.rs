//! A pool growth at the controller seam: the sizing hold's hand-off carries
//! no ready cluster and its misses count in the wait's bucket; a swap's
//! waiters are charged ahead of their class until placed, and leave the
//! charged set the first drain they return unplaced; a refused growth fails
//! the ready clusters that asked.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::tests::{controller, topology};
use super::*;
use crate::streaming::load::LoadRank;
use crate::streaming::shared_drain::SharedDrain;
use postretro_visibility::VisibleCells;

fn independent(count: usize) -> ShResidencyController {
    controller(topology((0..count as u32).collect(), vec![vec![]; count]))
}

fn view(c: &mut ShResidencyController, visible: &[u32], now: f64) {
    c.update_targets(&VisibleCells::Culled(visible.to_vec()), None, now)
        .unwrap();
}

fn ready_all(c: &mut ShResidencyController) {
    for request in c.take_requests().unwrap() {
        let prepared = super::tests::prepared(c, request.cluster_id);
        assert_eq!(c.admit_prepared(prepared).unwrap(), ShDrainAdmission::Ready);
    }
}

fn ids(batch: &ShDrainBatch) -> Vec<u32> {
    batch.ready.iter().map(|p| p.chunk.cluster_id).collect()
}

/// One drain through the shared admission: the hand-off and its charge.
fn hand_off(c: &mut ShResidencyController) -> (ShDrainBatch, u64) {
    let mut drain = SharedDrain::default();
    let offered = c
        .begin_drain(true, &mut drain.offers(LoadRank::Running))
        .unwrap();
    drain.admit().unwrap();
    let batch = c
        .finish_drain(offered, drain.share(LoadRank::Running))
        .unwrap();
    let charged = drain
        .share(LoadRank::Running)
        .admission(crate::streaming::request::StreamResource::Sh)
        .bytes;
    (batch, charged)
}

/// The renderer's reply: `waiting` back, `deferred` parked, the rest placed.
fn reply(
    c: &mut ShResidencyController,
    mut batch: ShDrainBatch,
    waiting: &[u32],
    deferred: &[u32],
    growth: ShDrainOutcome,
) {
    let mut back = Vec::new();
    let mut parked = Vec::new();
    let mut placed = Vec::new();
    for prepared in batch.ready.drain(..) {
        let id = prepared.chunk.cluster_id;
        if waiting.contains(&id) {
            back.push(prepared);
        } else if deferred.contains(&id) {
            parked.push(prepared);
        } else {
            placed.push(id);
        }
    }
    c.apply_drain_outcome(ShDrainOutcome {
        placed,
        waiting: back,
        deferred: parked,
        ..growth
    })
    .unwrap();
}

/// AC 45 (P74) and AC 35: while the renderer holds its pool for a sizing,
/// the hand-off carries no ready cluster, waiter or new, and each drawn
/// ready cluster counts in the wait's bucket; the hand-off built in the
/// drain the hold ended still carries none, and the next carries them all.
#[test]
fn the_sizing_hold_hands_off_no_ready_cluster_and_counts_in_the_wait() {
    let mut c = independent(3);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0, 1]);
    // 0 places and lands; 1 asks: the pool is held.
    let held = ShDrainOutcome {
        installed: vec![0],
        pool_held: true,
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1], &[], held);
    view(&mut c, &[0, 1, 2], 0.1);
    ready_all(&mut c);
    let (batch, charged) = hand_off(&mut c);
    assert!(ids(&batch).is_empty() && charged == 0, "{:?}", ids(&batch));
    view(&mut c, &[0, 1, 2], 0.2);
    assert_eq!(c.latest_update_miss_frames().waiting_on_stream, 2);
    // The size returns in this drain: its outcome ends the hold.
    reply(&mut c, batch, &[], &[], ShDrainOutcome::default());
    let (batch, _) = hand_off(&mut c);
    assert_eq!(
        ids(&batch),
        [1, 2],
        "the waiter rides, the new one is offered"
    );
    view(&mut c, &[0, 1, 2], 0.3);
    assert_eq!(c.latest_update_miss_frames().waiting_on_stream, 1);
}

/// AC 44 (P52, P59, P65, P76): a swap's waiters are charged from the next
/// drain, ahead of their class's other SH items; one returned unplaced, its
/// room lost, leaves the charged set and is offered at its own priority.
#[test]
fn growth_waiters_are_charged_first_after_the_swap_until_they_fail() {
    let mut c = independent(4);
    view(&mut c, &[0, 1, 2], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[1, 2], &[], ShDrainOutcome::default());
    // The swap drain: both still wait, named for the charge.
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(
        (ids(&batch), charged),
        (vec![1, 2], 0),
        "waiters ride uncharged"
    );
    let swapped = ShDrainOutcome {
        growth_waiters: vec![1, 2],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1, 2], &[], swapped);
    for id in [1, 2] {
        let state = &c.states[id as usize];
        assert!(state.growth_charged && !state.waiting);
        assert_eq!(ShResidencyController::offer_priority(state), u32::MAX);
    }
    view(&mut c, &[0, 1, 2, 3], 0.1);
    ready_all(&mut c);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(
        ids(&batch)[..2],
        [1, 2],
        "charged ahead of the class's others"
    );
    assert!(charged >= 8, "charged now: {charged}");
    // 1 places; 2's room was taken: it parks behind a retirement.
    reply(&mut c, batch, &[], &[2], ShDrainOutcome::default());
    let state = &c.states[2];
    assert!(!state.growth_charged, "out of the charged set");
    assert_eq!(
        ShResidencyController::offer_priority(state),
        state.effective_priority
    );
}

/// AC 45 (P60): a growth refused under ready clusters the drain did not
/// carry fails them as the growing drain's own refusal does.
#[test]
fn a_refused_growth_fails_its_waiting_askers() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    let held = ShDrainOutcome {
        pool_held: true,
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1], &[], held);
    let (batch, _) = hand_off(&mut c);
    assert!(ids(&batch).is_empty());
    let permits = c.permits_in_use();
    let refused = ShDrainOutcome {
        growth_refused: vec![1],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[], &[], refused);
    assert_eq!(c.state(1), Some(ClusterResidencyState::Failed));
    assert_eq!(c.permits_in_use(), permits - 1);
}

/// Read every requested cluster, each `bytes[id]` decoded bytes.
fn ready_sized(c: &mut ShResidencyController, bytes: &[u64]) {
    for request in c.take_requests().unwrap() {
        let id = request.cluster_id;
        let prepared = PreparedShCluster {
            verdict: Default::default(),
            generation: c.generation(),
            content_tag: c.content_tag(),
            chunk: postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload {
                cluster_id: id,
                bytes: vec![0; bytes[id as usize] as usize],
                blocks: Vec::new(),
            },
        };
        assert_eq!(c.admit_prepared(prepared).unwrap(), ShDrainAdmission::Ready);
    }
}

/// AC 44 (P68): after the swap, a charged growth waiter larger than the
/// drain's whole admission heads the merged order and is admitted alone, as
/// the first-item rule admits any first item; the smaller ready cluster of
/// its class waits behind it, uncharged.
#[test]
fn a_charged_waiter_past_the_budget_enters_alone_first() {
    use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN as BUDGET;
    let mut c = independent(2);
    let bytes = [2 * BUDGET, 4];
    view(&mut c, &[0], 0.0);
    ready_sized(&mut c, &bytes);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0]);
    // It waits on a growth, then the growth swaps.
    reply(&mut c, batch, &[0], &[], ShDrainOutcome::default());
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0));
    let swapped = ShDrainOutcome {
        growth_waiters: vec![0],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[0], &[], swapped);
    view(&mut c, &[0, 1], 0.1);
    ready_sized(&mut c, &bytes);
    assert_eq!(c.states[0].class, c.states[1].class, "one class");
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0], "alone, ahead of its class");
    assert_eq!(charged, 2 * BUDGET, "charged whole, past the budget");
    assert!(c.ready.contains_key(&1), "the smaller one waits behind it");
}

/// A swap's waiter that stopped being mandatory before the swap is not
/// charged ahead of its class: it is offered and charged as ordinary work.
#[test]
fn a_demoted_growth_waiter_is_offered_as_ordinary_work() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[1], &[], ShDrainOutcome::default());
    // Out of view before the swap: hysteresis keeps it a target, optional.
    view(&mut c, &[0], 0.1);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [1]);
    let swapped = ShDrainOutcome {
        growth_waiters: vec![1],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1], &[], swapped);
    let state = &c.states[1];
    assert!(!state.growth_charged && !state.waiting, "ordinary work");
    assert_eq!(
        ShResidencyController::offer_priority(state),
        state.effective_priority
    );
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 4), "offered and charged");

    // Charged already, a waiter demoted after the swap leaves the charge.
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[1], &[], ShDrainOutcome::default());
    let (batch, _) = hand_off(&mut c);
    let swapped = ShDrainOutcome {
        growth_waiters: vec![1],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1], &[], swapped);
    assert!(c.states[1].growth_charged);
    view(&mut c, &[0], 0.1);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 4));
    assert!(!c.states[1].growth_charged, "out of the charged set");
}

/// A charged waiter the drain never tried, behind another's open
/// placement, keeps its charge: offered and charged first again next drain,
/// and counted in the wait's bucket meanwhile. One whose own try left it
/// unplaced leaves the charged set.
#[test]
fn a_charged_waiter_the_drain_never_tried_keeps_its_charge() {
    let mut c = independent(3);
    view(&mut c, &[0, 1, 2], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[1, 2], &[], ShDrainOutcome::default());
    let (batch, _) = hand_off(&mut c);
    let swapped = ShDrainOutcome {
        growth_waiters: vec![1, 2],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1, 2], &[], swapped);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1, 2], 8), "both charged");
    // 1's placement opens and holds the drain; 2 is never tried.
    let blocked = ShDrainOutcome {
        open_placement: Some(1),
        waiting_blocked: vec![2],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[1, 2], &[], blocked);
    let (tried, untried) = (&c.states[1], &c.states[2]);
    assert!(!tried.growth_charged && tried.placing, "its own try failed");
    assert!(untried.growth_charged, "never tried: still charged");
    assert_eq!(ShResidencyController::offer_priority(untried), u32::MAX);
    assert!(ShResidencyController::waits_on_stream(untried));
    view(&mut c, &[0, 1, 2], 0.1);
    assert_eq!(
        c.latest_update_miss_frames().waiting_on_stream,
        3,
        "0 with its writes out, 1 placing, 2 behind it"
    );
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(
        (ids(&batch), charged),
        (vec![1, 2], 4),
        "the open placement rides uncharged; the untried waiter is charged"
    );
}

/// Two charged waiters of one class, the shared budget room for one a
/// drain: the first, short of room, asks a growth the renderer defers until
/// the second has tried. Its deferred ask spends its charge
/// (`charge_spent`), so it rides as a blocked waiter, uncharged, and the
/// second is admitted and tries in the next drain; then the first asks.
#[test]
fn a_charged_waiter_whose_ask_is_deferred_spends_its_charge() {
    use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN as BUDGET;
    let mut c = independent(2);
    let bytes = [BUDGET, BUDGET];
    view(&mut c, &[0, 1], 0.0);
    ready_sized(&mut c, &bytes);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0], "the budget's one item");
    // 0 waits on a growth; 1 joins it.
    reply(&mut c, batch, &[0], &[], ShDrainOutcome::default());
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0, 1]);
    reply(&mut c, batch, &[0, 1], &[], ShDrainOutcome::default());
    // The swap.
    let (batch, _) = hand_off(&mut c);
    let swapped = ShDrainOutcome {
        waiting_blocked: vec![0, 1],
        growth_waiters: vec![0, 1],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[0, 1], &[], swapped);
    assert!(c.states[0].growth_charged && c.states[1].growth_charged);

    // Each drain the renderer replies as it does: a charged waiter short of
    // room asks, deferred while another has yet to try.
    let mut tried_by = None;
    for drain in 0..4 {
        let (batch, charged) = hand_off(&mut c);
        let handed = ids(&batch);
        if handed.contains(&1) {
            assert_eq!(charged, BUDGET, "the rider 0 rides uncharged");
            tried_by = Some(drain);
            break;
        }
        assert_eq!(handed, [0], "the budget's one item");
        let spent = ShDrainOutcome {
            waiting_blocked: vec![0],
            charge_spent: vec![0],
            ..ShDrainOutcome::default()
        };
        reply(&mut c, batch, &[0], &[], spent);
        let state = &c.states[0];
        assert!(
            !state.growth_charged && state.waiting,
            "spent, still waiting"
        );
        assert!(c.states[1].growth_charged);
    }
    assert_eq!(
        tried_by,
        Some(1),
        "1 tries the drain after 0's ask is deferred"
    );
}

/// Three charged waiters handed together, all short of room: the renderer
/// spends the first two charges on deferred asks and the third asks. No
/// waiter is charged after; the sizing hold carries none, and then all
/// three ride uncharged, the first two joining the growth.
#[test]
fn three_charged_askers_leave_no_charge() {
    let mut c = independent(3);
    view(&mut c, &[0, 1, 2], 0.0);
    ready_sized(&mut c, &[2 << 20; 3]);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0, 1, 2]);
    reply(&mut c, batch, &[0, 1, 2], &[], ShDrainOutcome::default());
    let (batch, _) = hand_off(&mut c);
    let swapped = ShDrainOutcome {
        waiting_blocked: vec![0, 1, 2],
        growth_waiters: vec![0, 1, 2],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[0, 1, 2], &[], swapped);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0, 1, 2], 6 << 20));
    let asked = ShDrainOutcome {
        waiting_blocked: vec![0, 1],
        charge_spent: vec![0, 1],
        pool_held: true,
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[0, 1, 2], &[], asked);
    assert!(
        (0..3).all(|id| !c.states[id].growth_charged),
        "no charge left"
    );
    let (batch, _) = hand_off(&mut c);
    assert!(batch.ready.is_empty(), "the sizing hold");
    reply(&mut c, batch, &[], &[], ShDrainOutcome::default());
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(
        (ids(&batch), charged),
        (vec![0, 1, 2], 0),
        "riders, uncharged"
    );
    let joined = ShDrainOutcome {
        waiting_blocked: vec![2],
        ..ShDrainOutcome::default()
    };
    reply(&mut c, batch, &[0, 1, 2], &[], joined);
    assert!((0..3).all(|id| !c.states[id].growth_charged));
}

/// A growth's refusals name only ready clusters the drain did not carry,
/// each once; a blocked id is a waiting cluster other than the open
/// placement, named once.
#[test]
fn growth_refusals_and_blocked_waiters_name_only_what_they_may() {
    let c = independent(3);
    let waiting = |ids: &[u32]| -> Vec<PreparedShCluster> {
        ids.iter()
            .map(|&id| super::tests::prepared(&c, id))
            .collect()
    };
    let valid = |outcome: ShDrainOutcome| super::outcome::validate_outcome_lists(&outcome).is_ok();
    assert!(valid(ShDrainOutcome {
        waiting: waiting(&[0, 1]),
        open_placement: Some(1),
        waiting_blocked: vec![0],
        growth_refused: vec![2],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        waiting: waiting(&[0]),
        growth_refused: vec![0],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        placed: vec![0],
        growth_whole_map_refused: vec![0],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        growth_refused: vec![2],
        growth_whole_map_refused: vec![2],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        waiting_blocked: vec![0],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        waiting: waiting(&[0]),
        open_placement: Some(0),
        waiting_blocked: vec![0],
        ..ShDrainOutcome::default()
    }));
    assert!(!valid(ShDrainOutcome {
        waiting: waiting(&[0]),
        waiting_blocked: vec![0, 0],
        ..ShDrainOutcome::default()
    }));
}
