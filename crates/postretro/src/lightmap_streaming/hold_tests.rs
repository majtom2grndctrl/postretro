//! The level hold at the controller: what it withholds while the renderer's
//! pools hold still, and what the first batch after the hold carries
//! (streaming-frame-bounds--lightmap-pool AC 8, 11, 12, 15, 32, 33, 35).
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use log::Level;
use postretro_level_loader::{
    LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome, LightmapTarget,
};
use postretro_renderer::LightmapMissBuckets;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::*;
use crate::lightmap_streaming::test_fixtures::*;
use crate::streaming::drain_budget::{DrainClass, DrainItem, DrainRank};
use crate::streaming::request::StreamResource;

fn blocks_of(batch: &LightmapDrainBatch) -> Vec<u32> {
    let mut blocks: Vec<u32> = batch.ready.iter().map(|prepared| prepared.block).collect();
    blocks.sort_unstable();
    blocks
}

/// The batch carries no target and no pair: a held drain's next slice.
fn assert_empty(batch: &LightmapDrainBatch) {
    assert!(batch.target_reset.is_none(), "a reset reached a held level");
    assert!(batch.target_set.is_empty() && batch.target_remove.is_empty());
    assert!(batch.ready.is_empty() && batch.waiters.is_empty());
}

/// The renderer installs `installed` and hands `deferred` back, its outcome
/// reporting the level `held` or not.
fn outcome(
    batch: LightmapDrainBatch,
    installed: &[u32],
    deferred: &[u32],
    held: bool,
) -> LightmapDrainOutcome {
    LightmapDrainOutcome {
        installed: installed.to_vec(),
        deferred: batch
            .ready
            .into_iter()
            .filter(|prepared| deferred.contains(&prepared.block))
            .collect(),
        pool: headroom(8),
        held,
        ..LightmapDrainOutcome::default()
    }
}

/// Camera 0's mandatory pairs 0, 1 and 2 drain; the renderer installs 0 and
/// begins a hold, handing 1 and 2 back to wait it out.
fn held_rig() -> Rig {
    let mut rig = Rig::corridor(None);
    let batch = rig.portal(0, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.complete_all();
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(blocks_of(&batch), vec![0, 1, 2]);
    rig.controller
        .apply_outcome(outcome(batch, &[0], &[1, 2], true))
        .unwrap();
    assert!(rig.controller.level_held());
    rig
}

/// One held frame at `camera_cell`: its batch is empty, and the renderer
/// records a slice; `last` ends the hold.
fn slice(rig: &mut Rig, camera_cell: u32, drawn: &[u32], last: bool) {
    let batch = rig
        .portal(camera_cell, drawn)
        .expect("no outcome outstanding");
    assert_empty(&batch);
    rig.controller
        .apply_outcome(outcome(batch, &[], &[], !last))
        .unwrap();
}

// AC 11 (P4, P45): while held the controller parks one batch a frame, empty
// of targets and pairs, whatever demand does. Its delta nets against what it
// sent: a block removed and re-targeted within the hold sends nothing, so the
// resident block 0 is never freed, and the first batch after the hold
// carries only the waiters.
#[test]
fn a_held_level_gets_one_empty_batch_a_frame_and_a_netted_delta_after() {
    let mut rig = held_rig();
    let before = rig.controller.counters();
    // Camera 6 untargets 0 to 4; camera 1 re-targets them, changed.
    slice(&mut rig, 6, &[], false);
    assert_eq!(rig.controller.target(0), None);
    slice(&mut rig, 1, &[], false);
    slice(&mut rig, 0, &[], true);
    let counters = rig.controller.counters();
    assert_eq!(counters.drains - before.drains, 3, "one batch a frame");
    assert_eq!(counters.target_deltas, before.target_deltas);

    let batch = rig.portal(0, &[]).unwrap();
    assert!(batch.target_reset.is_none());
    assert!(
        batch.target_set.is_empty() && batch.target_remove.is_empty(),
        "every change netted back to what was sent: {batch:?}"
    );
    assert_eq!(rig.controller.phase(0), BlockPhase::Installed);
}

// AC 11 (P4): a change that stands at the hold's end goes whole in the first
// batch after it, sorted, beside the waiters.
#[test]
fn the_first_batch_after_a_hold_carries_the_delta_whole() {
    let mut rig = held_rig();
    slice(&mut rig, 1, &[], false);
    slice(&mut rig, 1, &[], true);
    let batch = rig.portal(1, &[]).unwrap();
    let wire = |block, class, lead_metres: u32| LightmapTarget {
        block,
        class,
        lead: lead_metres * M,
    };
    assert_eq!(
        batch.target_set,
        vec![
            wire(2, LightmapBlockClass::Mandatory, 0),
            wire(3, LightmapBlockClass::Mandatory, 10),
            wire(4, LightmapBlockClass::Band, 24),
        ]
    );
    assert!(batch.target_remove.is_empty());
    assert_eq!(batch.waiters, vec![1, 2]);
}

// AC 8 (P2), AC 35 (P17): a pair a held outcome hands back is never offered
// again. It rides the first batch after the hold uncharged: the shared drain
// never admits it, and its bytes are not the lightmap's admitted bytes.
#[test]
fn a_waiter_rides_the_first_batch_after_the_hold_uncharged() {
    let mut rig = held_rig();
    assert_eq!(rig.controller.counters().hold_deferrals, 2);
    assert_eq!(rig.controller.counters().deferrals, 0, "no pool deferral");
    slice(&mut rig, 0, &[], true);

    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.waiters, vec![1, 2]);
    assert_eq!(blocks_of(&batch), vec![1, 2]);
    let admission = rig.drain.admission(StreamResource::LightmapBlock);
    assert_eq!(
        (admission.admitted, admission.bytes),
        (0, 0),
        "{admission:?}"
    );
    assert_eq!(rig.controller.phase(1), BlockPhase::InDrain);
    rig.controller
        .apply_outcome(outcome(batch, &[1, 2], &[], false))
        .unwrap();
    assert_eq!(rig.controller.phase(2), BlockPhase::Installed);

    // A waiter offered or admitted is a broken contract.
    let mut rig = held_rig();
    slice(&mut rig, 0, &[], true);
    let error = rig.controller.build_batch([1]).unwrap_err();
    assert!(
        error.to_string().contains("waiter 1 was admitted"),
        "{error}"
    );
}

