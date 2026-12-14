// GPU proofs of a growth spread across drains: the generation built on the upload thread, live layers copied a bounded slice a drain, every layer written before the swap, generations dropped off the frame thread, and a reset during growth.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_render_cpu::lightmap_pool::GROWTH_LAYERS_PER_DRAIN;

use super::super::growth::GenerationEvent;
use super::*;
use crate::render::UploadThread;

/// Every block one layer tall: `live` mandatory blocks fill the lightmap
/// pool's live layers, and as many more wait to be targeted, so a growth
/// reserves layers past the one it needs.
fn full_pool(test: &str, live: u32) -> Option<Stream> {
    let mut stream = Stream::new(test, &vec![(WIDE, 1100); 2 * live as usize], live)?;
    let blocks: Vec<u32> = (0..live).collect();
    let ready = blocks.iter().map(|&block| stream.prepared(block)).collect();
    let outcome = stream.drain(stream.reset(blocks.iter().map(|&b| mandatory(b)).collect(), ready));
    assert_eq!(outcome.installed, blocks);
    assert_eq!(stream.state.model().pool(PoolKind::Lightmap).layers(), live);
    Some(stream)
}

/// Ask for the growth: block `live` targeted and ready, no room for it.
fn ask_for_growth(stream: &mut Stream, live: u32) -> LightmapDrainOutcome {
    let outcome =
        stream.drain(stream.delta(vec![mandatory(live)], vec![], vec![stream.prepared(live)]));
    assert!(outcome.held);
    assert_eq!(
        stream
            .state
            .model()
            .plan()
            .pools
            .lightmap
            .growth_request
            .map(|g| g.from_layers),
        Some(live)
    );
    outcome
}

fn ledger_events(stream: &Stream) -> Vec<(PoolKind, GenerationEvent)> {
    stream.state.growth.ledger.lock().unwrap().events.clone()
}

// AC 41 (P18), AC 43 (P19), AC 45 (P20), AC 50 (P29): the drain that grows
// creates no texture; the upload thread creates the generation and zeroes the
// layers no slice copies, at most the bound a drain. No drain copies more than
// the bound of live layers, at 4 live layers and at 16. Until the swap's drain
// the old generation stays bound and every resident block samples its own
// texels there, and the outcome reports the live generation's layers and
// headroom; after it, the new one, the same. By the swap every layer of the
// new generation was written, the ones below the old count by the slices'
// copies and the rest by the upload thread's zeroing, so the first submission
// that binds it zeroes nothing.
#[test]
fn a_growth_copies_a_bounded_slice_a_drain_and_samples_own_texels_on_both_sides_of_the_swap() {
    for live in [4, 16] {
        let test = "a_growth_copies_a_bounded_slice_a_drain_and_samples_own_texels_on_both_sides_of_the_swap";
        let Some(mut stream) = full_pool(test, live) else {
            return;
        };
        let headroom = stream
            .state
            .model()
            .plan()
            .report
            .lightmap
            .band_headroom_texels;
        let asked = ask_for_growth(&mut stream, live);
        assert_eq!(asked.pool.lightmap.layers, live);
        assert!(!asked.pool.lightmap.grew);
        assert_eq!(
            stream.state.counters().growing_pool_bytes.total(),
            0,
            "nothing created yet"
        );
        let growth = stream.state.model().growing(PoolKind::Lightmap).unwrap();
        assert!(
            growth.to_layers > live + 1,
            "the growth reserves past its need"
        );

        let (mut drains, mut most_copied, mut most_zeroed) = (0, 0, 0);
        loop {
            // The zeroing job the last drain sent lands in this wait.
            let zeroed_before = stream.state.counters().growth_layers_zeroed.lightmap;
            stream.state.settle_plan();
            let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
            drains += 1;
            let zeroed = stream.state.counters().growth_layers_zeroed.lightmap - zeroed_before;
            most_zeroed = most_zeroed.max(zeroed);
            let slice = stream.state.model().plan().pools.lightmap.growth_slice;
            let copied = slice.map_or(0, |slice| slice.count);
            most_copied = most_copied.max(copied);
            assert!(
                copied <= GROWTH_LAYERS_PER_DRAIN,
                "{live}: {copied} layers copied"
            );
            assert!(
                zeroed <= u64::from(GROWTH_LAYERS_PER_DRAIN),
                "{live}: {zeroed} zeroed"
            );
            if slice.is_some_and(|slice| slice.swap) {
                assert!(outcome.pool.lightmap.grew && outcome.pool.lightmap.retiring);
                assert_eq!(outcome.pool.lightmap.layers, growth.to_layers);
                break;
            }
            assert!(outcome.held && !outcome.pool.lightmap.grew);
            assert_eq!(outcome.pool.lightmap.layers, live, "the live generation's");
            assert_eq!(outcome.pool.lightmap.band_headroom_texels, headroom);
            assert_eq!(
                stream.state.irradiance().size().depth_or_array_layers,
                live + 1,
                "the old generation stays bound"
            );
            if copied > 0 && drains % 3 == 0 {
                stream.assert_samples_own_texels();
            }
        }
        assert!(!stream.state.model().level_held(), "the swap ends the hold");
        assert_eq!(
            stream.state.irradiance().size().depth_or_array_layers,
            growth.to_layers + 1
        );
        stream.assert_samples_own_texels();
        let counters = stream.state.counters();
        assert_eq!(counters.growth_layers_copied.lightmap, u64::from(live));
        assert_eq!(
            counters.growth_layers_zeroed.lightmap,
            u64::from(growth.to_layers + 1 - live)
        );
        eprintln!(
            "AC 43 at {live} live layers: grew {live} -> {} layers over {drains} drains after its \
             request; at most {most_copied} layers copied and {most_zeroed} zeroed in one drain",
            growth.to_layers
        );

        let ledger = stream.state.growth.ledger.lock().unwrap();
        let writes = ledger.growths.values().next().expect("one growth").clone();
        drop(ledger);
        assert_eq!((writes.kind, writes.growth), (PoolKind::Lightmap, growth));
        let mut zeroed = writes.zeroed.clone();
        zeroed.sort_unstable();
        assert_eq!(
            zeroed,
            (live..=growth.to_layers).collect::<Vec<_>>(),
            "every new layer"
        );
        assert_eq!(
            writes.copied,
            (0..live).collect::<Vec<_>>(),
            "every live layer, in order"
        );
        assert!(
            writes
                .slices
                .iter()
                .all(|&count| count <= GROWTH_LAYERS_PER_DRAIN)
        );
        assert!(writes.swapped && writes.zeroed_off_frame_thread);

        let outcome = stream.drain(stream.waiters(&[live]));
        assert_eq!(
            outcome.installed,
            vec![live],
            "the pair seats in the first drain after"
        );
        stream.assert_samples_own_texels();
    }
}

