// GPU proofs of a planned shrink and the regrow after it: every resident texel carried whole through the table the GPU holds, the rest zero, the work of each drain bounded, and both generations on the ledger while they exist.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_memory::Lifetime;
use postretro_render_cpu::lightmap_pool::PoolResize;
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

use super::super::{LightmapPoolResizeEnd, LightmapPoolStepCause};
use super::growth_spread::{flush_upload_thread, ledger_events, spawn_attached};
use super::resize_fixtures::*;
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_test_harness::live_label_bytes;
use crate::render::level_pool_zeroing_tests::{assert_layers_zeroed, take_zeroed};
use crate::render::uploads::stream_landing::LandingPolicy;

const COPIES: usize = 3;

/// Give back the staging of every batch submitted so far: drains here follow
/// each other faster than any frame does, and would run ahead of the GPU.
fn return_staging(device: &GpuDevice) {
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the GPU finishes its queue");
}

// The pair the shrink's own drain places is still out when the hold opens, and
// lands first. The band the smaller pool has no room for leaves a bounded
// count a drain, nothing else does, and nothing installs. Blocks copy a bounded
// count a drain and layers zero a bounded count a job, while every block still
// resident samples its own texels from the old pool. At each swap the new pool
// holds every resident texel where the new table says, and nothing else.
#[test]
fn a_shrink_and_its_regrow_carry_every_resident_texel_whole() {
    let test = "a_shrink_and_its_regrow_carry_every_resident_texel_whole";
    for kind in PoolKind::ALL {
        let band_blocks: Vec<u32> = BAND.collect();
        let Some((mut stream, mut residents)) = scattered(test, &band_blocks) else {
            return;
        };
        stream.state.model.set_repack_copies_per_drain(COPIES);
        stream.state.model.set_shrink_evictions_per_drain(1);
        stream
            .state
            .set_landing_policy(LandingPolicy::FixedCount(2));
        let mut views = PlannedViews::new(&stream);
        let was = stream.live(kind).clone();

        stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
        let batch = stream.delta(vec![], vec![], vec![stream.prepared(LAST)]);
        let opened = views.drain(&mut stream, batch);
        assert!(opened.held && opened.held_for_resize);
        assert_eq!(opened.placed, vec![LAST]);
        assert!(stream.state.stream_out(), "its batch is out");

        let (mut copied, mut evicting) = (0, 0);
        while stream.state.model().level_held() {
            stream.state.settle_plan();
            let zeroed = stream.state.counters().growth_layers_zeroed[kind];
            let batch = stream.empty();
            let outcome = views.drain(&mut stream, batch);
            follow(&mut residents, &outcome);
            let plan = stream.state.model().plan();
            assert!(plan.uploads.is_empty() && plan.evicted.len() <= 1);
            evicting += plan.evicted.len();
            let pool = &plan.pools[kind];
            let copies = pool.shrink_slice.as_ref().map_or(0, |s| s.copies.len());
            assert!(copies <= COPIES, "{copies} copies");
            assert_eq!(stream.state.drain_work().repack_copies, copies);
            copied += copies as u64;
            stream.state.settle_plan();
            let zeroed = stream.state.counters().growth_layers_zeroed[kind] - zeroed;
            assert!(zeroed <= u64::from(streaming_gpu_limits().growth_layers_per_drain));
        }
        assert!(evicting > 0 && residents.contains(&LAST));
        assert!(residents.iter().copied().filter(|b| *b < 12).eq(KEPT));
        assert_eq!(stream.state.model().live_layers(kind), TIGHT[kind]);
        assert_eq!(stream.live(kind).array_layers(), TIGHT[kind] + 1);
        let fresh = PerPool::from_fn(|of| of == kind);
        stream.assert_pools_hold(&residents, fresh);
        let counters = stream.state.counters();
        assert_eq!(counters.shrink_copy_commands[kind], copied);
        let zeroed = u64::from(TIGHT[kind] + 1);
        assert_eq!(counters.growth_layers_zeroed[kind], zeroed, "every layer");
        assert_eq!((counters.shrinks[kind], counters.growths[kind]), (1, 0));
        assert_eq!(
            stream.state.take_resize_end(kind),
            Some(LightmapPoolResizeEnd::Done)
        );
        for (old, new) in was.all().zip(stream.live(kind).all()) {
            assert_ne!(old, new);
        }

        stream.drain_out_retiring();
        let shrunk_table = stream.table();
        stream.ask(kind, PoolResize::Regrow(WIDE_OPEN[kind]));
        let mut views = PlannedViews::new(&stream);
        let batch = stream.empty();
        assert!(views.drain(&mut stream, batch).held_for_resize);
        while stream.state.model().level_held() {
            stream.state.settle_plan();
            let batch = stream.empty();
            let outcome = views.drain(&mut stream, batch);
            assert!(!outcome.pool[kind].grew, "no demand outgrew the pool");
        }
        assert_eq!(stream.live(kind).array_layers(), WIDE_OPEN[kind] + 1);
        assert_eq!(stream.table(), shrunk_table, "a regrow keeps every address");
        stream.assert_pools_hold(&residents, fresh);
        let counters = stream.state.counters();
        assert_eq!((counters.regrows[kind], counters.growths[kind]), (1, 0));
        assert_eq!(
            stream.state.take_resize_end(kind),
            Some(LightmapPoolResizeEnd::Done)
        );
    }
}