// AC 35 (P17): with no hold out, the hold changes no admission. During a
// hold the level's lightmap pairs are not offered, and every other item is
// admitted as it would be were they absent from the offer.
#[test]
fn a_hold_withholds_its_pairs_and_admits_every_other_item_as_without_them() {
    let sh: Vec<DrainItem> = (10..14)
        .map(|cluster| DrainItem {
            rank: DrainRank::sh(DrainClass::Visible, 0, cluster),
            bytes: 3 * MIB,
        })
        .collect();
    let admit = |rig: &mut Rig, offer_lightmap: bool| {
        rig.drain.begin();
        for &item in &sh {
            rig.drain.offer(item);
        }
        if offer_lightmap {
            rig.controller.offer_ready(&mut rig.drain).unwrap();
        }
        rig.drain.admit().unwrap();
        let keys: Vec<u32> = rig.drain.admitted_keys(StreamResource::Sh).collect();
        (keys, rig.drain.admission(StreamResource::LightmapBlock))
    };

    // Held, with block 3's fresh pair ready behind the hold.
    let mut rig = held_rig();
    slice(&mut rig, 1, &[], false);
    rig.complete_all();
    assert_eq!(rig.controller.phase(3), BlockPhase::Ready);
    let held = admit(&mut rig, true);
    assert_eq!(held.1.admitted, 0, "no lightmap item offered while held");
    assert!(!held.1.left_behind);
    let absent = admit(&mut rig, false);
    assert_eq!(held.0, absent.0, "SH admitted as if the pairs were absent");
}

// AC 15 (P35): a band pair is not offered while the level is held, and is
// offered in the first drain after the outcome that ends the hold, past the
// refusal headroom gate: it is charged and admitted like any fresh pair.
#[test]
fn a_band_pair_is_offered_only_after_the_hold() {
    let mut rig = held_rig();
    // Band reads go out against the outcome's headroom.
    slice(&mut rig, 0, &[], false);
    rig.complete_all();
    slice(&mut rig, 0, &[], false);
    rig.complete_all();
    let band_ready: Vec<u32> = [3, 4]
        .into_iter()
        .filter(|&block| rig.controller.phase(block) == BlockPhase::Ready)
        .collect();
    assert!(!band_ready.is_empty(), "no band pair ready behind the hold");
    slice(&mut rig, 0, &[], true);

    let batch = rig.portal(0, &[]).unwrap();
    let admitted: Vec<u32> = rig
        .drain
        .admitted_keys(StreamResource::LightmapBlock)
        .collect();
    for &block in &band_ready {
        assert!(admitted.contains(&block), "band pair {block} left behind");
        assert!(!batch.waiters.contains(&block), "a fresh pair is no waiter");
    }
    assert_eq!(batch.waiters, vec![1, 2]);
}