// AC 46 (P28): a retired generation is handed off for its drop only once its
// submitted work is done, and the pool's next creation starts only after that
// drop ran, so a pool never holds more than two generations. Ordered by a
// handshake on an upload thread the test parks.
#[test]
fn a_retired_generation_drops_before_the_next_creation_and_never_past_two() {
    let test = "a_retired_generation_drops_before_the_next_creation_and_never_past_two";
    let Some(mut stream) = Stream::new(test, &[(WIDE, 1100); 8], 1) else {
        return;
    };
    let thread = UploadThread::spawn(stream.ctx.device.clone(), stream.ctx.queue.clone()).unwrap();
    stream.state.attach_uploads(thread.submitter().unwrap());
    stream.drain(stream.reset(vec![mandatory(0)], vec![stream.prepared(0)]));
    ask_for_growth(&mut stream, 1);
    stream.drain_out_hold();
    let grown = stream.state.model().pool(PoolKind::Lightmap).layers();
    assert_eq!(stream.drain(stream.waiters(&[1])).installed, vec![1]);
    let done = stream
        .state
        .retiring_pool_mut(PoolKind::Lightmap)
        .expect("the old generation retires")
        .hold_completion();

    // Fill the grown pool and one block past it: that one waits behind the
    // retiring generation, a jam.
    let past: Vec<u32> = (2..=grown).collect();
    let outcome = stream.drain(stream.delta(
        past.iter().map(|&block| mandatory(block)).collect(),
        vec![],
        past.iter().map(|&block| stream.prepared(block)).collect(),
    ));
    let jammed: Vec<u32> = outcome.deferred.iter().map(|p| p.block).collect();
    assert_eq!(jammed, vec![grown], "deferred behind the retirement");
    assert!(!outcome.held);
    for _ in 0..3 {
        stream.drain(stream.delta(vec![], vec![], vec![]));
        stream.state.settle_plan();
    }
    assert!(
        !ledger_events(&stream)
            .iter()
            .any(|event| matches!(event.1, GenerationEvent::Dropped { .. })),
        "no hand-off before the retired generation's work is done"
    );

    // Park the upload thread: the hand-off and the next creation queue behind
    // the job running, in that order.
    let (parked_tx, parked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    thread.submit_then(
        move |_: &crate::render::UploadContext| {
            parked_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            Ok(())
        },
        |_: Result<(), crate::render::UploadError>| {},
    );
    parked_rx.recv().unwrap();
    done.store(true, Ordering::Release);
    let outcome = stream.drain(stream.delta(vec![], vec![], vec![stream.prepared(grown)]));
    assert!(outcome.held, "the jam grows the pool");
    assert!(stream.state.model().growing(PoolKind::Lightmap).is_some());
    release_tx.send(()).unwrap();
    stream.drain_out_hold();
    assert_eq!(
        stream.drain(stream.waiters(&[grown])).installed,
        vec![grown]
    );
    stream.assert_samples_own_texels();
    stream.state.settle_plan();

    let events: Vec<GenerationEvent> = ledger_events(&stream)
        .into_iter()
        .filter(|(kind, _)| *kind == PoolKind::Lightmap)
        .map(|(_, event)| event)
        .collect();
    let created = GenerationEvent::Created {
        on_upload_thread: true,
    };
    let dropped = GenerationEvent::Dropped {
        on_upload_thread: true,
    };
    assert_eq!(events[..3], [created, dropped, created], "{events:?}");
    let alive = stream
        .state
        .growth
        .ledger
        .lock()
        .unwrap()
        .alive_after_each(PoolKind::Lightmap);
    assert!(alive.iter().all(|&count| count <= 2), "{alive:?}");
}

// AC 47 (P27), AC 48 (P26): a from-empty reset during a growth, before its
// swap, drops the generation whole on the upload thread, whether it has come
// back or is still on its way. The pool's layers return to the live
// generation's, and no placement or entry addresses a layer past them.
#[test]
fn a_reset_during_a_growth_drops_the_generation_off_the_frame_thread() {
    for arrived in [false, true] {
        let test = "a_reset_during_a_growth_drops_the_generation_off_the_frame_thread";
        let Some(mut stream) = full_pool(test, 4) else {
            return;
        };
        ask_for_growth(&mut stream, 4);
        if arrived {
            stream.state.settle_plan();
            stream.drain(stream.delta(vec![], vec![], vec![]));
            assert!(stream.state.counters().growing_pool_bytes.lightmap > 0);
        }

        stream.generation += 1;
        let outcome = stream.drain(stream.reset(
            vec![mandatory(5), mandatory(6)],
            vec![stream.prepared(5), stream.prepared(6)],
        ));
        assert!(stream.state.model().plan().pools.lightmap.growth_dropped);
        assert_eq!(outcome.installed, vec![5, 6]);
        assert!(!outcome.held && outcome.pool.lightmap.layers == 4);
        assert_eq!(stream.state.model().pool(PoolKind::Lightmap).layers(), 4);
        assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);
        stream.state.settle_plan();
        let events = ledger_events(&stream);
        assert_eq!(
            events,
            [
                (
                    PoolKind::Lightmap,
                    GenerationEvent::Created {
                        on_upload_thread: true
                    }
                ),
                (
                    PoolKind::Lightmap,
                    GenerationEvent::Dropped {
                        on_upload_thread: true
                    }
                ),
            ],
            "arrived {arrived}"
        );
        for block in [5, 6] {
            let placement = stream.state.model().placement(block).unwrap();
            assert!(placement.layer < 4, "block {block} at {placement:?}");
        }
        while stream.state.model().reset_spreading() {
            stream.drain(stream.delta(vec![], vec![], vec![]));
        }
        stream.assert_samples_own_texels();
    }
}

