//! The off-permit layer close (F5, P10): no governor permit is held while a layer
//! closes; at one permit closes overlap the next layer's fold and the stage completes;
//! a held close lets the next fold proceed; a pause parks a close; `-j` bounds the
//! close's encode bands; a close held past the next layer's fold makes the consumer
//! wait for it, holding no permit, so at most one close is in flight. Output is the
//! same at one permit and at many on every gate fixture, cold and warm (X1, X3).
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::layer_memo_tests::{Baked, Run, bake_governed, hard};
use super::warm_diff_tests::{Quad, floor};
use super::window_tests::{Gate, UnpauseOnDrop};
use super::*;
use crate::governor::permits_held_on_this_thread;
use crate::pipeline::lightmap_stage::block_memo::BLOCK_MEMO_STAGE;
use crate::pipeline::lightmap_stage::close_path::CLOSE_THREAD_PREFIX;

/// How long a bake may take before the test calls it deadlocked.
const DEADLOCK: Duration = Duration::from_secs(60);
const QUIET: Duration = Duration::from_millis(100);

/// Rooms, bake layers and lights of the [`rooms`] fixture.
const ROOMS: usize = 3;

/// Three rooms 60 m apart, each an `edge` m floor in a cell of its own under
/// a 2 m plate resting 5 mm above it, lit by a hard light that reaches no
/// other room. Equal blocks each fill a bake layer of their own, so the
/// stage folds and closes three layers. Each room's plate sits a metre
/// further in than the last, so no block's rect equals another's and every
/// block files its own block-memo entry.
fn rooms(edge: f32) -> (Vec<Quad>, Vec<MapLight>) {
    let quads = (0..ROOMS)
        .flat_map(|room| {
            let x = 60.0 * room as f32;
            [
                floor(x, 0.0, edge, edge, 0.0, room as u32),
                floor(x + 3.0 + room as f32, 5.0, 2.0, 2.0, 0.005, room as u32),
            ]
        })
        .collect();
    let lights = (0..ROOMS)
        .map(|room| hard([60.0 * room as f64 + 6.0, 3.0, 6.0], 12.0))
        .collect();
    (quads, lights)
}

/// Items run layer-major over every light, so item `item` folds into this
/// layer on a build that serves no layer.
fn layer_of(item: usize) -> u32 {
    (item / ROOMS) as u32
}

/// What the hooks saw, in the order they saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// The consumer, holding its permit, is about to fold an item.
    Fold(usize),
    CloseStart(u32),
    CloseEnd(u32),
    /// The consumer hands a layer over while the previous close is in
    /// flight, and is about to wait for it.
    Wait(u32),
}

#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Event>>>);

impl Events {
    fn push(&self, event: Event) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event);
    }

    fn all(&self) -> Vec<Event> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Position of `event` in `events`.
fn at(events: &[Event], event: Event) -> usize {
    events
        .iter()
        .position(|seen| *seen == event)
        .unwrap_or_else(|| panic!("{event:?} never happened: {events:?}"))
}

/// The most closes ever between their start and their end at once.
fn most_in_flight(events: &[Event]) -> usize {
    let (mut open, mut most) = (0usize, 0usize);
    for event in events {
        match event {
            Event::CloseStart(_) => {
                open += 1;
                most = most.max(open);
            }
            Event::CloseEnd(_) => open -= 1,
            _ => {}
        }
    }
    most
}

/// Every layer closes once, in layer order, each close ending before the
/// next starts.
fn assert_closes_in_order(events: &[Event]) {
    let closes: Vec<Event> = events
        .iter()
        .copied()
        .filter(|event| matches!(event, Event::CloseStart(_) | Event::CloseEnd(_)))
        .collect();
    let expected: Vec<Event> = (0..ROOMS as u32)
        .flat_map(|layer| [Event::CloseStart(layer), Event::CloseEnd(layer)])
        .collect();
    assert_eq!(closes, expected, "closes run one at a time in layer order");
    assert_eq!(most_in_flight(events), 1, "at most one close in flight");
}

