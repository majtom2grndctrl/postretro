// GPU proofs of the resizes that change nothing, and of what each one's caller hears: refused, withdrawn, too tight, not buildable, or let go by a reset, and the need that goes first.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use std::hash::{DefaultHasher, Hash, Hasher};

use postretro_render_cpu::lightmap_pool::{GrowthHold, PoolResize};

use super::super::growth::{GROWTH_RETRIES, GenerationEvent};
use super::super::{LightmapPoolResizeEnd, LightmapPoolStepCause};
use super::growth_spread::{full_pool, ledger_events, spawn_attached};
use super::resize_fixtures::*;
use super::*;
use crate::render::gpu_test_harness::live_label_bytes;

/// The live pools and table: their identity, every byte, and what the level
/// holds on the ledger.
fn reading(stream: &Stream) -> (Vec<wgpu::Texture>, wgpu::Buffer, Vec<u64>, Vec<u8>, u64) {
    let textures: Vec<wgpu::Texture> = PoolKind::ALL
        .iter()
        .flat_map(|&kind| stream.live(kind).all())
        .map(|texture| (**texture).clone())
        .collect();
    let mut hashes = Vec::new();
    for texture in &textures {
        for layer in 0..texture.depth_or_array_layers() {
            let mut hasher = DefaultHasher::new();
            read_layer(&stream.ctx, texture, layer).0.hash(&mut hasher);
            hashes.push(hasher.finish());
        }
    }
    let table = (**stream.state.table()).clone();
    let bytes = live_label_bytes(&stream.ctx.device, None, &POOL_LABELS);
    (textures, table, hashes, stream.table(), bytes)
}

fn drains(stream: &mut Stream, count: usize) {
    for _ in 0..count {
        let outcome = stream.drain(stream.empty());
        assert!(!outcome.held && !outcome.held_for_resize);
    }
}

// At each stage before its generation exists a shrink can be refused, taken
// back, found too tight, fail with its drain, or fail to build. Each leaves
// the live pools and table as they were, byte for byte, holds the level no
// longer, and leaves no generation, table or ledger row behind.
#[test]
fn a_shrink_that_does_not_happen_changes_nothing() {
    let test = "a_shrink_that_does_not_happen_changes_nothing";
    for kind in PoolKind::ALL {
        let Some((mut stream, _)) = scattered(test, &[]) else {
            return;
        };
        let shrink = PoolResize::Shrink(TIGHT[kind]);
        let before = reading(&stream);
        let unchanged = |stream: &mut Stream, stage: &str| {
            assert!(!stream.state.model().level_held(), "{stage}");
            stream.state.settle_plan();
            assert_eq!(reading(stream), before, "{stage}");
            assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);
        };

        stream.state.permit_resize(false);
        stream.ask(kind, shrink);
        drains(&mut stream, 3);
        assert!(stream.state.asked_resize(kind).is_some());
        assert_eq!(stream.state.take_resize_end(kind), None);
        unchanged(&mut stream, "refused");

        stream.state.permit_resize(true);
        assert!(stream.state.withdraw_resize(kind));
        assert_eq!(stream.state.asked_resize(kind), None);
        drains(&mut stream, 3);
        assert_eq!(stream.state.take_resize_end(kind), None);
        unchanged(&mut stream, "withdrawn before it began");

        for withdraws in [true, false] {
            stream.ask(kind, shrink);
            assert!(stream.drain(stream.empty()).held_for_resize);
            if withdraws {
                assert!(stream.state.withdraw_resize(kind), "its layout is out");
            } else {
                stream.state.permit_resize(false);
            }
            stream.drain_out_hold();
            stream.state.permit_resize(true);
            stream.state.withdraw_resize(kind);
            unchanged(&mut stream, "let go with its layout out");
        }

        stream.ask(kind, shrink);
        stream.drain(stream.empty());
        stream.state.settle_plan();
        stream.state.fail_next_execute = true;
        assert!(stream.try_drain(stream.empty()).is_err(), "it would begin");
        stream.state.permit_resize(false);
        stream.drain_out_hold();
        stream.state.permit_resize(true);
        assert!(stream.state.withdraw_resize(kind));
        unchanged(&mut stream, "refused with its drain");

        stream.ask(kind, PoolResize::Shrink(TIGHT[kind] - 1));
        stream.drain(stream.empty());
        stream.drain_out_hold();
        let end = stream.state.take_resize_end(kind);
        assert_eq!(end, Some(LightmapPoolResizeEnd::DoesNotFit));
        assert_eq!(stream.state.take_resize_end(kind), None, "heard once");
        assert!(stream.state.asked_resize(kind).is_some(), "it stands");
        drains(&mut stream, 3);
        assert_eq!(stream.state.take_resize_end(kind), None, "not tried again");
        assert!(stream.state.withdraw_resize(kind));
        unchanged(&mut stream, "too tight");
        assert_eq!(ledger_events(&stream), [], "nothing was created");

        let capture = LogCapture::start();
        stream.state.growth.fail_creations = u32::MAX;
        stream.ask(kind, shrink);
        stream.drain(stream.empty());
        let held = stream.drain_out_hold().len();
        assert!(held > GROWTH_RETRIES as usize, "each try took a drain");
        let end = stream.state.take_resize_end(kind);
        assert_eq!(end, Some(LightmapPoolResizeEnd::Abandoned));
        capture.assert_logged_once(Level::Warn, "planned resize from");
        drains(&mut stream, 3);
        assert!(stream.state.asked_resize(kind).is_some(), "it stands");
        assert!(stream.state.withdraw_resize(kind));
        unchanged(&mut stream, "not buildable");
        assert_eq!(ledger_events(&stream), [], "nothing was created");
        stream.assert_samples_own_texels();
    }
}

