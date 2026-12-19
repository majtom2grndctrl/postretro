//! The renderer's write stream at the controller seam: placed clusters keep
//! their permit and ready charge until they land, a placed cluster that
//! leaves the targets lands and then departs, and the in-hand cap holds
//! ready work back, uncharged, in the stream-wait bucket.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::in_hand::MAX_SH_IN_HAND_BYTES;
use super::tests::{controller, topology};
use super::*;
use crate::streaming::drain_budget::{DrainItem, DrainRank, MAX_INSTALL_DECODED_BYTES_PER_DRAIN};
use crate::streaming::request::StreamResource;
use crate::streaming::shared_drain::SharedDrain;
use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;
use postretro_visibility::VisibleCells;

const MIB: u64 = 1024 * 1024;

fn independent(count: usize) -> ShResidencyController {
    controller(topology((0..count as u32).collect(), vec![vec![]; count]))
}

fn view(c: &mut ShResidencyController, visible: &[u32], now: f64) {
    c.update_targets(&VisibleCells::Culled(visible.to_vec()), None, now)
        .unwrap();
}

/// Read every requested cluster, each `bytes[id]` decoded bytes.
fn ready_all(c: &mut ShResidencyController, bytes: &[u64]) {
    for request in c.take_requests().unwrap() {
        let id = request.cluster_id;
        let prepared = PreparedShCluster {
            verdict: Default::default(),
            generation: c.generation(),
            content_tag: c.content_tag(),
            chunk: DecodedClusterShPayload {
                cluster_id: id,
                bytes: vec![0; bytes[id as usize] as usize],
                blocks: Vec::new(),
            },
        };
        assert_eq!(c.admit_prepared(prepared).unwrap(), ShDrainAdmission::Ready);
    }
}

fn ids(batch: &ShDrainBatch) -> Vec<u32> {
    batch.ready.iter().map(|p| p.chunk.cluster_id).collect()
}

/// One drain whose renderer places every handed cluster and lands those in
/// `landing`.
fn place(c: &mut ShResidencyController, landing: &[u32]) -> Vec<u32> {
    let batch = c.take_async_drain_batch().unwrap();
    let placed = ids(&batch);
    c.apply_drain_outcome(ShDrainOutcome {
        placed: placed.clone(),
        installed: landing.to_vec(),
        ..ShDrainOutcome::default()
    })
    .unwrap();
    placed
}

fn land(c: &mut ShResidencyController, installed: &[u32]) -> ShDrainBatch {
    let batch = c.take_async_drain_batch().unwrap();
    c.apply_drain_outcome(ShDrainOutcome {
        placed: ids(&batch),
        installed: installed.to_vec(),
        ..ShDrainOutcome::default()
    })
    .unwrap();
    batch
}

