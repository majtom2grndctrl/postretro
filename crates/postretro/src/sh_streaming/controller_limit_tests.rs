//! The renderer's per-drain limits at the controller seam: a waiting cluster
//! rides each hand-off first and uncharged, a mandatory waiter keeps the
//! capacity policy named, a demoted waiter is offered and charged again, and
//! a cluster whose eviction a limit stopped part-way finishes leaving before
//! it is read again.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Bounded SH pool)

use super::tests::{controller, topology};
use super::*;
use crate::streaming::load::LoadRank;
use crate::streaming::shared_drain::SharedDrain;
use postretro_visibility::VisibleCells;

pub(super) fn independent(count: usize) -> ShResidencyController {
    controller(topology((0..count as u32).collect(), vec![vec![]; count]))
}

pub(super) fn view(c: &mut ShResidencyController, visible: &[u32], now: f64) {
    c.update_targets(&VisibleCells::Culled(visible.to_vec()), None, now)
        .unwrap();
}

pub(super) fn ready_all(c: &mut ShResidencyController) {
    for request in c.take_requests().unwrap() {
        let prepared = super::tests::prepared(c, request.cluster_id);
        assert_eq!(c.admit_prepared(prepared).unwrap(), ShDrainAdmission::Ready);
    }
}

fn ids(batch: &ShDrainBatch) -> Vec<u32> {
    batch.ready.iter().map(|p| p.chunk.cluster_id).collect()
}

/// One drain through the shared admission, returning the hand-off and the
/// bytes it charged.
pub(super) fn hand_off(c: &mut ShResidencyController) -> (ShDrainBatch, u64) {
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

/// The renderer's reply: `waiting` handed back, the rest placed and landed.
pub(super) fn reply(c: &mut ShResidencyController, mut batch: ShDrainBatch, waiting: &[u32]) {
    let (back, placed): (Vec<_>, Vec<_>) = batch
        .ready
        .drain(..)
        .partition(|prepared| waiting.contains(&prepared.chunk.cluster_id));
    let placed: Vec<u32> = placed.iter().map(|p| p.chunk.cluster_id).collect();
    c.apply_drain_outcome(ShDrainOutcome {
        placed: placed.clone(),
        installed: placed,
        waiting: back,
        ..ShDrainOutcome::default()
    })
    .unwrap();
}

// AC 32 (P39, P45) and AC 22 (P18): a cluster the renderer returns to wait
// keeps its permit and charge, rides every later hand-off ahead of newly
// admitted work without being charged again, keeps the drain naming the
// mandatory set and the victim list though no new mandatory payload is
// ready, and counts a drawn miss in the wait's bucket.
#[test]
fn a_waiting_cluster_rides_each_hand_off_first_and_uncharged() {
    let mut c = independent(4);
    // Cluster 3 resident and then optional (hysteresis): a victim.
    view(&mut c, &[3], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[]);
    c.promote_composed_clusters();
    view(&mut c, &[0, 1], 1.0);
    ready_all(&mut c);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0, 1]);
    assert_eq!(charged, 8);
    reply(&mut c, batch, &[0]);
    assert_eq!(c.state(0), Some(ClusterResidencyState::Ready));
    assert_eq!(c.permits_in_use(), 1);
    let installed = c.counters().decoded_bytes_installed;
    for frame in 0..3 {
        view(&mut c, &[0, 1, 2], 1.1 + f64::from(frame) * 0.01);
        assert_eq!(
            c.latest_update_miss_frames().waiting_on_stream,
            1,
            "the waiter's frame counts in the wait's bucket"
        );
        ready_all(&mut c);
        let (batch, charged) = hand_off(&mut c);
        // The waiter first; a newly ready cluster after it, charged alone.
        let expected: &[u32] = if frame == 0 { &[0, 2] } else { &[0] };
        assert_eq!(ids(&batch), expected);
        assert_eq!(charged, if frame == 0 { 4 } else { 0 });
        assert_eq!(batch.mandatory, [0, 1, 2]);
        assert_eq!(batch.victims, [3]);
        reply(&mut c, batch, &[0]);
    }
    assert_eq!(c.counters().decoded_bytes_installed, installed + 4);
    assert!(c.stream_facts().longest_mandatory_wait_drains >= 3);
    // Placed at last: its wait ends.
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[]);
    assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
}

