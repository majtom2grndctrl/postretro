//! A pool growth at the controller seam: the sizing hold's hand-off carries
//! no ready cluster and its misses count in the wait's bucket; a swap's
//! waiters are charged ahead of their class until placed, and leave the
//! charged set the first drain they return unplaced; a refused growth fails
//! the ready clusters that asked.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::tests::{controller, topology};
use super::*;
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
    let mut batch = c.begin_drain(true, &mut drain).unwrap();
    drain.admit().unwrap();
    c.finish_drain(&mut batch, &drain).unwrap();
    let charged = drain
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