/// AC 19 (P86) and AC 22 (P18): a placed cluster keeps its stream permit
/// and ready-byte charge until its writes land, is charged once (in the
/// drain that placed it) and is not offered again.
#[test]
fn a_placed_cluster_holds_its_permit_and_charge_until_it_lands() {
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c, &[4, 6]);
    assert_eq!(place(&mut c, &[]), [0, 1]);
    for id in [0, 1] {
        assert_eq!(c.state(id), Some(ClusterResidencyState::Placed));
    }
    assert_eq!(c.permits_in_use(), 2);
    assert_eq!(c.cpu().ready.current_bytes, 10);
    assert_eq!(c.ready_row().reserved(), 10);
    assert_eq!(c.in_hand_bytes(), 10);
    assert_eq!(c.counters().installs, 0);
    assert_eq!(c.counters().decoded_bytes_installed, 10, "charged once");

    // Not offered again while its writes are out.
    let mut drain = SharedDrain::default();
    let mut batch = c.begin_drain(true, &mut drain).unwrap();
    drain.admit().unwrap();
    c.finish_drain(&mut batch, &drain).unwrap();
    assert!(batch.ready.is_empty());
    assert_eq!(drain.admission(StreamResource::Sh).bytes, 0);
    c.apply_drain_outcome(ShDrainOutcome {
        installed: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
    assert_eq!(c.state(1), Some(ClusterResidencyState::Placed));
    assert_eq!((c.permits_in_use(), c.cpu().ready.current_bytes), (1, 6));
    land(&mut c, &[1]);
    assert_eq!((c.permits_in_use(), c.cpu().ready.current_bytes), (0, 0));
    assert_eq!(c.counters().installs, 2);
    assert_eq!(c.counters().decoded_bytes_installed, 10);

    // An install the renderer never placed is a broken outcome.
    let error = c
        .apply_drain_outcome(ShDrainOutcome {
            installed: vec![1],
            ..ShDrainOutcome::default()
        })
        .unwrap_err();
    assert!(matches!(
        error,
        ShResidencyControllerError::InvalidDrainOutcome(_)
    ));
}

/// AC 9 (P81), the controller's half: a placed cluster that leaves the
/// targets while its writes are out is never named for eviction while out,
/// is installed when they land, and then departs by eviction.
#[test]
fn a_placed_cluster_that_leaves_the_targets_lands_and_then_departs() {
    let mut c = independent(1);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[4]);
    place(&mut c, &[]);
    view(&mut c, &[], 1.0);
    view(&mut c, &[], 1.0 + HYSTERESIS_SECONDS + 0.1);
    assert!(!c.is_targeted(0));
    assert_eq!(c.state(0), Some(ClusterResidencyState::Placed));
    let batch = land(&mut c, &[0]);
    assert!(batch.evictions.is_empty(), "nothing names a placed cluster");
    assert_eq!(c.state(0), Some(ClusterResidencyState::InstalledUncomposed));
    assert_eq!(c.permits_in_use(), 0);
    c.promote_composed_clusters();
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(batch.evictions, [0], "a resident that left departs");
    c.apply_drain_outcome(ShDrainOutcome {
        evicted: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.state(0), Some(ClusterResidencyState::Absent));
    assert_eq!(c.counters().evictions, 1);
}

/// AC 18 (P85, P68): at the in-hand cap no SH item is offered; the ready
/// clusters wait uncharged, refused, suppressed and dropped by nothing, and
/// a drawn one counts in the stream-wait bucket. When the writes land they
/// are offered in today's order. With the stream empty a cluster larger than
/// the cap is offered alone; below the cap the offer is today's.
#[test]
fn at_the_in_hand_cap_ready_work_waits_uncharged_and_returns_in_order() {
    let cap = MAX_SH_IN_HAND_BYTES;
    let mut c = independent(4);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[cap, 0, 0, 0]);
    assert_eq!(place(&mut c, &[]), [0], "the stream was empty");
    assert_eq!(c.in_hand_bytes(), cap);

    view(&mut c, &[0, 1, 2, 3], 1.0);
    ready_all(&mut c, &[cap, MIB, 2 * MIB, 3 * MIB]);
    let mut drain = SharedDrain::default();
    let mut batch = c.begin_drain(true, &mut drain).unwrap();
    drain.admit().unwrap();
    c.finish_drain(&mut batch, &drain).unwrap();
    assert!(batch.ready.is_empty(), "at the cap nothing is offered");
    assert_eq!(drain.admission(StreamResource::Sh).bytes, 0, "uncharged");
    c.apply_drain_outcome(ShDrainOutcome::default()).unwrap();
    for id in [1, 2, 3] {
        let state = &c.states[id as usize];
        assert_eq!(state.state, ClusterResidencyState::Ready);
        assert!(state.cap_held && !state.suppressed);
        assert!(c.is_targeted(id));
    }
    assert_eq!(c.permits_in_use(), 4);

    // Drawn while placed, or while the cap holds it back: each frame counts
    // in the wait's bucket, and an episode that starts there counts there.
    view(&mut c, &[0, 1], 2.0);
    let frames = c.latest_update_miss_frames();
    assert_eq!(frames.waiting_on_stream, 2, "{frames:?}");
    assert_eq!(frames.held_by_drain_budget, 0);
    let before = c.counters().miss_buckets.waiting_on_stream;
    view(&mut c, &[2], 2.5);
    assert_eq!(
        c.counters().miss_buckets.waiting_on_stream,
        before + 1,
        "a fresh episode"
    );

    // The writes land: room returns and the offer is today's order.
    view(&mut c, &[0, 1, 2, 3], 3.0);
    let batch = land(&mut c, &[0]);
    assert!(
        batch.ready.is_empty(),
        "the landing drain's hand-off came first"
    );
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(ids(&batch), [1, 2, 3]);
    assert!(c.states.iter().all(|state| !state.cap_held));

    // Stream empty: a cluster over the cap goes alone, ahead of the rest.
    let mut c = independent(2);
    view(&mut c, &[0, 1], 0.0);
    ready_all(&mut c, &[cap + MIB, MIB]);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(ids(&batch), [0], "alone");
    assert!(c.states[1].cap_held);
}