// AC 66 at the controller seam: the hand-off names a mandatory wait past the
// trigger from the drain after the wait passes it, counted as the stream
// facts count it, and stops naming it once the cluster is placed. A waiter
// that is not mandatory, or one that stops being mandatory, never names it.
#[test]
fn the_hand_off_names_a_mandatory_wait_past_the_trigger_until_it_ends() {
    use super::waits::SH_WAIT_BUDGET_TRIGGER_DRAINS as TRIGGER;
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    let mut flags = Vec::new();
    for _ in 0..=TRIGGER + 1 {
        let (batch, _) = hand_off(&mut c);
        flags.push(batch.mandatory_wait_past_trigger);
        reply(&mut c, batch, &[0]);
    }
    let waited = c.stream_facts().longest_mandatory_wait_drains;
    assert_eq!(waited, TRIGGER + 2);
    let mut expected = vec![false; TRIGGER as usize + 1];
    expected.push(true);
    assert_eq!(
        flags, expected,
        "named once the wait has passed the trigger"
    );
    let (batch, _) = hand_off(&mut c);
    assert!(batch.mandatory_wait_past_trigger);
    reply(&mut c, batch, &[]);
    let (batch, _) = hand_off(&mut c);
    assert!(!batch.mandatory_wait_past_trigger, "placed: the wait ended");
    reply(&mut c, batch, &[]);

    // Out of view, the waiter is optional (hysteresis): never named.
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    for _ in 0..=TRIGGER {
        let (batch, _) = hand_off(&mut c);
        reply(&mut c, batch, &[0]);
    }
    view(&mut c, &[], 0.5);
    for _ in 0..3 {
        let (batch, _) = hand_off(&mut c);
        assert!(
            !batch.mandatory_wait_past_trigger,
            "optional waits name nothing"
        );
        reply(&mut c, batch, &[0]);
    }
    assert!(c.stream_facts().longest_wait_drains > TRIGGER);
}

// AC 34 (P48): a mandatory waiter that stops being mandatory leaves the
// wait: it is offered and charged as optional work, as today's deferral is.
#[test]
fn a_demoted_waiter_is_offered_and_charged_as_optional() {
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[0]);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 0), "waiting, uncharged");
    reply(&mut c, batch, &[0]);
    // Out of view: hysteresis keeps it a target, optional now.
    view(&mut c, &[], 0.5);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!(ids(&batch), [0]);
    assert!(batch.mandatory.is_empty());
    assert_eq!(charged, 4, "offered and charged as optional work");
    reply(&mut c, batch, &[]);
}

// The renderer's open placement is never undone for being left out of an
// offer: a demoted waiter whose placement is open keeps riding every
// hand-off, uncharged and outside admission, while it stays a target; once
// its placement closes, the next demotion offers and charges it again.
#[test]
fn a_demoted_waiter_whose_placement_is_open_keeps_riding_uncharged() {
    let reply_open = |c: &mut ShResidencyController, mut batch: ShDrainBatch| {
        c.apply_drain_outcome(ShDrainOutcome {
            waiting: std::mem::take(&mut batch.ready),
            open_placement: Some(0),
            ..ShDrainOutcome::default()
        })
        .unwrap();
    };
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply_open(&mut c, batch);
    // Out of view: optional now, its placement still open.
    view(&mut c, &[], 0.5);
    for _ in 0..3 {
        let (batch, charged) = hand_off(&mut c);
        assert_eq!((ids(&batch), charged), (vec![0], 0), "rides, uncharged");
        assert!(batch.mandatory.is_empty(), "its room is held no more");
        reply_open(&mut c, batch);
    }
    // An outcome naming an open placement it did not return is refused.
    let (batch, _) = hand_off(&mut c);
    let refused = c.apply_drain_outcome(ShDrainOutcome {
        placed: ids(&batch),
        installed: ids(&batch),
        open_placement: Some(0),
        ..ShDrainOutcome::default()
    });
    assert!(refused.is_err());
}