// An ask the model cannot begin ends in the first drain that lands, once and
// with nothing held: the same demand again after a misfit, and any shrink once
// no thread is left to plan one. It stands until taken back.
#[test]
fn an_ask_that_cannot_begin_ends_in_its_first_drain() {
    let test = "an_ask_that_cannot_begin_ends_in_its_first_drain";
    for kind in PoolKind::ALL {
        let Some((mut stream, _)) = scattered(test, &[]) else {
            return;
        };
        let ends_at_once = |stream: &mut Stream, end| {
            stream.state.fail_next_execute = true;
            assert!(stream.try_drain(stream.empty()).is_err());
            assert_eq!(stream.state.take_resize_end(kind), None, "undone");
            drains(stream, 1);
            assert_eq!(stream.state.take_resize_end(kind), Some(end));
            drains(stream, 3);
            assert_eq!(stream.state.take_resize_end(kind), None, "heard once");
            assert!(stream.state.withdraw_resize(kind));
        };

        let too_tight = PoolResize::Shrink(TIGHT[kind] - 1);
        stream.ask(kind, too_tight);
        stream.drain(stream.empty());
        stream.drain_out_hold();
        let misfit = LightmapPoolResizeEnd::DoesNotFit;
        assert_eq!(stream.state.take_resize_end(kind), Some(misfit));
        stream.ask(kind, PoolResize::Regrow(WIDE_OPEN[kind]));
        drains(&mut stream, 1);
        let done = Some(LightmapPoolResizeEnd::Done);
        assert_eq!(stream.state.take_resize_end(kind), done);
        for _ in 0..2 {
            stream.ask(kind, too_tight);
            ends_at_once(&mut stream, misfit);
        }

        let (parked, release) = stream.state.planner.park_later(true);
        parked.recv().expect("the worker parks");
        stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
        assert!(stream.drain(stream.empty()).held_for_resize);
        drop(release);
        assert!(stream.state.planner.wait_for_end(), "the worker panicked");
        ends_at_once(&mut stream, LightmapPoolResizeEnd::Abandoned);
        stream.assert_samples_own_texels();
    }
}

// A regrow whose generation cannot be built ends the same way, at the smaller
// size, and one that can still follows once demand falls.
#[test]
fn a_regrow_that_cannot_be_built_leaves_the_shrunk_pool_live() {
    let test = "a_regrow_that_cannot_be_built_leaves_the_shrunk_pool_live";
    let kind = PoolKind::Lightmap;
    let Some((mut stream, mut residents)) = scattered(test, &[]) else {
        return;
    };
    stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
    stream.drain(stream.empty());
    stream.drain_out_hold();
    stream.drain_out_retiring();
    assert_eq!(
        stream.state.take_resize_end(kind),
        Some(LightmapPoolResizeEnd::Done)
    );
    let before = reading(&stream);
    stream.state.growth.fail_creations = u32::MAX;
    stream.ask(kind, PoolResize::Regrow(WIDE_OPEN[kind]));
    stream.drain(stream.empty());
    assert!(!stream.state.withdraw_resize(kind), "it has begun");
    stream.drain_out_hold();
    assert_eq!(
        stream.state.take_resize_end(kind),
        Some(LightmapPoolResizeEnd::Abandoned)
    );
    assert_eq!(reading(&stream), before);
    assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);

    stream.state.growth.fail_creations = 0;
    let leaves = *residents.first().unwrap();
    let freed = stream.drain(stream.delta(vec![], vec![leaves], vec![]));
    follow(&mut residents, &freed);
    while stream.state.asked_resize(kind).is_some() {
        stream.state.settle_plan();
        stream.drain(stream.empty());
    }
    assert_eq!(
        stream.state.take_resize_end(kind),
        Some(LightmapPoolResizeEnd::Done)
    );
    assert_eq!(stream.live(kind).array_layers(), WIDE_OPEN[kind] + 1);
    stream.assert_pools_hold(&residents, PerPool::both(false));
}

