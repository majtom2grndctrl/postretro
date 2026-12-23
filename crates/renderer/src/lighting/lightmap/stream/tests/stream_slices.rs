// GPU proofs of a held level's slices on the stream thread: repack copies and growth layers land in order, the hold lasts to the last, and a reset drops a growth's.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Streaming frame bounds)

use super::super::growth::GenerationEvent;
use super::growth_spread::{ask_for_growth, full_pool, ledger_events};
use super::stream_landing::hold_thread;
use super::*;
use crate::render::stream_thread::without_waiting;
use crate::render::uploads::stream_landing::LandingPolicy;
use crate::render::uploads::work_counters::{self, StreamWork};

/// The fragmented pool, its repack bound to one copy a drain, and block 2's
/// pair waiting for it.
fn repack_batch(stream: &mut Stream) -> LightmapDrainBatch {
    fragmented_single_layer(stream);
    stream.state.model.set_repack_copies_per_drain(1);
    stream.delta(vec![mandatory(2)], vec![0], stream.pairs(&[2]))
}

/// The lightmap pool's repack copies landed, as the drain counters read them.
fn repack_copies(stream: &Stream) -> u64 {
    stream.state.counters().repack_copy_commands.lightmap
}

// AC 3 (P4), AC 7 (P8), AC 1's slice half: each slice lands in the drain
// after it is asked for, with the entry it repoints; after each, the GPU table
// is the one its drain planned and every resident block samples its own
// texels. The frame thread stages and records nothing, and a slice's copies
// count in the drain that lands them. The hold ends in the
// drain that lands the last slice, and the waiter's pair lands after it.
#[test]
fn repack_slices_land_in_order_and_the_hold_ends_at_the_last_landing() {
    let Some(mut stream) = Stream::new(
        "repack_slices_land_in_order_and_the_hold_ends_at_the_last_landing",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let thread = hold_thread(&mut stream);
    let batch = repack_batch(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    let _ = work_counters::take();
    let copies = repack_copies(&stream);
    let asked = stream.drain(batch);
    assert_eq!(repack_copies(&stream), copies, "asked for, not landed");
    assert!(asked.held && asked.pool.lightmap.repacked);
    assert!(
        asked.evicted == [0],
        "an eviction of a landed pair is heard at once"
    );
    let mut planned = VecDeque::from([TableView::of(&stream.state)]);
    let mut slices = 1;
    let mut landings = 0;
    loop {
        thread.wait_idle();
        let outcome = stream.drain(stream.empty());
        landings += 1;
        assert_eq!(repack_copies(&stream), copies + landings, "one a landing");
        let landed = planned.pop_front().expect("a slice landed");
        assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &landed);
        if !stream.state.model().plan().pools.lightmap.copies.is_empty() {
            assert!(outcome.held);
            planned.push_back(TableView::of(&stream.state));
            slices += 1;
        }
        assert_eq!(
            outcome.held,
            !planned.is_empty(),
            "held to the last landing"
        );
        if !outcome.held {
            break;
        }
    }
    assert!(slices > 1, "a repack of one slice spreads nothing");
    assert_eq!(landings, slices);
    assert_eq!(work_counters::take(), StreamWork::default());

    assert_eq!(stream.drain(stream.waiters(&[2])).placed, vec![2]);
    thread.wait_idle();
    assert_eq!(stream.drain(stream.empty()).installed, vec![2]);
    stream.assert_samples_own_texels();
}

// P4: a pair whose batch is still out when a later slice moves its block
// lands its texels before that copy reads them.
#[test]
fn a_pair_still_out_when_a_slice_moves_it_lands_before_the_copy() {
    let Some(mut stream) = Stream::new(
        "a_pair_still_out_when_a_slice_moves_it_lands_before_the_copy",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let thread = hold_thread(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    let park = thread.park();
    let targets = vec![mandatory(0), mandatory(1), band(3, 3)];
    stream.drain(stream.reset(targets, stream.pairs(&[0, 1, 3])));
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], stream.pairs(&[2])));
    assert!(
        outcome.pool.lightmap.repacked,
        "the repack moves pairs still out"
    );
    let moved = stream.state.model().plan().pools.lightmap.copies.len();
    assert!(moved > 0);
    drop(park);
    let mut installed = Vec::new();
    while stream.state.stream_out() {
        thread.wait_idle();
        installed.extend(stream.drain(stream.empty()).installed);
    }
    assert!(installed.starts_with(&[0, 1, 3]));
    stream.assert_samples_own_texels();
}

