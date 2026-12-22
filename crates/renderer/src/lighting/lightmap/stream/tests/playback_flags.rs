// GPU proofs of the drain facts camera-route playback records per frame: a
// cold drain made its staging pool create a buffer, a growth drain grew a
// pool and copied its live layers, and a repack ran downward or compacted
// with the copies it planned, or a compaction found no copy order. Read
// through the counters the renderer hands playback.
// See: context/lib/rendering_pipeline.md §12, §4 (Lightmap cell-block residency)

use postretro_render_cpu::lightmap_pool::RepackKind;

use super::*;
use crate::render::{LightmapStreamCounters, PlaybackDrainCounters, PlaybackPoolCounters};

fn counters(stream: &Stream) -> PlaybackDrainCounters {
    PlaybackDrainCounters::of_parts(
        Some((
            stream.state.staging_buffers_created(),
            stream.state.counters(),
        )),
        None,
        None,
        Default::default(),
        None,
    )
}

/// Lets the drain's staging buffer return to its pool.
fn settle(stream: &Stream) {
    stream
        .ctx
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll stream test device");
}

#[test]
fn a_drain_creating_staging_is_cold_and_one_reusing_it_or_a_frame_upload_is_not() {
    let Some(mut stream) = Stream::new(
        "a_drain_creating_staging_is_cold_and_one_reusing_it_or_a_frame_upload_is_not",
        &[(128, 128), (128, 128)],
        1,
    ) else {
        return;
    };
    let before = counters(&stream);
    let outcome = stream.drain(stream.reset(vec![mandatory(0)], vec![stream.prepared(0)]));
    assert_eq!(outcome.installed, vec![0]);
    let first = counters(&stream);
    assert!(
        first.lightmap_cold_since(before),
        "the first drain creates staging"
    );
    assert!(!first.sh_cold_since(before), "no SH pool in this level");
    settle(&stream);

    let outcome = stream.drain(stream.delta(vec![mandatory(1)], vec![], vec![stream.prepared(1)]));
    assert_eq!(outcome.installed, vec![1]);
    let second = counters(&stream);
    assert!(
        !second.lightmap_cold_since(first),
        "a drain of the same size reuses the pooled buffer"
    );
    settle(&stream);

    // A per-frame upload draws on the upload queue's own pool: it may create
    // a buffer there, never in a drain's pool.
    let target = stream.ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frame upload target"),
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let frame_pool_before = stream.queue.pool_counts().1;
    stream.queue.write_buffer(&target, 0, &[7u8; 256]);
    stream.queue.submit(std::iter::empty());
    assert!(
        stream.queue.pool_counts().1 > frame_pool_before,
        "the per-frame upload created a buffer in its own pool"
    );
    assert_eq!(counters(&stream), second, "no drain counter moved");
}

// A level install warms the pool, so even the first drain stages into a
// pooled buffer and reads warm.
#[test]
fn a_warmed_stream_s_first_drains_create_no_staging() {
    let Some(mut stream) = Stream::new(
        "a_warmed_stream_s_first_drains_create_no_staging",
        &[(128, 128), (128, 128)],
        1,
    ) else {
        return;
    };
    stream.state.warm_staging(&stream.ctx.device);
    let warmed = counters(&stream);
    assert_eq!(
        stream.state.staging_buffers_created(),
        super::super::WARM_STAGING_BUFFERS as u64
    );
    let outcome = stream.drain(stream.reset(vec![mandatory(0)], vec![stream.prepared(0)]));
    assert_eq!(outcome.installed, vec![0]);
    let first = counters(&stream);
    assert!(!first.lightmap_cold_since(warmed), "the first drain reuses");
    let outcome = stream.drain(stream.delta(vec![mandatory(1)], vec![], vec![stream.prepared(1)]));
    assert_eq!(outcome.installed, vec![1]);
    assert!(
        !counters(&stream).lightmap_cold_since(first),
        "a second drain also reuses a pooled buffer"
    );
}