/// AC 22 (P18): with the cap holding SH work back, every other item is
/// admitted as it would be were those clusters absent from the offer; below
/// the cap SH's offer, and so admission, is today's.
#[test]
fn work_the_cap_holds_back_leaves_every_other_admission_as_if_absent() {
    let lightmap = DrainItem {
        rank: DrainRank::lightmap_block(DrainClass::Visible, 0, 0, 7),
        bytes: MAX_INSTALL_DECODED_BYTES_PER_DRAIN / 2,
    };
    let admitted_lightmap = |sh: &mut Option<&mut ShResidencyController>| {
        let mut drain = SharedDrain::default();
        let batch = sh
            .as_deref_mut()
            .map(|c| c.begin_drain(true, &mut drain).unwrap());
        drain.offer(lightmap);
        drain.admit().unwrap();
        if let (Some(c), Some(mut batch)) = (sh.as_deref_mut(), batch) {
            c.finish_drain(&mut batch, &drain).unwrap();
            c.apply_drain_outcome(ShDrainOutcome {
                placed: ids(&batch),
                ..ShDrainOutcome::default()
            })
            .unwrap();
        }
        drain.admission(StreamResource::LightmapBlock)
    };
    let alone = admitted_lightmap(&mut None);

    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[MAX_SH_IN_HAND_BYTES, 0]);
    place(&mut c, &[]);
    view(&mut c, &[0, 1], 1.0);
    ready_all(&mut c, &[0, MAX_INSTALL_DECODED_BYTES_PER_DRAIN]);
    assert_eq!(admitted_lightmap(&mut Some(&mut c)), alone);
    assert!(c.states[1].cap_held, "held back, uncharged");

    // Below the cap the offer is today's: the SH cluster ranks first and
    // the lightmap item past the budget is left behind, as before.
    let mut today = independent(1);
    view(&mut today, &[0], 0.0);
    ready_all(&mut today, &[MAX_INSTALL_DECODED_BYTES_PER_DRAIN]);
    let below = admitted_lightmap(&mut Some(&mut today));
    assert_eq!(below.admitted, 0);
    assert!(below.left_behind);
    assert_eq!(today.state(0), Some(ClusterResidencyState::Placed));
}

/// Camera-route playback's stream facts (the row's stream fields): clusters
/// in the stream wait and how long, in drains, the longest has waited; bytes
/// in hand; the largest landing's drains; and departures carried over.
#[test]
fn stream_facts_count_waits_in_drains_landings_and_carried_departures() {
    let cap = MAX_SH_IN_HAND_BYTES;
    let mut c = independent(3);
    assert_eq!(c.stream_facts(), ShStreamFacts::default());
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[cap, 0, 0]);
    place(&mut c, &[]);
    let facts = c.stream_facts();
    assert_eq!((facts.waiting_clusters, facts.longest_wait_drains), (1, 1));
    assert_eq!(facts.longest_mandatory_wait_drains, 1, "a visible target");
    assert_eq!(facts.in_hand_bytes, cap);

    // Two more drains out: the placed cluster's wait grows a drain each,
    // and a cluster the cap holds back starts its own.
    view(&mut c, &[0, 1], 1.0);
    ready_all(&mut c, &[cap, MIB, 0]);
    land(&mut c, &[]);
    assert!(c.states[1].cap_held);
    let facts = c.stream_facts();
    assert_eq!((facts.waiting_clusters, facts.longest_wait_drains), (2, 2));
    assert_eq!(
        (facts.largest_landed_bytes, facts.largest_landed_drains),
        (0, 0)
    );
    land(&mut c, &[]);
    assert_eq!(c.stream_facts().longest_wait_drains, 3);

    // It lands three drains after the one that placed it; the cluster the
    // cap still held back this drain has waited three.
    land(&mut c, &[0]);
    let facts = c.stream_facts();
    assert_eq!(
        (facts.largest_landed_bytes, facts.largest_landed_drains),
        (cap, 3)
    );
    assert_eq!((facts.waiting_clusters, facts.longest_wait_drains), (1, 3));
    assert_eq!(facts.in_hand_bytes, 0);
    assert_eq!(place(&mut c, &[1]), [1], "room returned");
    let facts = c.stream_facts();
    assert_eq!((facts.waiting_clusters, facts.longest_wait_drains), (0, 0));
    assert_eq!(
        (facts.largest_landed_bytes, facts.largest_landed_drains),
        (MIB, 0)
    );

    // A departure the renderer keeps is carried to the next drain.
    c.promote_composed_clusters();
    view(&mut c, &[1], 2.0);
    view(&mut c, &[1], 2.0 + HYSTERESIS_SECONDS + 0.1);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(batch.evictions, [0]);
    c.apply_drain_outcome(ShDrainOutcome::default()).unwrap();
    assert_eq!(c.stream_facts().carried_departures, 1);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(batch.evictions, [0], "requested again");
    c.apply_drain_outcome(ShDrainOutcome {
        evicted: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.stream_facts().carried_departures, 0);
}