// AC 67's player-side lateness: the wait while mandatory counts from the
// drain a cluster became mandatory, never the drains it waited as optional
// work, and starts again if it turns optional and back. The trigger keeps
// the whole wait, so a long optional wait raises the budget the drain it
// turns mandatory.
#[test]
fn the_wait_while_mandatory_counts_from_the_drain_it_became_mandatory() {
    use super::waits::SH_WAIT_BUDGET_TRIGGER_DRAINS as TRIGGER;
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[0]);
    let facts = c.stream_facts();
    assert_eq!(
        (
            facts.longest_mandatory_wait_drains,
            facts.longest_wait_while_mandatory_drains
        ),
        (1, 1)
    );
    // Optional for longer than the trigger: no wait while mandatory.
    view(&mut c, &[], 0.5);
    for _ in 0..=TRIGGER + 1 {
        let (batch, _) = hand_off(&mut c);
        reply(&mut c, batch, &[0]);
        let facts = c.stream_facts();
        assert_eq!(facts.longest_mandatory_wait_drains, 0);
        assert_eq!(facts.longest_wait_while_mandatory_drains, 0);
    }
    let waited = c.stream_facts().longest_wait_drains;
    assert_eq!(waited, TRIGGER + 3);
    // Mandatory again: the trigger fires at once on the whole wait, while
    // the wait while mandatory starts from this drain.
    view(&mut c, &[0], 0.6);
    for k in 1..=3 {
        let (batch, _) = hand_off(&mut c);
        assert!(batch.mandatory_wait_past_trigger, "drain {k}");
        reply(&mut c, batch, &[0]);
        let facts = c.stream_facts();
        assert_eq!(facts.longest_wait_while_mandatory_drains, k, "drain {k}");
        assert_eq!(facts.longest_mandatory_wait_drains, waited + k);
    }
    // Placed: both end.
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[]);
    let facts = c.stream_facts();
    assert_eq!(
        (
            facts.longest_mandatory_wait_drains,
            facts.longest_wait_while_mandatory_drains
        ),
        (0, 0)
    );
}

// AC 27 (P92) at the controller: a departure the renderer stopped part-way
// is no longer Sampleable, is requested by nobody, and is confirmed in a
// later drain that did not request it; re-targeted meanwhile, it is read
// again only once it has finished leaving.
#[test]
fn a_part_evicted_cluster_finishes_leaving_before_it_is_read_again() {
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[]);
    c.promote_composed_clusters();
    view(&mut c, &[1], 5.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[]);
    c.promote_composed_clusters();
    // Past its hysteresis window: a departure.
    view(&mut c, &[1], 8.0);
    let (batch, _) = hand_off(&mut c);
    assert_eq!(batch.evictions, [0]);
    c.apply_drain_outcome(ShDrainOutcome {
        placed: ids(&batch),
        installed: ids(&batch),
        evicting: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    // Re-targeted part-way: drawn, it misses; nothing reads it yet.
    let misses = c.counters().miss_buckets.waiting_on_stream;
    view(&mut c, &[0, 1], 8.1);
    assert_eq!(c.counters().miss_buckets.waiting_on_stream, misses + 1);
    assert!(c.take_requests().unwrap().is_empty());
    assert_eq!(c.unsettled_targets(), Some(1));
    let (batch, _) = hand_off(&mut c);
    assert!(batch.evictions.is_empty(), "no one requests it again");
    // Its last records land in this drain, which did not request it.
    c.apply_drain_outcome(ShDrainOutcome {
        evicted: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.state(0), Some(ClusterResidencyState::Absent));
    let reads: Vec<u32> = c
        .take_requests()
        .unwrap()
        .iter()
        .map(|request| request.cluster_id)
        .collect();
    assert_eq!(reads, [0], "read again once it has left");
}

// A waiter the renderer drops or refuses leaves the wait with its payload.
// Read again, it is fresh work: offered and charged, never carried
// uncharged as a waiter.
#[test]
fn a_refused_or_dropped_waiter_read_again_is_offered_and_charged() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c);
    let (batch, _) = hand_off(&mut c);
    reply(&mut c, batch, &[0, 1]);
    for id in [0, 1] {
        let state = &c.states[id as usize];
        assert!(state.waiting && state.waiting_mandatory, "cluster {id}");
    }
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0, 1], 0), "both ride");
    c.apply_drain_outcome(ShDrainOutcome {
        whole_map_refused: vec![0],
        dropped: vec![1],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.state(0), Some(ClusterResidencyState::Failed));
    assert_eq!(c.state(1), Some(ClusterResidencyState::Absent));
    for id in [0, 1] {
        let state = &c.states[id as usize];
        assert!(
            !state.waiting && !state.waiting_mandatory,
            "cluster {id} left the wait"
        );
    }

    // The dropped one is read again at once.
    ready_all(&mut c);
    assert_eq!(c.state(1), Some(ClusterResidencyState::Ready));
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![1], 4), "offered and charged");
    reply(&mut c, batch, &[]);

    // The refused one is read again once its retry is due.
    view(&mut c, &[0, 1], HYSTERESIS_SECONDS);
    assert_eq!(c.state(0), Some(ClusterResidencyState::Absent));
    ready_all(&mut c);
    assert!(!c.states[0].waiting);
    let (batch, charged) = hand_off(&mut c);
    assert_eq!((ids(&batch), charged), (vec![0], 4), "offered and charged");
    reply(&mut c, batch, &[]);
    assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
}
