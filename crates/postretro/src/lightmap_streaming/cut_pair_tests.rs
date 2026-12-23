//! Pairs the renderer's frame budget cut, at the controller: never offered or charged again, carried oldest cut first, waiters under a hold, released when their block leaves (streaming-frame-bounds--lightmap-and-probes AC 18, 19, 23, 25; P11, P25, P39, P43).
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency, Streaming frame bounds)

use log::Level;
use postretro_level_loader::{
    LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome, LightmapTarget,
};
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::lightmap_streaming::test_fixtures::*;
use crate::streaming::load::LoadRank;
use crate::streaming::request::StreamResource;

fn blocks_of(batch: &LightmapDrainBatch) -> Vec<u32> {
    let mut blocks: Vec<u32> = batch.ready.iter().map(|prepared| prepared.block).collect();
    blocks.sort_unstable();
    blocks
}

/// The renderer's verdicts on `batch`: `installed` placed and landed, `cut`
/// and `deferred` owned back (a cut pair is deferred too), `band_cut`
/// released.
struct Verdict<'a> {
    installed: &'a [u32],
    deferred: &'a [u32],
    cut: &'a [u32],
    band_cut: &'a [u32],
    held: bool,
}

impl Verdict<'_> {
    const NONE: Verdict<'static> = Verdict {
        installed: &[],
        deferred: &[],
        cut: &[],
        band_cut: &[],
        held: false,
    };

    fn outcome(&self, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        let target_units_applied = batch.target_units();
        LightmapDrainOutcome {
            installed: self.installed.to_vec(),
            deferred: batch
                .ready
                .into_iter()
                .filter(|prepared| {
                    self.deferred.contains(&prepared.block) || self.cut.contains(&prepared.block)
                })
                .collect(),
            cut: self.cut.to_vec(),
            band_cut: self.band_cut.to_vec(),
            pool: headroom(8),
            held: self.held,
            target_units_applied,
            ..LightmapDrainOutcome::default()
        }
    }
}