/// Bake the fixture on a thread of its own, so a deadlock fails the test at
/// a timeout instead of hanging it; a panic inside the bake (a hook's
/// assertion included) is raised here.
fn bake_or_deadlock(
    quads: &[Quad],
    lights: &[MapLight],
    cache: Option<Arc<StageCache>>,
    window: PartitionWindow,
    governor: Arc<Governor>,
) -> Baked {
    let (quads, lights) = (quads.to_vec(), lights.to_vec());
    let (done, finished) = mpsc::channel();
    let bake = thread::spawn(move || {
        let run = Run {
            cache: cache.as_deref(),
            selection: &[0, 1, 2],
            pool_edge: None,
            penumbra_floor: false,
        };
        let baked = bake_governed(&quads, &lights, run, &window, &test_args(), governor);
        let _ = done.send(baked);
    });
    match finished.recv_timeout(DEADLOCK) {
        Ok(baked) => {
            bake.join().expect("the bake thread ends after sending");
            baked
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => match bake.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("the bake ended without a result"),
        },
        // The thread is left parked: joining it would hang the run.
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the bake deadlocked"),
    }
}

/// The fixture baked cold with no cache at an unbounded governor.
fn reference(quads: &[Quad], lights: &[MapLight]) -> Baked {
    bake_or_deadlock(
        quads,
        lights,
        None,
        PartitionWindow::default(),
        Arc::new(Governor::new(usize::MAX, false)),
    )
}

fn fresh_cache(label: &str) -> (std::path::PathBuf, Arc<StageCache>) {
    let dir = fresh_cache_dir(&format!("close_path_{label}"));
    let cache = StageCache::new(&dir).expect("close-path cache");
    (dir, Arc::new(cache))
}

fn remove(dir: std::path::PathBuf, cache: Arc<StageCache>) {
    drop(cache);
    let _ = std::fs::remove_dir_all(dir);
}

// P10: at one permit, each layer's close is held open until the next
// layer's first item folds, which needs that one permit: the fold proceeds
// while the close is open, so the close holds no permit, and the stage
// completes with every close overlapping the next fold. Cold into an empty
// cache, so each close also files its block and layer entries. Bytes equal
// an unthrottled build's.
#[test]
fn at_one_permit_each_close_overlaps_the_next_fold_and_the_stage_completes() {
    let (quads, lights) = rooms(12.0);
    let expected = reference(&quads, &lights);
    assert_eq!(
        expected.layer_count, ROOMS as u32,
        "one bake layer per room"
    );

    let events = Events::default();
    let folded: Arc<[Gate; ROOMS]> = Arc::default();
    let mut window = PartitionWindow::default();
    window.hooks.in_consume = Some(Arc::new({
        let (events, folded) = (events.clone(), folded.clone());
        move |item| {
            events.push(Event::Fold(item));
            folded[layer_of(item) as usize].open();
        }
    }));
    window.hooks.before_close = Some(Arc::new({
        let (events, folded) = (events.clone(), folded.clone());
        move |layer| {
            events.push(Event::CloseStart(layer));
            let next = layer as usize + 1;
            if next < ROOMS {
                assert!(
                    folded[next].wait(),
                    "layer {next} never folded while layer {layer}'s close was open"
                );
            }
        }
    }));
    window.hooks.after_close = Some(Arc::new({
        let events = events.clone();
        move |layer| events.push(Event::CloseEnd(layer))
    }));

    let (dir, cache) = fresh_cache("overlap");
    let baked = bake_or_deadlock(
        &quads,
        &lights,
        Some(cache.clone()),
        window,
        Arc::new(Governor::new(1, false)),
    );
    baked.assert_equals(&expected, "closes overlapping folds at one permit");
    let events = events.all();
    assert_closes_in_order(&events);
    for layer in 0..ROOMS as u32 - 1 {
        let first_of_next = (layer as usize + 1) * ROOMS;
        assert!(
            at(&events, Event::Fold(first_of_next)) < at(&events, Event::CloseEnd(layer)),
            "layer {}'s fold began while layer {layer} was closing: {events:?}",
            layer + 1
        );
    }
    assert_eq!(
        cache.test_access(BLOCK_MEMO_STAGE).writes,
        baked.blocks.len(),
        "every close filed its blocks"
    );
    remove(dir, cache);
}

