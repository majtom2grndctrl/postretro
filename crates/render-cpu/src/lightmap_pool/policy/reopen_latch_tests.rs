// The spent compaction's reopen, latched for the planning worker: every changed drain's demand checked at the chain's head, none on the frame thread.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::demand_pass::{ReopenEntry, demand_work};
use super::pool_test_fixtures::*;
use super::worker_plan_tests::Lockstep;
use super::*;

/// Two half-full layers, 32 + 20 wide each, at a two-layer device limit:
/// block 4 (24 wide) needs a compaction, and block 5 fills a whole layer, so
/// a demand with it is past the pool even compacted.
fn crossed_layers() -> Lockstep {
    let extents = [(32, 64), (20, 64), (32, 64), (20, 64), (24, 64), (64, 64)];
    let model = || test_model(extents.to_vec(), ALIGN, EDGE, 2, 2).unwrap();
    let mut pair = Lockstep::new(model(), model());
    pair.drain(&[mandatory(0), mandatory(1)], &[], &[0, 1]);
    pair.drain(&[mandatory(2), mandatory(3)], &[], &[2, 3]);
    pair.drain(&[mandatory(4), mandatory(5)], &[], &[4, 5]);
    for model in [&pair.reference, &pair.worker] {
        assert!(
            model.pools[POOL].room.compaction_spent,
            "the demand past the pool spent it"
        );
    }
    pair
}

fn spent(model: &LightmapPoolModel) -> bool {
    model.pools[POOL].room.compaction_spent
}

// The latch is per drain, not per chain: a demand that packed in an earlier
// changed drain reopens the gate though the demand at the chain's head is
// past the pool again. Checking only that demand would skip the compaction
// today's chain runs.
#[test]
fn a_demand_that_packed_in_any_logged_drain_reopens_at_the_chain_head() {
    let mut pair = crossed_layers();
    let chains = pair.chains;

    // Block 5 leaves: the rest packs, and today's drain reopens here.
    pair.drain(&[], &[5], &[]);
    assert!(!spent(&pair.reference));
    assert!(
        spent(&pair.worker),
        "the frame thread packs nothing; it logs"
    );
    // Block 5 is back: past the pool again, and the gate stays open today.
    pair.drain(&[mandatory(5)], &[], &[]);
    assert!(!spent(&pair.reference));
    assert!(spent(&pair.worker));
    assert_eq!(
        pair.worker
            .reopen_log
            .iter()
            .filter(|&&e| e == ReopenEntry::Mark)
            .count(),
        2,
        "one mark a changed drain"
    );

    // Block 5's pair arrives. The chain's head reads the log, and its chain
    // equals today's, which repacks with the gate open.
    let before = demand_work();
    pair.drain(&[], &[], &[5]);
    assert_eq!(pair.chains, chains + 1, "the pair asked for a chain");
    assert!(
        pair.worker.reopen_log.is_empty(),
        "the landing ends the log"
    );
    assert_eq!(spent(&pair.worker), spent(&pair.reference));
    assert!(
        demand_work()[0] > before[0],
        "the worker packed the logged demands"
    );
}

#[test]
fn a_demand_still_past_the_pool_in_every_logged_drain_stays_spent() {
    let mut pair = crossed_layers();
    // A band target comes and goes: no mandatory change, no mark.
    pair.drain(&[band(1, 3)], &[], &[]);
    pair.drain(&[mandatory(1)], &[], &[]);
    // Block 0 leaves and comes back: past the pool both times.
    pair.drain(&[], &[0], &[]);
    pair.drain(&[mandatory(0)], &[], &[0]);
    assert!(spent(&pair.reference));
    assert!(spent(&pair.worker));
}

// An aborted drain's entries leave the log with it, and a dropped request's
// log stays for the next chain.
#[test]
fn an_aborted_drain_takes_its_log_entries_back() {
    let mut pair = crossed_layers();
    let model = &mut pair.worker;
    let logged = model.reopen_log.len();
    model.plan_drain(DrainRequest {
        target_remove: &[5],
        ..DrainRequest::default()
    });
    assert!(model.reopen_log.len() > logged);
    model.abort_drain();
    assert_eq!(model.reopen_log.len(), logged);
    assert_eq!(model.target(5).map(|t| t.is_band()), Some(false));
}

// AC 6's latch half: a changed drain off the frame thread packs no demand
// however many drains the log holds.
#[test]
fn a_changed_drain_with_a_spent_compaction_packs_nothing_on_the_frame_thread() {
    let mut pair = crossed_layers();
    for round in 0..8 {
        let (set, remove): (Vec<_>, Vec<u32>) = match round % 2 {
            0 => (Vec::new(), vec![5]),
            _ => (vec![mandatory(5)], Vec::new()),
        };
        let before = demand_work();
        pair.worker.plan_drain(DrainRequest {
            target_set: &set,
            target_remove: &remove,
            ..DrainRequest::default()
        });
        assert_eq!(demand_work()[0], before[0], "round {round}: no pack");
        assert!(!pair.worker.level_held());
    }
}