/// Camera 0's mandatory pairs 0, 1 and 2 ready and in the drain's batch.
fn three_ready() -> (Rig, LightmapDrainBatch) {
    let mut rig = Rig::corridor(None);
    let batch = rig.portal(0, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.complete_all();
    let batch = rig.portal(0, &[1]).unwrap();
    assert_eq!(blocks_of(&batch), vec![0, 1, 2]);
    (rig, batch)
}

/// [`three_ready`], the renderer placing 0 and its budget cutting 2, then 1.
fn two_cut() -> Rig {
    let (mut rig, batch) = three_ready();
    let verdict = Verdict {
        installed: &[0],
        cut: &[2, 1],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    rig
}

// AC 18 (P11): a cut pair comes back owned and is neither offered nor
// charged again: it rides the next batch uncharged, the shared drain never
// seeing it, and is not a pool deferral.
#[test]
fn a_cut_pair_is_not_offered_or_charged_again_and_rides_uncharged() {
    let mut rig = two_cut();
    let counters = rig.controller.counters();
    assert_eq!((counters.cut_pairs, counters.deferrals), (2, 0));
    assert_eq!(rig.controller.phase(1), BlockPhase::Ready);
    let permits = rig.controller.permits_in_use();

    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(
        batch.cut,
        vec![2, 1],
        "oldest cut first, in the cut's order"
    );
    assert_eq!(blocks_of(&batch), vec![1, 2]);
    let admission = rig
        .drain
        .share(LoadRank::Running)
        .admission(StreamResource::LightmapBlock);
    assert_eq!(
        (admission.admitted, admission.bytes),
        (0, 0),
        "{admission:?}"
    );
    assert_eq!(rig.controller.permits_in_use(), permits, "permits kept");

    let verdict = Verdict {
        installed: &[1, 2],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    assert_eq!(rig.controller.phase(2), BlockPhase::Installed);
    let counters = rig.controller.counters();
    assert_eq!(counters.longest_cut_wait_frames, 1);
    let batch = rig.portal(0, &[]).unwrap();
    assert!(batch.cut.is_empty(), "the queue emptied as they placed");
}

// AC 18, AC 23 (P11, P39): cut pairs ride oldest cut first; one cut again
// keeps its place ahead of a pair cut after it.
#[test]
fn cut_pairs_ride_oldest_cut_first_and_keep_their_place_when_cut_again() {
    let mut rig = two_cut();
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.cut, vec![2, 1]);
    // 2 places; 1 is cut again.
    let verdict = Verdict {
        installed: &[2],
        cut: &[1],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    assert_eq!(rig.controller.counters().cut_again, 1);

    // Camera 1's block 3 arrives as a new pair and is cut behind 1.
    rig.complete_all();
    let batch = rig.portal(1, &[]).unwrap();
    assert_eq!(batch.cut, vec![1]);
    assert!(blocks_of(&batch).contains(&3), "{batch:?}");
    let verdict = Verdict {
        cut: &[1, 3],
        deferred: &[],
        ..Verdict::NONE
    };
    let fresh: Vec<u32> = blocks_of(&batch)
        .into_iter()
        .filter(|&block| block != 1 && block != 3)
        .collect();
    let verdict = Verdict {
        installed: &fresh,
        ..verdict
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    let batch = rig.portal(1, &[]).unwrap();
    assert_eq!(batch.cut, vec![1, 3], "1 kept its place");
}

// AC 18 (P11): a cut pair counts in the frame-budget bucket alone until it
// places; placed, it waits on the stream.
#[test]
fn a_cut_pair_counts_in_the_frame_budget_bucket_alone_until_placed_then_stream_wait() {
    let (mut rig, batch) = three_ready();
    let verdict = Verdict {
        installed: &[0, 2],
        cut: &[1],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    rig.controller.count_visible_misses();
    let buckets = rig.controller.counters().last_frame_miss_buckets;
    assert_eq!(
        (buckets.cut_by_frame_budget, buckets.total()),
        (1, 1),
        "{buckets:?}"
    );

    let batch = rig.portal(0, &[1]).unwrap();
    assert_eq!(batch.cut, vec![1]);
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: rig.controller.units_sent(),
            placed: vec![1],
            pool: headroom(8),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    rig.controller.count_visible_misses();
    let buckets = rig.controller.counters().last_frame_miss_buckets;
    assert_eq!(
        (buckets.waiting_on_stream, buckets.total()),
        (1, 1),
        "{buckets:?}"
    );
}

// AC 18 (P11): a cut pair the renderer hands back deferred for another
// cause, the pool, is no longer cut: offered and charged again.
#[test]
fn a_cut_pair_deferred_for_another_cause_is_offered_and_charged_again() {
    let mut rig = two_cut();
    let batch = rig.portal(0, &[]).unwrap();
    let verdict = Verdict {
        installed: &[2],
        deferred: &[1],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    assert_eq!(rig.controller.counters().deferrals, 1);
    let batch = rig.portal(0, &[]).unwrap();
    assert!(batch.cut.is_empty());
    let admission = rig
        .drain
        .share(LoadRank::Running)
        .admission(StreamResource::LightmapBlock);
    assert_eq!(admission.admitted, 1, "offered and admitted: {admission:?}");
    assert_eq!(blocks_of(&batch), vec![1]);
}

// AC 18 (P11): a band pair the budget cuts is released, its permit and
// charge returned, and read again.
#[test]
fn a_band_pair_the_budget_cuts_is_released_with_its_permit_and_charge() {
    let mut rig = Rig::corridor(None);
    // Camera 1 targets block 4 as band.
    let mut band = None;
    for _ in 0..8 {
        let batch = rig.portal(1, &[]).unwrap();
        if batch.ready.iter().any(|prepared| prepared.block == 4) {
            band = Some(batch);
            break;
        }
        rig.install_all(&batch, headroom(8));
        rig.complete_all();
    }
    let batch = band.expect("band block 4's pair drains");
    assert_eq!(
        rig.controller.target(4).map(|target| target.class),
        Some(postretro_level_loader::LightmapBlockClass::Band)
    );
    let permits = rig.controller.permits_in_use();
    let rest: Vec<u32> = blocks_of(&batch)
        .into_iter()
        .filter(|&block| block != 4)
        .collect();
    let verdict = Verdict {
        installed: &rest,
        band_cut: &[4],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    assert_eq!(rig.controller.phase(4), BlockPhase::Absent);
    assert_eq!(rig.controller.counters().band_cuts, 1);
    assert!(
        rig.controller.permits_in_use() < permits,
        "its permit returned"
    );
    rig.portal(1, &[]).unwrap();
    assert!(rig.requested_blocks().contains(&4), "read again");
}

// AC 19 (P25, P38): a pair cut before a hold becomes a waiter when the hold
// begins, and rides the first batch after it uncharged.
#[test]
fn a_pair_cut_before_a_hold_rides_the_first_batch_after_it_as_a_waiter() {
    let mut rig = two_cut();
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.cut, vec![2, 1]);
    // The drain carrying them starts a hold: 2 is cut again, 1 deferred by
    // the chain; both wait the hold out.
    let verdict = Verdict {
        deferred: &[1],
        cut: &[2],
        held: true,
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    assert!(rig.controller.level_held());
    rig.controller.count_visible_misses();
    let counters = rig.controller.counters();
    assert_eq!(counters.cut_to_waiter, 2);
    let held = rig.portal(0, &[1]).unwrap();
    assert!(held.ready.is_empty() && held.cut.is_empty());
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: rig.controller.units_sent(),
            pool: headroom(8),
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    rig.controller.count_visible_misses();
    let buckets = rig.controller.counters().last_frame_miss_buckets;
    assert_eq!(buckets.waiting_on_hold, 1, "{buckets:?}");
    assert_eq!(buckets.cut_by_frame_budget, 0);

    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.waiters, vec![1, 2]);
    assert!(batch.cut.is_empty(), "waiters, not cut pairs");
}

// AC 25 (P43): a cut pair whose block leaves demand is released once, and
// leaves the queue.
#[test]
fn a_cut_pair_whose_block_leaves_is_released_once() {
    let mut rig = two_cut();
    let departed = rig.controller.counters().departed_reads;
    // Camera 6 untargets 0 to 4.
    let batch = rig.portal(6, &[]).unwrap();
    assert!(batch.cut.is_empty(), "{batch:?}");
    assert_eq!(rig.controller.phase(1), BlockPhase::Absent);
    assert_eq!(rig.controller.phase(2), BlockPhase::Absent);
    // The two cut pairs among the ready pairs released.
    assert!(rig.controller.counters().departed_reads >= departed + 2);
    rig.controller
        .apply_outcome(Verdict::NONE.outcome(batch))
        .unwrap();
    let batch = rig.portal(0, &[]).unwrap();
    assert!(batch.cut.is_empty(), "released once, gone from the queue");
}

// The contract: an outcome may cut only a pair it hands back deferred, and
// never a waiter.
#[test]
fn an_outcome_cutting_a_waiter_or_naming_an_uncarried_cut_is_refused() {
    let (mut rig, _) = three_ready();
    let error = rig
        .controller
        .apply_outcome(LightmapDrainOutcome {
            target_units_applied: rig.controller.units_sent(),
            installed: vec![0, 1, 2],
            cut: vec![1],
            pool: headroom(8),
            ..LightmapDrainOutcome::default()
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("did not come back deferred"),
        "{error}"
    );

    // A hold's waiters, cut by the drain after it.
    let mut rig = two_cut();
    let batch = rig.portal(0, &[]).unwrap();
    let verdict = Verdict {
        deferred: &[1, 2],
        held: true,
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    let held = rig.portal(0, &[]).unwrap();
    rig.controller
        .apply_outcome(Verdict::NONE.outcome(held))
        .unwrap();
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.waiters, vec![1, 2]);
    let verdict = Verdict {
        installed: &[2],
        cut: &[1],
        ..Verdict::NONE
    };
    let error = rig
        .controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap_err();
    assert!(error.to_string().contains("waiter 1 was cut"), "{error}");
}

// AC 23 (P39): a frame-budget wait past the ceiling is logged once and
// counted, while the pair still waits.
#[test]
fn a_frame_budget_wait_past_the_ceiling_is_logged_and_counted() {
    let capture = LogCapture::start();
    let mut rig = two_cut();
    for _ in 0..=HOLD_CEILING_FRAMES + 2 {
        let batch = rig.portal(0, &[]).unwrap();
        assert_eq!(batch.cut, vec![2, 1]);
        let verdict = Verdict {
            cut: &[2, 1],
            ..Verdict::NONE
        };
        rig.controller
            .apply_outcome(verdict.outcome(batch))
            .unwrap();
    }
    let counters = rig.controller.counters();
    assert_eq!(counters.cut_waits_past_ceiling, 2, "each wait once");
    capture.assert_logged_once(
        Level::Warn,
        "block 1's pair, cut by the renderer's drain budget",
    );
    capture.assert_logged_once(
        Level::Warn,
        "block 2's pair, cut by the renderer's drain budget",
    );
}

/// [`two_cut`], then `drains` more batches that cut both pairs again: each
/// pair's wait is then `drains`.
fn cut_for(drains: u32) -> Rig {
    let mut rig = two_cut();
    for _ in 0..drains {
        let batch = rig.portal(0, &[]).unwrap();
        assert_eq!(batch.cut, vec![2, 1]);
        let verdict = Verdict {
            cut: &[2, 1],
            ..Verdict::NONE
        };
        rig.controller
            .apply_outcome(verdict.outcome(batch))
            .unwrap();
    }
    assert_eq!(rig.controller.counters().cut_waits_past_ceiling, 0);
    rig
}

// AC 23 (P39): a wait that passes the ceiling on the outcome that places
// its pair is logged and counted once: the queue's walk never sees it.
#[test]
fn a_frame_budget_wait_placed_as_it_passes_the_ceiling_is_logged_and_counted() {
    let capture = LogCapture::start();
    let mut rig = cut_for(HOLD_CEILING_FRAMES);
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.cut, vec![2, 1]);
    let verdict = Verdict {
        installed: &[1, 2],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    let counters = rig.controller.counters();
    assert_eq!(counters.longest_cut_wait_frames, HOLD_CEILING_FRAMES + 1);
    assert_eq!(counters.cut_waits_past_ceiling, 2, "each wait once");
    for block in [1, 2] {
        capture.assert_logged_once(
            Level::Warn,
            &format!("block {block}'s pair, cut by the renderer's drain budget"),
        );
    }
}

// AC 23 (P39): likewise a wait that passes the ceiling on the held outcome
// that turns its pair into a hold waiter.
#[test]
fn a_frame_budget_wait_made_a_waiter_as_it_passes_the_ceiling_is_logged_and_counted() {
    let capture = LogCapture::start();
    let mut rig = cut_for(HOLD_CEILING_FRAMES);
    let batch = rig.portal(0, &[]).unwrap();
    assert_eq!(batch.cut, vec![2, 1]);
    let verdict = Verdict {
        deferred: &[1, 2],
        held: true,
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    let counters = rig.controller.counters();
    assert_eq!(counters.cut_to_waiter, 2);
    assert_eq!(counters.cut_waits_past_ceiling, 2, "each wait once");
    for block in [1, 2] {
        capture.assert_logged_once(
            Level::Warn,
            &format!("block {block}'s pair, cut by the renderer's drain budget"),
        );
    }
}

// AC 18 (P11): a pair the budget cuts after a retarget demoted its block to
// the band while the batch was out is no cut pair: it does not join the
// cut queue, and is a deferral, offered and charged again.
#[test]
fn a_pair_cut_after_its_block_dropped_to_the_band_is_offered_and_charged_again() {
    let mut rig = Rig::corridor(None);
    for _ in 0..3 {
        let batch = rig.portal(0, &[]).unwrap();
        rig.install_all(&batch, headroom(1));
        rig.complete_all();
    }
    // A portal frame draws cell 3: band block 3's pair rides at visible.
    let batch = rig.portal(0, &[3]).unwrap();
    assert_eq!(blocks_of(&batch), vec![3]);
    let class = |rig: &Rig| rig.controller.target(3).map(|target| target.class);
    assert_eq!(class(&rig), Some(LightmapBlockClass::Visible));
    // Undrawn while the batch is out, block 3 drops back to the band.
    assert!(rig.portal(0, &[]).is_none(), "the batch is outstanding");
    assert_eq!(class(&rig), Some(LightmapBlockClass::Band));
    let before = rig.controller.counters();
    let verdict = Verdict {
        cut: &[3],
        ..Verdict::NONE
    };
    rig.controller
        .apply_outcome(verdict.outcome(batch))
        .unwrap();
    let counters = rig.controller.counters();
    assert_eq!(
        (
            counters.cut_pairs - before.cut_pairs,
            counters.deferrals - before.deferrals
        ),
        (0, 1),
        "a deferral, not a cut pair"
    );
    assert_eq!(rig.controller.phase(3), BlockPhase::Ready);

    let batch = rig.portal(0, &[]).unwrap();
    assert!(batch.cut.is_empty(), "{batch:?}");
    let admission = rig
        .drain
        .share(LoadRank::Running)
        .admission(StreamResource::LightmapBlock);
    assert_eq!(admission.admitted, 1, "offered and admitted: {admission:?}");
    assert_eq!(blocks_of(&batch), vec![3]);
}

// The contract: an outcome may cut only a pair whose block was sent
// mandatory or visible, never one sent band or with no target sent.
#[test]
fn an_outcome_cutting_a_pair_not_sent_mandatory_or_visible_is_refused() {
    type Sent = fn(Option<LightmapTarget>) -> Option<LightmapTarget>;
    let band: Sent = |sent| {
        sent.map(|target| LightmapTarget {
            class: LightmapBlockClass::Band,
            ..target
        })
    };
    let none: Sent = |_| None;
    for sent in [band, none] {
        let (mut rig, batch) = three_ready();
        let slot = &mut rig.controller.slots[1];
        slot.sent = sent(slot.sent);
        let verdict = Verdict {
            installed: &[0, 2],
            cut: &[1],
            ..Verdict::NONE
        };
        let error = rig
            .controller
            .apply_outcome(verdict.outcome(batch))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("cut pair 1 was not sent mandatory or visible"),
            "{error}"
        );
    }
}

// AC 17 (P10): a play batch never carries more pairs than the permit cap:
// cut pairs hold their permits, so they and the new pairs share it.
#[test]
fn a_play_batch_never_carries_more_pairs_than_the_permit_cap() {
    let mut rig = two_cut();
    for _ in 0..6 {
        rig.complete_all();
        let batch = rig.portal(1, &[]).unwrap();
        assert!(batch.ready.len() <= MAX_LIGHTMAP_PERMITS);
        assert!(rig.controller.permits_in_use() <= MAX_LIGHTMAP_PERMITS);
        rig.install_all(&batch, headroom(8));
    }
}

// AC 23 (P39), through the renderer's pool model with its stream landing
// each batch a drain late: on a clock that is always spent, a pair cut with
// n cut pairs ahead of it places within n + 1 drains, while the budget cuts
// new pairs after it every drain. The scenario has no hold and no stream-full
// wait, which P39's bound leaves out (plan.md, Task 10's readings).
#[test]
fn on_a_spent_clock_a_cut_pair_places_within_a_drain_for_each_cut_pair_ahead() {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
    use postretro_render_cpu::lightmap_pool::{LIGHTMAP_BUDGET_STEPS, LightmapBudgetStep};

    const PAIRS: u32 = 24;
    let blocks = (0..PAIRS)
        .map(|block| BlockSpec::standard(block, 0, 64, true))
        .collect();
    let rows: Vec<(u32, u32, u32)> = vec![(0, 0, 0)];
    let mut rig = Rig::new(blocks, residency_set(1, &rows, 32), None);
    let mut model = pool_model(&rig.source);
    model.budget_drains(BudgetLimits {
        time: Duration::ZERO,
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    });
    let mut renderer = LateLandings::new(model);
    // Per pair: the drain it was first cut in, and the cut pairs ahead of it.
    let mut cut_at = BTreeMap::<u32, (u32, usize)>::new();
    let mut placed_at = BTreeMap::<u32, u32>::new();
    for drain in 0..80 {
        let batch = rig.portal(0, &[0]).expect("no outcome outstanding");
        let outcome = renderer.drain(batch, 1);
        assert!(!outcome.held, "drain {drain}: no hold");
        for (ahead, &block) in outcome.cut.iter().enumerate() {
            cut_at.entry(block).or_insert((drain, ahead));
        }
        for &block in &outcome.placed {
            placed_at.entry(block).or_insert(drain);
        }
        rig.controller.apply_outcome(outcome).unwrap();
        rig.complete_all();
        if placed_at.len() == PAIRS as usize {
            break;
        }
    }
    assert_eq!(placed_at.len(), PAIRS as usize, "every pair placed");
    assert!(cut_at.len() > 4, "the clock cut pairs: {cut_at:?}");
    for (&block, &(cut, ahead)) in &cut_at {
        let placed = placed_at[&block];
        assert!(
            placed - cut <= ahead as u32 + 1,
            "pair {block}: cut at {cut} with {ahead} ahead, placed at {placed}"
        );
    }
}

// AC 28 (P13): a settling drain's batch, and each of capture's synchronous
// preload batches, carry `settling`, which lifts the renderer's time budget
// and its ceilings; a play drain's does not.
#[test]
fn settling_and_preload_batches_lift_the_renderers_budget() {
    let mut rig = Rig::corridor(None);
    let (batch, _) = rig.controller.preload_batch(&[]).unwrap();
    assert!(batch.settling, "the preload's batch");
    let mut rig = Rig::corridor(None);
    let batch = rig.settling_portal(0, &[]).unwrap();
    assert!(batch.settling, "a settling drain's batch");
    rig.install_all(&batch, headroom(8));
    let batch = rig.portal(0, &[]).unwrap();
    assert!(!batch.settling, "a play drain's batch");
}