/// Park `thread` on a job that waits for the returned sender: the in-play
/// lane's jobs queue behind it, in order. Returns once it is parked.
fn park_upload_thread(thread: &UploadThread) -> std::sync::mpsc::Sender<()> {
    let (parked_tx, parked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    thread.submit_then(
        move |_: &crate::render::UploadContext| {
            parked_tx.send(()).unwrap();
            let _ = release_rx.recv();
            Ok(())
        },
        |_: Result<(), crate::render::UploadError>| {},
    );
    parked_rx.recv().unwrap();
    release_tx
}

/// Wait until every job queued on `thread` so far has run, the in-play
/// lane's included: a handshake, never a clock.
fn flush_upload_thread(thread: &UploadThread) {
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    thread.submit_then(
        |_: &crate::render::UploadContext| Ok(()),
        move |_: Result<(), crate::render::UploadError>| {
            let _ = done_tx.send(());
        },
    );
    done_rx.recv().unwrap();
}

/// The lightmap pool's generation events, in order.
fn lightmap_events(
    ledger: &std::sync::Mutex<super::super::growth::GrowthLedger>,
) -> Vec<GenerationEvent> {
    let ledger = ledger.lock().unwrap();
    ledger
        .events
        .iter()
        .filter(|(kind, _)| *kind == PoolKind::Lightmap)
        .map(|&(_, event)| event)
        .collect()
}

const CREATED: GenerationEvent = GenerationEvent::Created {
    on_upload_thread: true,
};
const DROPPED: GenerationEvent = GenerationEvent::Dropped {
    on_upload_thread: true,
};

// AC 46 (P28): a creation a reset dropped while still queued drops what it
// built in its own job, on the upload thread, so the pool's next creation,
// queued behind it, never runs beside it: never more than two generations.
// Ordered by a handshake on an upload thread the test parks, with the old
// creation and then the new one queued behind the park.
#[test]
fn a_dropped_creation_still_queued_drops_in_its_job_before_the_next_runs() {
    let test = "a_dropped_creation_still_queued_drops_in_its_job_before_the_next_runs";
    let Some(mut stream) = full_pool(test, 4) else {
        return;
    };
    let thread = UploadThread::spawn(stream.ctx.device.clone(), stream.ctx.queue.clone()).unwrap();
    stream.state.attach_uploads(thread.submitter().unwrap());
    let release = park_upload_thread(&thread);
    ask_for_growth(&mut stream, 4);

    // The reset drops the growth with its creation still queued.
    stream.generation += 1;
    let blocks: Vec<u32> = (0..4).collect();
    let outcome = stream.drain(stream.reset(
        blocks.iter().map(|&block| mandatory(block)).collect(),
        blocks.iter().map(|&block| stream.prepared(block)).collect(),
    ));
    assert!(stream.state.model().plan().pools.lightmap.growth_dropped);
    assert_eq!(outcome.installed, blocks);
    while stream.state.model().reset_spreading() {
        stream.drain(stream.delta(vec![], vec![], vec![]));
    }
    // The next growth: its creation queues behind the dropped one.
    ask_for_growth(&mut stream, 4);
    assert!(
        lightmap_events(&stream.state.growth.ledger).is_empty(),
        "both wait"
    );
    release.send(()).unwrap();
    stream.drain_out_hold();
    assert_eq!(stream.drain(stream.waiters(&[4])).installed, vec![4]);
    stream.assert_samples_own_texels();
    stream.state.settle_plan();

    let events = lightmap_events(&stream.state.growth.ledger);
    assert_eq!(events[..3], [CREATED, DROPPED, CREATED], "{events:?}");
    let alive = stream
        .state
        .growth
        .ledger
        .lock()
        .unwrap()
        .alive_after_each(PoolKind::Lightmap);
    assert!(alive.iter().all(|&count| count <= 2), "{alive:?}");
}

// AC 47 (P27), AC 45: the level ending drops each generation off the frame
// thread, on the upload thread's in-play lane: one still retiring, its work
// not yet done, and one created whose reply the frame thread has not read.
#[test]
fn a_level_ending_drops_its_generations_on_the_upload_thread() {
    let test = "a_level_ending_drops_its_generations_on_the_upload_thread";
    for retiring in [true, false] {
        let Some(mut stream) = full_pool(test, 4) else {
            return;
        };
        let thread =
            UploadThread::spawn(stream.ctx.device.clone(), stream.ctx.queue.clone()).unwrap();
        stream.state.attach_uploads(thread.submitter().unwrap());
        ask_for_growth(&mut stream, 4);
        if retiring {
            let swap = stream
                .drain_out_hold()
                .pop()
                .expect("the growth held the level");
            assert!(swap.pool.lightmap.grew);
            stream
                .state
                .retiring_pool_mut(PoolKind::Lightmap)
                .expect("the old generation retires")
                .hold_completion();
        } else {
            // The creation ran and replied; no drain read the reply.
            flush_upload_thread(&thread);
        }
        let ledger = Arc::clone(&stream.state.growth.ledger);
        assert_eq!(lightmap_events(&ledger), [CREATED], "retiring {retiring}");
        drop(stream);
        flush_upload_thread(&thread);
        assert_eq!(
            lightmap_events(&ledger),
            [CREATED, DROPPED],
            "retiring {retiring}: dropped on the upload thread"
        );
    }
}