// P10: layer 0's close is held until the consumer, at one permit, has
// folded all of layer 1 and hands it over. The consumer then waits for
// layer 0's close holding no permit; the close, which needs the one permit
// for each phase, ends; only then does layer 1's close start. At most one
// close is ever in flight, and bytes equal an unthrottled build's.
#[test]
fn a_close_held_past_the_next_fold_makes_the_consumer_wait_holding_no_permit() {
    let (quads, lights) = rooms(12.0);
    let expected = reference(&quads, &lights);

    let events = Events::default();
    let waiting = Arc::new(Gate::default());
    let permits_while_waiting = Arc::new(Mutex::new(Vec::new()));
    let mut window = PartitionWindow::default();
    window.hooks.in_consume = Some(Arc::new({
        let events = events.clone();
        move |item| events.push(Event::Fold(item))
    }));
    window.hooks.before_close = Some(Arc::new({
        let (events, waiting) = (events.clone(), waiting.clone());
        move |layer| {
            events.push(Event::CloseStart(layer));
            if layer == 0 {
                assert!(
                    waiting.wait(),
                    "the consumer never waited for layer 0's close"
                );
            }
        }
    }));
    window.hooks.after_close = Some(Arc::new({
        let events = events.clone();
        move |layer| events.push(Event::CloseEnd(layer))
    }));
    window.hooks.before_close_wait = Some(Arc::new({
        let (events, waiting, permits) = (
            events.clone(),
            waiting.clone(),
            permits_while_waiting.clone(),
        );
        move |layer| {
            events.push(Event::Wait(layer));
            permits
                .lock()
                .unwrap()
                .push((layer, permits_held_on_this_thread()));
            waiting.open();
        }
    }));

    let (dir, cache) = fresh_cache("held_past_fold");
    let baked = bake_or_deadlock(
        &quads,
        &lights,
        Some(cache.clone()),
        window,
        Arc::new(Governor::new(1, false)),
    );
    baked.assert_equals(&expected, "a close held past the next fold");
    let events = events.all();
    assert_closes_in_order(&events);
    let wait = at(&events, Event::Wait(1));
    let end = at(&events, Event::CloseEnd(0));
    assert!(
        wait < end,
        "the consumer reached layer 1's hand-off before layer 0's close ended: {events:?}"
    );
    for item in ROOMS..2 * ROOMS {
        assert!(
            at(&events, Event::Fold(item)) < end,
            "layer 1's item {item} folded while layer 0's close was held: {events:?}"
        );
    }
    assert!(
        end < at(&events, Event::CloseStart(1)),
        "layer 1's close waits for layer 0's: {events:?}"
    );
    let permits = permits_while_waiting.lock().unwrap().clone();
    assert!(permits.contains(&(1, 0)), "{permits:?}");
    assert!(
        permits.iter().all(|&(_, held)| held == 0),
        "the consumer waited holding a permit: {permits:?}"
    );
    remove(dir, cache);
}

// P10: a pause set while layer 0's close is held parks the close: released
// while paused, it files no block entry and does not end; resumed, it
// completes and the bytes equal an unpaused build's.
#[test]
fn pausing_parks_a_layer_close_until_resume() {
    let (quads, lights) = rooms(12.0);
    let expected = reference(&quads, &lights);

    let governor = Arc::new(Governor::new(4, false));
    let held = Arc::new(Gate::default());
    let release = Arc::new(Gate::default());
    let (closed, ended) = mpsc::channel();
    let closed = Mutex::new(closed);
    let mut window = PartitionWindow::default();
    window.hooks.before_close = Some(Arc::new({
        let (held, release) = (held.clone(), release.clone());
        move |layer| {
            if layer == 0 {
                held.open();
                assert!(release.wait(), "layer 0's close was never released");
            }
        }
    }));
    window.hooks.after_close = Some(Arc::new(move |layer| {
        let _ = closed.lock().unwrap().send(layer);
    }));

    let (dir, cache) = fresh_cache("pause");
    let baking = {
        let (quads, lights, cache, governor) = (
            quads.clone(),
            lights.clone(),
            cache.clone(),
            governor.clone(),
        );
        thread::spawn(move || bake_or_deadlock(&quads, &lights, Some(cache), window, governor))
    };
    assert!(held.wait(), "layer 0 never reached its close");
    let unpause = UnpauseOnDrop(&governor);
    governor.set_paused(true);
    release.open();
    let while_paused = ended.recv_timeout(QUIET);
    let blocks_while_paused = cache.test_access(BLOCK_MEMO_STAGE).writes;
    drop(unpause);
    assert!(
        matches!(while_paused, Err(mpsc::RecvTimeoutError::Timeout)),
        "a paused close ended: {while_paused:?}"
    );
    assert_eq!(blocks_while_paused, 0, "a paused close filed a block entry");
    assert_eq!(
        ended
            .recv_timeout(DEADLOCK)
            .expect("the resumed close ended"),
        0
    );
    let baked = baking
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    baked.assert_equals(&expected, "paused and resumed");
    remove(dir, cache);
}