// AC 12 (P22): a failed held drain owes no target reset. The renderer's
// rollback leaves the hold at the slice it failed, and the next batch is
// held as before; demand changed meanwhile goes in the delta after the hold.
#[test]
fn a_failed_held_drain_owes_no_target_reset() {
    let mut rig = held_rig();
    let batch = rig.portal(1, &[]).unwrap();
    assert_empty(&batch);
    rig.controller.abort_drain();
    assert_eq!(rig.controller.counters().aborted_drains, 1);
    assert_eq!(
        rig.controller.phase(1),
        BlockPhase::Ready,
        "the waiter stays"
    );

    slice(&mut rig, 1, &[], true);
    let batch = rig.portal(1, &[]).unwrap();
    assert!(batch.target_reset.is_none(), "a held failure owes no reset");
    assert_eq!(batch.target_set.len(), 3, "the delta after the hold");
    assert_eq!(batch.waiters, vec![1, 2]);
}

// A deferred pair whose block left its targets while its batch was out is
// released, held outcome or not. Kept, a held one would ride the batch after
// the hold as an untargeted waiter, which the renderer turns away, and an
// unheld one would sit in hand, never offered.
#[test]
fn a_deferred_pair_whose_target_left_while_its_batch_was_out_is_released() {
    for held in [true, false] {
        let mut rig = Rig::corridor(None);
        let batch = rig.portal(0, &[]).unwrap();
        rig.install_all(&batch, headroom(8));
        rig.complete_all();
        let batch = rig.portal(0, &[]).unwrap();
        assert_eq!(blocks_of(&batch), vec![0, 1, 2]);
        // Camera 6 untargets 0 to 4 while the batch is out.
        assert!(rig.portal(6, &[]).is_none(), "the batch is outstanding");
        assert_eq!(rig.controller.target(2), None);
        let in_hand = rig.controller.in_hand_bytes();
        let before = rig.controller.counters();
        rig.controller
            .apply_outcome(outcome(batch, &[0], &[1, 2], held))
            .unwrap();
        for block in [1, 2] {
            assert_eq!(
                rig.controller.phase(block),
                BlockPhase::Absent,
                "held {held}: block {block} released"
            );
        }
        assert!(
            rig.controller.in_hand_bytes() < in_hand,
            "held {held}: their buffers released"
        );
        let counters = rig.controller.counters();
        assert_eq!(
            (
                counters.hold_deferrals,
                counters.deferrals,
                counters.departed_reads - before.departed_reads
            ),
            (0, 0, 2),
            "held {held}: released, not deferred"
        );
        if held {
            slice(&mut rig, 6, &[], true);
        }
        let batch = rig.portal(6, &[]).unwrap();
        assert!(
            batch.waiters.is_empty() && batch.ready.is_empty(),
            "held {held}: {batch:?}"
        );
    }
}

/// Camera 0's mandatory pairs are installed and block 3, a band block, rides
/// a batch the renderer has yet to answer.
fn band_batch_out() -> Rig {
    let mut rig = Rig::corridor(None);
    let batch = rig
        .portal(0, &[])
        .expect("no batch is outstanding at the start");
    rig.install_all(&batch, headroom(1));
    rig.complete_all();
    // The mandatory pairs install, then block 3 is read into the band room.
    for _ in 0..2 {
        let batch = rig
            .portal(0, &[])
            .expect("the last outcome was applied: no batch is outstanding");
        rig.install_all(&batch, headroom(1));
        rig.complete_all();
    }
    let batch = rig
        .portal(0, &[])
        .expect("the last outcome was applied: no batch is outstanding");
    assert_eq!(blocks_of(&batch), vec![3]);
    rig
}