// A new controller's reset lets a begun shrink go whole, its copies with it,
// and the ask, which still stands, runs to its end after.
#[test]
fn a_reset_mid_shrink_drops_it_and_the_ask_begins_again() {
    let test = "a_reset_mid_shrink_drops_it_and_the_ask_begins_again";
    let kind = PoolKind::Lightmap;
    let Some((mut stream, _)) = scattered(test, &[]) else {
        return;
    };
    let _thread = spawn_attached(&mut stream);
    stream.state.model.set_repack_copies_per_drain(2);
    stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
    while stream.state.counters().shrink_copy_commands[kind] == 0 {
        stream.drain(stream.empty());
        stream.state.settle_plan();
    }
    let table = (**stream.state.table()).clone();
    stream.generation += 1;
    let blocks: Vec<u32> = KEPT.collect();
    let targets = blocks.iter().map(|&block| mandatory(block)).collect();
    let mut residents = std::collections::BTreeSet::new();
    let outcome = stream.drain(stream.reset(targets, stream.pairs(&blocks)));
    follow(&mut residents, &outcome);
    assert!(!outcome.held);
    assert_eq!(stream.state.take_resize_end(kind), None, "still open");
    assert_eq!(**stream.state.table(), table, "the live one stands");
    assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);
    while stream.state.counters().shrinks[kind] == 0 {
        stream.state.settle_plan();
        let outcome = stream.drain(stream.empty());
        follow(&mut residents, &outcome);
    }
    let created =
        |event: &(PoolKind, GenerationEvent)| matches!(event.1, GenerationEvent::Created { .. });
    let events = ledger_events(&stream);
    assert_eq!(events.iter().filter(|event| created(event)).count(), 2);
    assert!(residents.iter().copied().eq(KEPT));
    let fresh = PerPool::from_fn(|of| of == kind);
    stream.assert_pools_hold(&residents, fresh);
}

// A pool weighs the growth its level needs ahead of the resize asked of it.
// The figure is what the growth creates; begun, the pool has nothing left to
// weigh.
#[test]
fn the_step_a_pool_weighs_first_is_the_growth_its_level_needs() {
    let test = "the_step_a_pool_weighs_first_is_the_growth_its_level_needs";
    const LIVE: u32 = 2;
    let kind = PoolKind::Lightmap;
    let Some(mut stream) = full_pool(test, LIVE) else {
        return;
    };
    stream.state.model.plan_off_thread();
    stream.state.hold_growth(GrowthHold::OnceBegun);
    stream.state.permit_growth(false);
    stream.state.permit_resize(false);
    stream.ask(kind, PoolResize::Regrow(LIVE + 1));
    stream.drain(stream.empty());
    let asked = stream.state.next_step(kind).expect("the regrow");
    assert!(matches!(asked.cause, LightmapPoolStepCause::Resize(_)));
    assert_eq!(asked.to_layers, LIVE + 1);

    stream.drain(stream.delta(vec![mandatory(LIVE)], vec![], stream.pairs(&[LIVE])));
    stream.drain_out_hold();
    let need = stream.state.next_step(kind).expect("the growth");
    assert_eq!(need.cause, LightmapPoolStepCause::NeedGrowth);
    assert_eq!((need.table_bytes, need.staging_bytes), (0, 0));
    assert_eq!(need.transient_bytes(), need.generation_bytes);

    stream.state.permit_growth(true);
    stream.drain(stream.waiters(&[LIVE]));
    assert_eq!(stream.state.next_step(kind), None, "begun");
    stream.state.settle_plan();
    stream.drain(stream.empty());
    let growing = stream.state.counters().growing_pool_bytes[kind];
    assert_eq!(growing, need.generation_bytes);
}