// The production install path warms the pool itself: a level built through
// `LightmapResources::new` holds its warm set before any drain runs.
#[test]
fn a_streamed_level_install_warms_its_staging_pool() {
    let Some(ctx) = bc_gpu_or_skip("a_streamed_level_install_warms_its_staging_pool") else {
        return;
    };
    let level = fixture(&[(128, 128)]);
    let resources = sized_resources(&ctx, &level, mask_holds_every_plane(&level, 1), 0);
    assert_eq!(
        resources.stream_staging_buffers_created(),
        Some(super::super::WARM_STAGING_BUFFERS as u64)
    );
}

#[test]
fn a_drain_that_grows_the_lightmap_pool_flags_growth_and_its_copied_layers_and_one_that_fits_does_not()
 {
    let Some(mut stream) = Stream::new(
        "a_drain_that_grows_the_lightmap_pool_flags_growth_and_its_copied_layers_and_one_that_fits_does_not",
        &[(WIDE, 1100), (WIDE, 1200)],
        1,
    ) else {
        return;
    };
    let before = counters(&stream);
    stream.drain(stream.reset(vec![mandatory(0)], vec![stream.prepared(0)]));
    let fitted = counters(&stream);
    let work = fitted.lightmap_pool.since(before.lightmap_pool);
    assert_eq!(work.growths, 0, "block 0 fits the first layer");
    assert_eq!(work.growth_layers_copied, 0);
    assert_eq!(fitted.mask_pool.since(before.mask_pool).growths, 0);

    // The drain that asks for the generation flags no growth: nothing is
    // created, copied or zeroed on it.
    let outcome = stream.drain(stream.delta(vec![mandatory(1)], vec![], vec![stream.prepared(1)]));
    assert!(!outcome.pool.lightmap.grew && outcome.held);
    let asked = counters(&stream);
    let work = asked.lightmap_pool.since(fitted.lightmap_pool);
    assert_eq!(
        (
            work.growths,
            work.growth_layers_copied,
            work.growth_layers_zeroed
        ),
        (0, 0, 0)
    );
    assert_eq!(work.repacks, 0, "growth comes after every repack failed");

    // The swap's drain flags the growth and the live layer its slice copied,
    // and reads the layers the upload thread zeroed.
    let swap = stream
        .drain_out_hold()
        .pop()
        .expect("the growth held the level");
    assert!(swap.pool.lightmap.grew);
    let grown = counters(&stream);
    let work = grown.lightmap_pool.since(asked.lightmap_pool);
    assert_eq!(work.growths, 1, "block 1 needs a second layer");
    assert_eq!(
        work.growth_layers_copied, 1,
        "the one live layer copies into the new generation"
    );
    assert_eq!(work.growth_layers_zeroed, 2, "the new layer and the spare");
    assert_eq!(
        grown.mask_pool.since(fitted.mask_pool),
        PlaybackPoolCounters::default(),
        "the mask pool holds every plane from the start"
    );
}

// A downward repack reads as a repack and no compaction, with the copies its
// plan recorded.
#[test]
fn a_drain_that_repacks_downward_counts_its_repack_and_copies() {
    let Some(mut stream) = Stream::new(
        "a_drain_that_repacks_downward_counts_its_repack_and_copies",
        &FRAGMENTED,
        1,
    ) else {
        return;
    };
    fragmented_single_layer(&mut stream);
    let before = counters(&stream);
    let outcome = stream.drain(stream.delta(vec![mandatory(2)], vec![0], vec![stream.prepared(2)]));
    assert!(outcome.pool.lightmap.repacked);
    let plan = stream.state.model().plan();
    assert!(matches!(
        plan.pools.lightmap.repack,
        Some(RepackKind::Downward)
    ));
    let work = counters(&stream).lightmap_pool.since(before.lightmap_pool);
    assert_eq!((work.repacks, work.compactions), (1, 0));
    assert_eq!(work.repack_copies, plan.pools.lightmap.copies.len() as u64);
    assert!(work.repack_copies > 0);
    assert_eq!((work.growths, work.growth_layers_copied), (0, 0));
}