// `-j` bounds the close's encode: every block's BC6H rows encode in bands,
// and each band, like each of the block's cut, dilate and coding phases,
// takes its own permit on a close thread. At one permit and at two, no more
// permits than that are ever held, and the close threads take exactly that
// many; the bytes equal an unbounded build's.
#[test]
fn the_close_encode_bands_each_take_a_permit_so_j_bounds_them() {
    let (quads, lights) = rooms(24.0);
    let expected = reference(&quads, &lights);
    let bands: Vec<usize> = expected
        .blocks
        .iter()
        .map(|block| crate::bc6h::parallel_band_count(block.height))
        .collect();
    assert!(
        bands.iter().all(|&count| count >= 2),
        "every block's encode splits into bands: {bands:?}"
    );
    // Cut, dilate with the direction encode, and coding, beside the bands.
    let expected_close_permits: usize = bands.iter().map(|count| 3 + count).sum();

    for permits in [1usize, 2] {
        let governor = Arc::new(Governor::new(permits, false));
        let most = Arc::new(AtomicUsize::new(0));
        let close_permits = Arc::new(AtomicUsize::new(0));
        governor.set_enter_hook(Arc::new({
            let (governor, most, close_permits) = (
                Arc::downgrade(&governor),
                most.clone(),
                close_permits.clone(),
            );
            move || {
                let governor = governor.upgrade().expect("governor outlives the bake");
                most.fetch_max(governor.active(), Ordering::SeqCst);
                if thread::current()
                    .name()
                    .is_some_and(|name| name.starts_with(CLOSE_THREAD_PREFIX))
                {
                    close_permits.fetch_add(1, Ordering::SeqCst);
                }
            }
        }));
        let baked = bake_or_deadlock(&quads, &lights, None, PartitionWindow::default(), governor);
        baked.assert_equals(&expected, &format!("-j {permits}"));
        assert!(
            most.load(Ordering::SeqCst) <= permits,
            "-j {permits}: {} permits held at once",
            most.load(Ordering::SeqCst)
        );
        assert_eq!(
            close_permits.load(Ordering::SeqCst),
            expected_close_permits,
            "-j {permits}: every close phase and band takes a permit on a close thread"
        );
    }
}

// No permit is held while a layer closes: at one permit, with the close
// stopped at its start, after a block entry is filed and at its end, the
// close's thread holds no permit, and another thread takes the one permit
// and returns it before the close goes on.
#[test]
fn no_permit_is_held_while_a_layer_closes() {
    let (quads, lights) = rooms(12.0);
    let expected = reference(&quads, &lights);
    let governor = Arc::new(Governor::new(1, false));
    let checked = Arc::new(AtomicUsize::new(0));
    let check = {
        let (governor, checked) = (Arc::downgrade(&governor), checked.clone());
        Arc::new(move |at: &str| {
            assert_eq!(
                permits_held_on_this_thread(),
                0,
                "the close holds a permit {at}"
            );
            let governor = governor.upgrade().expect("governor outlives the bake");
            let (entered, took) = mpsc::channel();
            thread::spawn(move || {
                drop(governor.enter());
                let _ = entered.send(());
            });
            took.recv_timeout(DEADLOCK)
                .unwrap_or_else(|_| panic!("no other thread could take the permit {at}"));
            checked.fetch_add(1, Ordering::SeqCst);
        })
    };
    let mut window = PartitionWindow::default();
    window.hooks.before_close = Some(Arc::new({
        let check = check.clone();
        move |layer| check(&format!("as layer {layer}'s close starts"))
    }));
    window.hooks.after_block_write = Some(Arc::new({
        let check = check.clone();
        move |id| check(&format!("after block {id}'s entry is filed"))
    }));
    window.hooks.after_close = Some(Arc::new({
        let check = check.clone();
        move |layer| check(&format!("as layer {layer}'s close ends"))
    }));

    let (dir, cache) = fresh_cache("no_permit");
    let baked = bake_or_deadlock(&quads, &lights, Some(cache.clone()), window, governor);
    baked.assert_equals(&expected, "every close checked");
    assert_eq!(
        checked.load(Ordering::SeqCst),
        2 * ROOMS + baked.blocks.len(),
        "each close checked at its start, each block write and its end"
    );
    remove(dir, cache);
}