/// The waiting clusters a hand-off carries count against the in-hand cap
/// beside the placed ones: the offer fits the room they leave, so riders
/// and offers together stay at or under the cap, and with a rider out the
/// stream is not empty, so a cluster over the cap is not offered alone.
#[test]
fn riders_and_offers_together_stay_within_the_in_hand_cap() {
    let cap = MAX_SH_IN_HAND_BYTES;
    let wait = |c: &mut ShResidencyController| {
        let batch = c.take_async_drain_batch().unwrap();
        assert_eq!(ids(&batch), [0]);
        c.apply_drain_outcome(ShDrainOutcome {
            waiting: batch.ready,
            ..ShDrainOutcome::default()
        })
        .unwrap();
        assert!(c.states[0].waiting);
    };

    let mut c = independent(3);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[cap - 2 * MIB, 0, 0]);
    wait(&mut c);
    view(&mut c, &[0, 1, 2], 1.0);
    ready_all(&mut c, &[0, MIB, 2 * MIB]);
    let mut drain = SharedDrain::default();
    let mut batch = c.begin_drain(true, &mut drain).unwrap();
    drain.admit().unwrap();
    c.finish_drain(&mut batch, &drain).unwrap();
    assert_eq!(ids(&batch), [0, 1], "the rider, then what fits beside it");
    assert_eq!(drain.admission(StreamResource::Sh).bytes, MIB);
    assert!(c.states[2].cap_held, "past the room the rider leaves");
    let handed: u64 = batch.ready.iter().map(|p| p.chunk.bytes.len() as u64).sum();
    assert!(c.in_hand_bytes() + handed <= cap);

    // Nothing placed, but a rider out: no cluster over the cap goes alone.
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[MIB, 0]);
    wait(&mut c);
    view(&mut c, &[0, 1], 1.0);
    ready_all(&mut c, &[0, cap + MIB]);
    assert_eq!(c.in_hand_bytes(), 0);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(ids(&batch), [0], "only the rider");
    assert!(c.states[1].cap_held);
}

/// A departure counts as carried until a drain confirms its eviction: one
/// the limit stopped part-way is in no later hand-off's departure order,
/// and still carried there.
#[test]
fn a_departure_stopped_part_way_stays_carried_until_evicted() {
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[4, 0]);
    place(&mut c, &[0]);
    c.promote_composed_clusters();
    view(&mut c, &[1], 1.0);
    view(&mut c, &[1], 1.0 + HYSTERESIS_SECONDS + 0.1);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(batch.evictions, [0]);
    c.apply_drain_outcome(ShDrainOutcome {
        evicting: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.stream_facts().carried_departures, 1);
    for _ in 0..2 {
        let batch = c.take_async_drain_batch().unwrap();
        assert!(batch.evictions.is_empty(), "requested of nobody");
        c.apply_drain_outcome(ShDrainOutcome::default()).unwrap();
        assert_eq!(c.stream_facts().carried_departures, 1, "still leaving");
    }
    c.take_async_drain_batch().unwrap();
    c.apply_drain_outcome(ShDrainOutcome {
        evicted: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.stream_facts().carried_departures, 0);
}

/// A target whose eviction is still finishing waits on the stream, as its
/// miss bucket says: the stream facts count it, and a mandatory one's wait
/// raises the waiting budget past the trigger. A departure leaving waits on
/// nothing.
#[test]
fn a_target_whose_eviction_is_finishing_waits_on_the_stream() {
    use super::waits::SH_WAIT_BUDGET_TRIGGER_DRAINS as TRIGGER;
    let mut c = independent(2);
    view(&mut c, &[0], 0.0);
    ready_all(&mut c, &[4, 0]);
    place(&mut c, &[0]);
    c.promote_composed_clusters();
    view(&mut c, &[1], 1.0);
    view(&mut c, &[1], 1.0 + HYSTERESIS_SECONDS + 0.1);
    let batch = c.take_async_drain_batch().unwrap();
    assert_eq!(batch.evictions, [0]);
    c.apply_drain_outcome(ShDrainOutcome {
        evicting: vec![0],
        ..ShDrainOutcome::default()
    })
    .unwrap();
    assert_eq!(c.stream_facts().waiting_clusters, 0, "a departure");

    // Drawn again part-way: mandatory, and waiting on its eviction.
    view(&mut c, &[0, 1], 4.0);
    let mut flags = Vec::new();
    for _ in 0..=TRIGGER + 1 {
        let batch = c.take_async_drain_batch().unwrap();
        flags.push(batch.mandatory_wait_past_trigger);
        c.apply_drain_outcome(ShDrainOutcome::default()).unwrap();
    }
    let facts = c.stream_facts();
    assert_eq!(facts.waiting_clusters, 1);
    assert_eq!(facts.longest_mandatory_wait_drains, TRIGGER + 2);
    let mut expected = vec![false; TRIGGER as usize + 1];
    expected.push(true);
    assert_eq!(flags, expected, "named once the wait passed the trigger");
}