// A refused band pair whose block left its targets while its batch was out
// is released, as a deferred one is. Filed, it would sit Refused and indexed
// with no target, counted refused for the rest of the level, since no
// retarget would take it out.
#[test]
fn a_refused_pair_whose_target_left_while_its_batch_was_out_is_released() {
    let mut rig = band_batch_out();
    // Camera 6 untargets 0 to 4 while the batch is out.
    assert!(rig.portal(6, &[]).is_none(), "the batch is outstanding");
    assert_eq!(rig.controller.target(3), None);
    let before = rig.controller.counters();
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            refused: vec![refusal(3)],
            pool: headroom(1),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    assert_eq!(rig.controller.phase(3), BlockPhase::Absent, "released");
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 1),
        "released, not refused"
    );
}

// A refused band pair whose block became mandatory while its batch was out
// is not filed Refused: the renderer turned away a band target that no
// longer stands. It counts as a deferral. The renderer dropped its payload,
// so it is read again; the next batch carries its new target, and the batch
// after the read offers the pair.
#[test]
fn a_refused_pair_promoted_out_of_the_band_while_its_batch_was_out_is_read_again() {
    let mut rig = band_batch_out();
    // Camera 1 makes block 3 mandatory while the batch is out.
    assert!(rig.portal(1, &[]).is_none(), "the batch is outstanding");
    let promoted = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(promoted.class, LightmapBlockClass::Mandatory);
    let before = rig.controller.counters();
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            refused: vec![refusal(3)],
            pool: headroom(1),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    assert_eq!(
        rig.controller.phase(3),
        BlockPhase::Absent,
        "to be read again"
    );
    assert_eq!(rig.controller.refused_blocks, 0, "no refusal filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (0, 1, 0),
        "a deferral, not a refusal"
    );

    let batch = rig
        .portal(1, &[])
        .expect("the outcome was applied: no batch is outstanding");
    assert!(
        batch.target_set.contains(&promoted),
        "the next batch carries the new target: {batch:?}"
    );
    assert!(rig.requested_blocks().contains(&3), "block 3 is read again");
    rig.install_all(&batch, headroom(1));
    rig.complete_all();
    let batch = rig
        .portal(1, &[])
        .expect("the outcome was applied: no batch is outstanding");
    assert!(
        blocks_of(&batch).contains(&3),
        "the pair is offered at its new target: {batch:?}"
    );
}

// A drawn band block reads visible while it holds a pair, though demand still
// names it band. Refused while its batch was out, it is no promotion: the
// hold ends with the pair, the target reverts to band, and the refusal is
// filed as any band refusal is, with no deferral counted.
#[test]
fn a_refused_band_pair_held_by_a_non_portal_frame_is_filed_refused() {
    let mut rig = band_batch_out();
    // A frame with no portal walk draws cell 3 while the batch is out.
    let path = VisibilityPath::NoPortalsFallback;
    assert!(
        rig.frame(0, path, &VisibleCells::Culled(vec![3])).is_none(),
        "the batch is outstanding"
    );
    let held = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(held.class, LightmapBlockClass::Visible, "held by its pair");
    let before = rig.controller.counters();
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            refused: vec![refusal(3)],
            pool: headroom(1),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    assert_eq!(rig.controller.phase(3), BlockPhase::Refused);
    assert_eq!(rig.controller.refused_blocks, 1, "the refusal is filed");
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.refusals - before.refusals,
            counters.deferrals - before.deferrals,
            counters.departed_reads - before.departed_reads
        ),
        (1, 0, 0),
        "a refusal, not a deferral"
    );

    // The pair is gone, so the next frame reverts the target to band and the
    // refusal stands.
    rig.frame(0, path, &VisibleCells::Culled(vec![3]));
    let target = rig.controller.target(3).expect("block 3 is targeted");
    assert_eq!(target.class, LightmapBlockClass::Band);
    assert_eq!(rig.controller.phase(3), BlockPhase::Refused);
}

// AC 8 (P2): a drawn pair that waits on a hold counts in the hold's bucket
// and no other: a waiter, and a fresh pair not offered while held.
#[test]
fn a_drawn_pair_behind_a_hold_counts_in_its_bucket() {
    let mut rig = held_rig();
    rig.controller.count_visible_misses();
    slice(&mut rig, 1, &[1], false);
    rig.complete_all();
    rig.controller.count_visible_misses();
    let counters = rig.controller.counters();
    assert_eq!(
        counters.last_frame_miss_buckets,
        LightmapMissBuckets {
            waiting_on_hold: 1,
            ..LightmapMissBuckets::default()
        },
        "the waiter"
    );

    rig.portal(1, &[1, 3]);
    rig.controller.count_visible_misses();
    let counters = rig.controller.counters();
    assert_eq!(
        counters.last_frame_miss_buckets,
        LightmapMissBuckets {
            waiting_on_hold: 2,
            ..LightmapMissBuckets::default()
        },
        "the waiter and block 3's pair, ready and not offered"
    );
    assert_eq!(counters.miss_buckets.deferred_by_pool, 0);
}