// Demand changes while a shrink copies: the level takes no target or pair until
// the swap, and nothing leaves or installs. The first drain after it applies
// both. What the smaller pool then has no room for is a growth of its own, once
// the old generation is gone, and the resize charged no install.
#[test]
fn demand_that_changes_mid_shrink_applies_after_the_swap_and_grows_in_its_turn() {
    let test = "demand_that_changes_mid_shrink_applies_after_the_swap_and_grows_in_its_turn";
    // `ARRIVES` fits where `LEAVES` was; `NEEDS` fits only a larger pool.
    const LEAVES: u32 = 4;
    const ARRIVES: u32 = 14;
    const NEEDS: u32 = 13;
    let kind = PoolKind::Lightmap;
    let Some((mut stream, mut residents)) = scattered(test, &[]) else {
        return;
    };
    stream.state.model.set_repack_copies_per_drain(2);
    let installs = stream.state.counters().installs;
    let changed = |stream: &Stream| {
        stream.delta(
            vec![mandatory(ARRIVES)],
            vec![LEAVES],
            stream.pairs(&[ARRIVES]),
        )
    };
    stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
    while stream.state.counters().shrink_copy_commands[kind] == 0 {
        stream.drain(stream.empty());
        stream.state.settle_plan();
    }
    let table = stream.table();
    while stream.state.model().level_held() {
        assert!(stream.try_drain(changed(&stream)).is_err(), "held");
        assert_eq!(stream.table(), table, "the live table stands");
        let outcome = stream.drain(stream.empty());
        assert!(outcome.installed.is_empty() && outcome.evicted.is_empty());
        stream.state.settle_plan();
    }
    assert_eq!(stream.state.counters().shrinks[kind], 1);
    assert_eq!(stream.state.counters().installs, installs);

    let first = stream.drain(changed(&stream));
    assert_eq!(first.installed, [ARRIVES]);
    assert_eq!(first.evicted, [LEAVES]);
    follow(&mut residents, &first);
    let need = stream.delta(vec![mandatory(NEEDS)], vec![], stream.pairs(&[NEEDS]));
    follow(&mut residents, &stream.drain(need));
    for drains in 0.. {
        if residents.contains(&NEEDS) {
            break;
        }
        assert!(drains < 64, "the growth takes its turn");
        let device = &stream.ctx.device;
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        stream.state.settle_plan();
        let batch = match stream.state.model().level_held() {
            true => stream.empty(),
            false => stream.waiters(&[NEEDS]),
        };
        follow(&mut residents, &stream.drain(batch));
    }
    let counters = stream.state.counters();
    assert_eq!((counters.growths[kind], counters.regrows[kind]), (1, 0));
    assert!(stream.state.model().live_layers(kind) > TIGHT[kind]);
    stream.assert_pools_hold(&residents, PerPool::both(false));
    stream.assert_samples_own_texels();
}

const POOLS: [&str; 3] = [
    "Lightmap Irradiance Pool",
    "Lightmap Direction Pool",
    "Shadowmask Pool",
];
const TABLE: [&str; 1] = ["Lightmap Block Table (streamed)"];