// Two half-full one-shelf layers that no downward pass can open for a third
// block: the tall 1024s share a layer and the 640s join the arrival, which
// takes a compaction. The counts read off the drain's counters as playback
// reads them.
#[test]
fn a_drain_that_compacts_counts_a_compaction_and_its_copies() {
    let Some(mut stream) = Stream::new(
        "a_drain_that_compacts_counts_a_compaction_and_its_copies",
        &[
            (1024, 1100),
            (640, 1100),
            (1024, 1100),
            (640, 1100),
            (768, 1100),
        ],
        2,
    ) else {
        return;
    };
    let ready = vec![stream.prepared(0), stream.prepared(1)];
    stream.drain(stream.reset(vec![mandatory(0), mandatory(1)], ready));
    let ready = vec![stream.prepared(2), stream.prepared(3)];
    stream.drain(stream.delta(vec![mandatory(2), mandatory(3)], vec![], ready));
    let model = stream.state.model();
    assert_eq!(model.pool(PoolKind::Lightmap).layers(), 2);
    assert_ne!(
        model.placement(0).map(|half| half.layer),
        model.placement(2).map(|half| half.layer),
        "the 1024s start on different layers"
    );

    let before = counters(&stream);
    let outcome = stream.drain(stream.delta(vec![mandatory(4)], vec![], vec![stream.prepared(4)]));
    assert_eq!(outcome.installed, vec![4]);
    assert!(outcome.pool.lightmap.repacked && !outcome.pool.lightmap.grew);
    let plan = stream.state.model().plan();
    assert!(matches!(
        plan.pools.lightmap.repack,
        Some(RepackKind::Compaction(_))
    ));
    let work = counters(&stream).lightmap_pool.since(before.lightmap_pool);
    assert_eq!((work.repacks, work.compactions), (1, 1));
    assert_eq!(work.repack_copies, plan.pools.lightmap.copies.len() as u64);
    assert!(work.repack_copies > 0);
    assert_eq!((work.growths, work.growth_layers_copied), (0, 0));
    stream.assert_samples_own_texels();
}

// A compaction that finds no copy order spends the planner's whole search and
// leaves no repack kind behind, so playback reads it off the stream's own
// rollback count, per pool, and only for the frame whose drain rolled back.
// The stream's drain counting that rollback is the policy's (`compaction.rs`);
// no small streamed fixture reaches it.
#[test]
fn a_compaction_with_no_copy_order_reads_through_to_its_pools_playback_counters() {
    let stream = |lightmap, mask| LightmapStreamCounters {
        compaction_rollbacks: PerPool { lightmap, mask },
        compactions: PerPool {
            lightmap: 2,
            mask: 0,
        },
        ..LightmapStreamCounters::default()
    };
    let before = PlaybackDrainCounters::of_parts(
        Some((0, stream(1, 0))),
        None,
        None,
        Default::default(),
        None,
    );
    let after = PlaybackDrainCounters::of_parts(
        Some((0, stream(1, 1))),
        None,
        None,
        Default::default(),
        None,
    );
    assert_eq!(after.mask_pool.compaction_rollbacks, 1);
    assert_eq!(after.lightmap_pool.compaction_rollbacks, 1);
    assert_eq!(after.lightmap_pool.compactions, 2);
    let mask = after.mask_pool.since(before.mask_pool);
    assert_eq!((mask.compaction_rollbacks, mask.compactions), (1, 0));
    assert_eq!(
        after.lightmap_pool.since(before.lightmap_pool),
        PlaybackPoolCounters::default(),
        "the lightmap pool's rollback was an earlier frame's"
    );
}