/// A hold of `frames` frames: the request drain's held outcome, then slices,
/// the last ending it.
fn hold_of(frames: u32) -> Rig {
    let mut rig = held_rig();
    for frame in 2..=frames {
        slice(&mut rig, 0, &[], frame == frames);
    }
    rig
}

// The hold ceiling is reported, not enforced: a hold that ends at it counts
// no overrun; one past it is counted and warned of once.
#[test]
fn a_hold_past_its_ceiling_is_counted_and_warned_of() {
    let capture = LogCapture::start();
    let rig = hold_of(HOLD_CEILING_FRAMES);
    let counters = rig.controller.counters();
    assert_eq!(counters.holds, 1);
    assert_eq!(counters.longest_hold_frames, HOLD_CEILING_FRAMES);
    assert_eq!(counters.held_drains, u64::from(HOLD_CEILING_FRAMES) - 1);
    assert_eq!(counters.holds_past_ceiling, 0);
    capture.assert_not_logged(Level::Warn, "past its");

    let rig = hold_of(HOLD_CEILING_FRAMES + 1);
    let counters = rig.controller.counters();
    assert_eq!(counters.longest_hold_frames, HOLD_CEILING_FRAMES + 1);
    assert_eq!(counters.holds_past_ceiling, 1);
    capture.assert_logged_once(
        Level::Warn,
        &format!(
            "A level hold lasted {} frames, past its {HOLD_CEILING_FRAMES}-frame ceiling: a \
             repack plan, its copy slices or a pool growth",
            HOLD_CEILING_FRAMES + 1
        ),
    );
}

// AC 32 (P14): during Settling a pair waiting on a hold keeps the settle
// unanswered until it installs.
#[test]
fn settling_waits_on_a_pair_behind_a_hold() {
    let mut rig = held_rig();
    let drawn = VisibleCells::Culled(vec![]);
    let batch = rig.settling_frame(0, PORTAL, &drawn).unwrap();
    rig.controller
        .apply_outcome(outcome(batch, &[], &[], false))
        .unwrap();
    assert_eq!(rig.controller.unsettled_blocks(), Some(2), "1 and 2 wait");

    let batch = rig.settling_frame(0, PORTAL, &drawn).unwrap();
    assert_eq!(batch.waiters, vec![1, 2]);
    rig.controller
        .apply_outcome(outcome(batch, &[1, 2], &[], false))
        .unwrap();
    rig.settling_frame(0, PORTAL, &drawn);
    assert_eq!(rig.controller.unsettled_blocks(), Some(0));
}

// AC 33 (P15, P47): the synchronous preload's followups drive a hold to its
// end, then send the pairs that waited, and leave nothing deferred.
#[test]
fn preload_followups_drive_the_hold_to_its_end() {
    let mut rig = Rig::corridor(None);
    rig.controller.update_camera_set(&rig.set, 0);
    let (batch, reads) = rig.controller.preload_batch(&[]).unwrap();
    assert_eq!(reads.pairs, 3);
    rig.controller
        .apply_outcome(outcome(batch, &[0], &[1, 2], true))
        .unwrap();

    let mut drains = 1;
    let mut installed = vec![0];
    let mut held_slices = 2;
    while let Some(batch) = rig.controller.preload_followup().unwrap() {
        drains += 1;
        assert!(drains < 16, "the preload's hold does not end");
        if held_slices > 0 {
            assert_empty(&batch);
            held_slices -= 1;
            rig.controller
                .apply_outcome(outcome(batch, &[], &[], held_slices > 0))
                .unwrap();
            continue;
        }
        assert_eq!(batch.waiters, vec![1, 2]);
        installed.extend(blocks_of(&batch));
        let blocks = blocks_of(&batch);
        rig.controller
            .apply_outcome(outcome(batch, &blocks, &[], false))
            .unwrap();
    }
    assert_eq!(drains, 4, "the request drain, two slices, the waiters");
    assert_eq!(installed, vec![0, 1, 2]);
    assert_eq!(rig.controller.counters().deferrals, 0);
    assert!(!rig.controller.level_held());
}