/// One fused bake of a gate fixture under `governor`, its sections' bytes.
fn gate_bake(
    fixture: &crate::fixture_pipeline::FixturePipeline,
    cache: Option<&StageCache>,
    window: &PartitionWindow,
    governor: Arc<Governor>,
) -> (Vec<u8>, Vec<u8>) {
    let mut geometry = fixture.geometry.clone();
    let static_lights = StaticBakedLights::from_lights(&fixture.lights);
    let alpha_lights = AlphaLightsNs::from_lights(&fixture.lights);
    let config = config(false);
    let prepared =
        lightmap_bake::prepare_atlas(&mut geometry, &static_lights, config.lightmap_density, &[])
            .expect("gate fixture prepares");
    let (bvh, primitives, _) = build_bvh(&geometry).expect("gate fixture BVH");
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(governor, &progress);
    let output = bake_fused_windowed(
        &test_args(),
        cache,
        &control,
        &control,
        &mut geometry,
        &static_lights,
        &alpha_lights,
        None,
        &[],
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        &bvh,
        &primitives,
        &config,
        prepared,
        None,
        window,
    )
    .expect("gate fixture bakes");
    (
        output.lightmap.section.to_bytes(),
        output
            .shadowmask
            .as_ref()
            .map_or_else(Vec::new, ShadowmaskAtlasSection::to_bytes),
    )
}

// X3 and X1 through the off-permit close, on every gate fixture: a build at
// one permit equals one at many, with no cache, cold into an empty cache,
// warm with the section and layer memos missing over unchanged planes (every
// block served by its block memo), and warm on a no-op.
// Measured at about a second for the whole list, so it runs in the default
// suite.
#[test]
fn every_gate_fixture_bakes_the_same_bytes_at_one_permit_and_at_many_cold_and_warm() {
    use crate::fixture_pipeline::{GATE_FIXTURES, load_fixture};
    let one = || Arc::new(Governor::new(1, false));
    let many = || Arc::new(Governor::new(usize::MAX, false));
    for &name in GATE_FIXTURES {
        let started = std::time::Instant::now();
        let fixture = load_fixture(name);
        let plain = PartitionWindow::default();
        let expected = gate_bake(&fixture, None, &plain, many());
        assert_eq!(
            gate_bake(&fixture, None, &plain, one()),
            expected,
            "{name}: no cache, -j 1"
        );
        let (dir, cache) = fresh_cache(name);
        assert_eq!(
            gate_bake(&fixture, Some(&cache), &plain, one()),
            expected,
            "{name}: cold into an empty cache, -j 1"
        );
        // Another step threshold keys the section and layer memos but no
        // plane, so every layer folds again and every block serves.
        let restepped = PartitionWindow {
            step_threshold: Some(0.5),
            ..PartitionWindow::default()
        };
        cache.clear_test_accesses();
        assert_eq!(
            gate_bake(&fixture, Some(&cache), &restepped, one()),
            expected,
            "{name}: warm, every block served, -j 1"
        );
        let blocks = cache.test_access(BLOCK_MEMO_STAGE);
        assert_eq!(blocks.writes, 0, "{name}: no block re-encodes: {blocks:?}");
        assert_eq!(
            gate_bake(&fixture, Some(&cache), &plain, many()),
            expected,
            "{name}: warm no-op"
        );
        println!(
            "GATE -j {name}: {} lightmap bytes, {:.1}s",
            expected.0.len(),
            started.elapsed().as_secs_f64()
        );
        remove(dir, cache);
    }
}