// What the step said it would create is what the ledger gains when the
// generation arrives: the smaller pool, and a second block table. The swap
// relabels what it replaced, both parts, and they leave when their submitted
// work is done, on the upload thread, before the pool's next size change may
// begin. The slices stage nothing new.
#[test]
fn both_generations_and_both_tables_stand_on_the_ledger_until_the_old_ones_drop() {
    let test = "both_generations_and_both_tables_stand_on_the_ledger_until_the_old_ones_drop";
    for kind in PoolKind::ALL {
        let Some((mut stream, _)) = scattered(test, &[]) else {
            return;
        };
        let thread = spawn_attached(&mut stream);
        let device = stream.ctx.device.clone();
        let held = |lifetime| {
            [&POOLS[..], &TABLE[..]].map(|labels| live_label_bytes(&device, lifetime, labels))
        };
        let [pools, table] = held(None);
        let staging = stream.state.staging_buffers_created();

        stream.state.permit_resize(false);
        stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
        stream.drain(stream.empty());
        let step = stream.state.next_step(kind).expect("asked, not begun");
        assert!(matches!(step.cause, LightmapPoolStepCause::Resize(_)));
        assert_eq!(
            (step.from_layers, step.to_layers),
            (WIDE_OPEN[kind], TIGHT[kind])
        );
        assert_eq!(held(None), [pools, table], "weighed before anything");
        stream.state.permit_resize(true);
        stream.drain(stream.empty());
        while stream.state.counters().growing_pool_bytes[kind] == 0 {
            return_staging(&device);
            stream.state.settle_plan();
            stream.drain(stream.empty());
        }
        assert_eq!(
            held(None),
            [pools + step.generation_bytes, table + step.table_bytes]
        );
        assert_eq!(step.table_bytes, table, "a table of the same size");
        assert!(table > 0 && step.staging_bytes >= table);
        assert_eq!(
            step.transient_bytes(),
            step.generation_bytes + step.table_bytes,
            "the shared staging is counted apart"
        );
        assert_eq!(held(Some(Lifetime::Retiring)), [0, 0]);
        assert_eq!(stream.state.next_step(kind), None, "begun");

        while stream.state.counters().shrinks[kind] == 0 {
            return_staging(&device);
            stream.state.settle_plan();
            stream.drain(stream.empty());
        }
        let done = stream
            .state
            .retiring_pool_mut(kind)
            .expect("the old generation retires")
            .hold_completion();
        let [old, old_table] = held(Some(Lifetime::Retiring));
        assert_eq!(old + old_table, step.retired_bytes);
        assert_eq!(old_table, table);
        assert_eq!(stream.state.staging_buffers_created(), staging);

        stream.ask(kind, PoolResize::Regrow(WIDE_OPEN[kind]));
        for _ in 0..3 {
            assert!(!stream.drain(stream.empty()).held, "behind the old one");
        }
        let regrow = stream.state.next_step(kind).expect("it waits");
        assert_eq!((regrow.table_bytes, regrow.staging_bytes), (0, 0));
        done.store(true, Ordering::Release);
        stream.state.permit_resize(false);
        stream.drain(stream.empty());
        flush_upload_thread(&thread);
        assert_eq!(held(Some(Lifetime::Retiring)), [0, 0]);
        assert_eq!(
            held(None),
            [pools + step.generation_bytes - old, table],
            "the smaller pool and one table"
        );
        assert_eq!(ledger_events(&stream).len(), 2, "created, and dropped");

        stream.state.permit_resize(true);
        stream.drain(stream.empty());
        stream.drain_out_hold();
        assert_eq!(
            held(None),
            [
                pools + step.generation_bytes - old + regrow.generation_bytes,
                table
            ]
        );
        drop(stream);
        flush_upload_thread(&thread);
    }
}

// A shrink's blocks cover parts of layers, so its generation is zeroed whole
// before any lands: every layer of every texture, the spare's among them, by
// explicit writes and not by the device's own clear at first use.
#[test]
fn every_layer_of_a_shrinks_generation_is_zeroed_before_its_copies() {
    let test = "every_layer_of_a_shrinks_generation_is_zeroed_before_its_copies";
    for kind in PoolKind::ALL {
        let Some((mut stream, _)) = scattered(test, &[]) else {
            return;
        };
        let thread = spawn_attached(&mut stream);
        let _ = take_zeroed(&thread);
        stream.ask(kind, PoolResize::Shrink(TIGHT[kind]));
        while stream.state.counters().shrink_copy_commands[kind] == 0 {
            stream.state.settle_plan();
            stream.drain(stream.empty());
        }
        let zeroed = take_zeroed(&thread);
        stream.drain_out_hold();
        assert_eq!(stream.live(kind).array_layers(), TIGHT[kind] + 1);
        for texture in stream.live(kind).all() {
            assert_layers_zeroed(&zeroed, texture);
        }
    }
}