// AC 27 (P30): with every slice's batch ready at one drain, each drain lands
// one: the copy bound holds where the GPU runs them, not only where they are
// asked for.
#[test]
fn slices_ready_together_land_one_a_drain() {
    let Some(mut stream) = Stream::new("slices_ready_together_land_one_a_drain", &FRAGMENTED, 1)
    else {
        return;
    };
    let thread = hold_thread(&mut stream);
    let batch = repack_batch(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    let park = thread.park();
    stream.drain(batch);
    while stream.state.model().repack_spreading() {
        stream.drain(stream.empty());
    }
    drop(park);
    let mut landings = 0;
    loop {
        thread.wait_idle();
        let before = stream.state.landed_batches();
        let outcome = stream.drain(stream.empty());
        landings += 1;
        assert_eq!(stream.state.landed_batches(), before + 1);
        assert_eq!(outcome.held, stream.state.stream_out());
        if !outcome.held {
            break;
        }
    }
    assert!(landings > 1, "one slice leaves nothing to queue");
    stream.assert_samples_own_texels();
}

// AC 6 (P7): a new controller's from-empty reset with two of an old repack's
// slices out. They land first, then the new pairs over the rects they moved
// blocks into; after each landing every entry, old or new, samples its own
// texels. The new controller's level is never held for them.
#[test]
fn a_reset_with_repack_slices_out_lands_them_first_and_is_not_held_for_them() {
    let Some(mut stream) = Stream::new(
        "a_reset_with_repack_slices_out_lands_them_first_and_is_not_held_for_them",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    let thread = hold_thread(&mut stream);
    let batch = repack_batch(&mut stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    stream.state.model.set_reset_clears_ceiling(1);
    let mut views = PlannedViews::new(&stream);
    let park = thread.park();
    assert!(views.drain(&mut stream, batch).pool.lightmap.repacked);
    let batch = stream.empty();
    assert!(views.drain(&mut stream, batch).held);
    assert_eq!(views.out.len(), 2, "two slices are out");

    stream.generation += 1;
    let batch = stream.reset(vec![mandatory(1), mandatory(2)], stream.pairs(&[1, 2]));
    let outcome = views.drain(&mut stream, batch);
    assert_eq!(outcome.placed, vec![1, 2]);
    assert!(!outcome.held && outcome.evicted.is_empty());
    assert_eq!(views.out.len(), 3, "the old slices are still out");
    drop(park);
    let mut installed = Vec::new();
    while stream.state.stream_out() || stream.state.model().reset_spreading() {
        thread.wait_idle();
        let batch = stream.empty();
        let outcome = views.drain(&mut stream, batch);
        assert!(!outcome.held, "an old slice holds no new level");
        assert!(outcome.evicted.is_empty());
        installed.extend(outcome.installed);
    }
    assert_eq!(installed, vec![1, 2]);
    stream.assert_samples_own_texels();
}

// AC 8 (P20), AC 1's growth half: the drain that asks for the last live
// layer's copy leaves the old generation bound; the one that lands it swaps,
// reports the growth and ends the hold. No layer copy records on the frame
// thread.
#[test]
fn a_growth_goes_live_in_the_drain_that_lands_its_last_layer() {
    let test = "a_growth_goes_live_in_the_drain_that_lands_its_last_layer";
    let Some(mut stream) = full_pool(test, 4) else {
        return;
    };
    let thread = hold_thread_after_setup(&mut stream);
    ask_for_growth(&mut stream, 4);
    let growth = stream.state.model().growing(PoolKind::Lightmap).unwrap();
    let mut last_asked = false;
    for _ in 0..64 {
        stream.state.settle_plan();
        thread.wait_idle();
        let _ = work_counters::take();
        let outcome = stream.drain(stream.empty());
        assert_eq!(work_counters::take(), StreamWork::default());
        let bound = stream.state.irradiance().size().depth_or_array_layers;
        if last_asked {
            assert!(outcome.pool.lightmap.grew && !outcome.held);
            assert_eq!(bound, growth.to_layers + 1);
            assert_eq!(stream.state.counters().growths.lightmap, 1);
            stream.assert_samples_own_texels();
            return;
        }
        assert!(outcome.held && !outcome.pool.lightmap.grew);
        assert_eq!(bound, 5, "the old generation stays bound");
        let slice = stream.state.model().plan().pools.lightmap.growth_slice;
        last_asked = slice.is_some_and(|slice| slice.swap);
    }
    panic!("the growth never finished");
}

// AC 13 (P24), AC 6 (P7): a from-empty reset with a growth's copies out
// submits none of them, and none counts. The upload thread drops its
// generation with the stream thread still parked, the pool keeps its layers,
// and every old and new entry is on its own texels.
#[test]
fn a_reset_submits_none_of_a_dropped_growths_copies() {
    let test = "a_reset_submits_none_of_a_dropped_growths_copies";
    let Some(mut stream) = full_pool(test, 4) else {
        return;
    };
    let thread = hold_thread_after_setup(&mut stream);
    ask_for_growth(&mut stream, 4);
    let park = loop {
        stream.state.settle_plan();
        thread.wait_idle();
        let park = thread.park();
        stream.drain(stream.empty());
        if stream
            .state
            .model()
            .plan()
            .pools
            .lightmap
            .growth_slice
            .is_some()
        {
            break park;
        }
        drop(park);
    };
    assert!(stream.state.stream_out());
    let copies = stream.state.landed_copies();
    let layers = stream.state.counters().growth_layers_copied.lightmap;
    stream.generation += 1;
    let outcome =
        stream.drain(stream.reset(vec![mandatory(5), mandatory(6)], stream.pairs(&[5, 6])));
    assert!(stream.state.model().plan().pools.lightmap.growth_dropped);
    assert!(!outcome.held && outcome.pool.lightmap.layers == 4);
    assert_eq!(stream.state.landed_copies(), copies);
    let (events, waited) = without_waiting(park, || {
        stream.state.settle_plan();
        ledger_events(&stream)
    });
    assert!(!waited, "the drop waits on nothing of the stream's");
    let created = GenerationEvent::Created {
        on_upload_thread: true,
    };
    let dropped = GenerationEvent::Dropped {
        on_upload_thread: true,
    };
    assert_eq!(
        events,
        [(PoolKind::Lightmap, created), (PoolKind::Lightmap, dropped)]
    );
    let mut installed = Vec::new();
    while stream.state.stream_out() || stream.state.model().reset_spreading() {
        thread.wait_idle();
        installed.extend(stream.drain(stream.empty()).installed);
    }
    assert_eq!(installed, vec![5, 6]);
    assert_eq!(
        stream.state.counters().growth_layers_copied.lightmap,
        layers,
        "a dropped copy never counts"
    );
    assert_eq!(
        stream.state.irradiance().size().depth_or_array_layers,
        5,
        "the pool never grew"
    );
    stream.state.settle_plan();
    assert_eq!(
        ledger_events(&stream).len(),
        2,
        "created once and dropped once"
    );
    stream.assert_samples_own_texels();
}

/// [`hold_thread`] for a fixture whose setup already opened a lane on a
/// thread of its own: the next level's first drain would, so swap it.
fn hold_thread_after_setup(stream: &mut Stream) -> crate::render::stream_thread::StreamThread {
    stream.state.close_stream(&stream.ctx.device);
    let thread = hold_thread(stream);
    stream.state.set_landing_policy(LandingPolicy::Bounded);
    thread
}
