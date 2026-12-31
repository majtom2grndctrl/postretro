// GPU proofs of the streamed lightmap and mask pools, each read back through
// the real block table and WGSL helpers. This file holds the shared streamed
// level; each proof sits in a module under `tests/`.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Intentional exception to testing_guide.md §3 "No GPU context in tests", as
// in `pool_sample_test`, whose harness these reuse: set
// `POSTRETRO_REQUIRE_GPU` to make a missing adapter fail instead of skip.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use log::Level;
use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
use postretro_level_loader::{
    GpuLightingPayloads, LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome,
    LightmapTarget, PreparedLightmapBlock,
};
use postretro_render_cpu::lightmap_pool::{
    BlockTableEntry, PerPool, PlanePresence, PoolDemand, PoolKind,
};
use postretro_test_log_capture::LogCapture;

use super::super::bound_draw_harness::draw_probes;
use super::super::pool_sample_harness::{
    BoundLightmap, Probe, ProbeResult, SCALE, assert_near, direction_texel, expected_texel,
    irradiance_texel, mask_byte, resident_probe, run_probes,
};
use super::super::test_fixtures::{BlockFixture, FixtureTexels, block_fixture, pool_sizing};
use super::super::{
    LightmapResources, StaticPool, StreamingPoolPlan, animated_block_table_bytes,
    bind_group_layout, block_table_bind_group_layout,
};
use super::{LightmapResidencyDrainError, LightmapStreamState};
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};

mod creation_zeroing;
mod first_generation;
mod frame_budget;
mod growth_give_up;
mod growth_spread;
mod growth_wait;
mod leftover;
mod level_price;
mod mask_states;
mod memory_rows;
mod pairs_and_generations;
#[cfg(feature = "dev-tools")]
mod playback_flags;
mod reload;
mod repack_and_growth;
mod reset_spread;
mod resize_ends;
mod resize_fixtures;
mod resize_random;
mod resize_reached;
mod resize_rebind;
mod resize_restore;
mod resize_texels;
mod spread;
mod stream_landing;
mod stream_slices;
mod two_pools;
mod upload_order;
mod worker_plan;

const TAG: [u8; 32] = [7; 32];

/// Blocks wider than half a layer never share a shelf, so these extents
/// force the shelf layouts each test names without megabyte-wide payloads.
const WIDE: u32 = 1028;

fn mandatory(block: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Mandatory,
        lead: 0,
    }
}

fn band(block: u32, lead: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Band,
        lead,
    }
}

fn fixture(extents: &[(u32, u32)]) -> BlockFixture {
    block_fixture(
        extents,
        SCALE,
        &FixtureTexels {
            irradiance: &irradiance_texel,
            direction: &direction_texel,
            shadowmask: Some(&mask_byte),
        },
    )
}

/// `lightmap` layers, and a mask pool with room for every plane of `fixture`,
/// so it never grows or repacks beside the lightmap pool a test proves.
fn mask_holds_every_plane(fixture: &BlockFixture, lightmap: u32) -> PerPool<u32> {
    let mask = PoolDemand::of_indices(&fixture.index, fixture.shadowmask.as_ref())
        .all_resident(LIGHTMAP_POOL_LAYER_EDGE)
        .expect("fixture blocks fit a layer")
        .mask;
    PerPool { lightmap, mask }
}

fn plan(
    ctx: &GpuCtx,
    fixture: &BlockFixture,
    layers: PerPool<u32>,
    max_layers: u32,
) -> StreamingPoolPlan {
    let demand = PoolDemand::of_indices(&fixture.index, fixture.shadowmask.as_ref());
    StreamingPoolPlan {
        header: fixture.index.header,
        sizing: pool_sizing(&fixture.index.header, &demand),
        demand,
        content_tag: TAG,
        first_generation_layers: layers,
        whole_map_bound: layers,
        max_array_layers: max_layers.min(ctx.device.limits().max_texture_array_layers),
    }
}

fn read_buffer(ctx: &GpuCtx, buffer: &wgpu::Buffer) -> Vec<u8> {
    let readback = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("stream test readback"),
        size: buffer.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &readback, 0, buffer.size());
    ctx.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| {
        result.expect("map stream test readback")
    });
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll stream test device");
    let bytes = slice
        .get_mapped_range()
        .expect("buffer mapped for readback")
        .to_vec();
    readback.unmap();
    bytes
}

/// A `LightmapResources` over `fixture` and `pool`, as level install builds it.
fn level_resources(
    ctx: &GpuCtx,
    fixture: &BlockFixture,
    pool: &StaticPool,
    payloads: GpuLightingPayloads,
    floor: u64,
) -> LightmapResources {
    let animated = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("stream test animated placeholder"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = animated.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let mut resources = LightmapResources::new(
        &ctx.device,
        &ctx.queue,
        Some(&fixture.index),
        fixture.shadowmask.as_ref(),
        pool,
        payloads,
        &bind_group_layout(&ctx.device),
        &block_table_bind_group_layout(&ctx.device),
        &view,
        &view,
        &animated_block_table_bytes(None).expect("the empty table always builds"),
        &crate::render::gpu_create::GpuCreate::new_buffer(
            &ctx.device,
            &wgpu::BufferDescriptor {
                label: Some("Test Emissive Volume Table"),
                size: postretro_render_cpu::emissive_volume::GLOW_TABLE_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            },
        ),
        floor,
    );
    // These proofs execute a chain in the drain that plans it, and place
    // whole batches.
    if let Some(stream) = resources.stream.as_mut() {
        stream.model.plan_in_drain();
        stream.model.lift_drain_budget();
    }
    resources
}

/// A streamed `LightmapResources` over `fixture`, each pool at `layers`.
fn sized_resources(
    ctx: &GpuCtx,
    fixture: &BlockFixture,
    layers: PerPool<u32>,
    floor: u64,
) -> LightmapResources {
    let pool = StaticPool::Streaming(plan(ctx, fixture, layers, u32::MAX));
    level_resources(ctx, fixture, &pool, GpuLightingPayloads::default(), floor)
}

fn prepared(fixture: &BlockFixture, generation: u64, block: u32) -> PreparedLightmapBlock {
    PreparedLightmapBlock {
        generation,
        content_tag: TAG,
        block,
        payload: fixture.payloads[block as usize].clone(),
    }
}

fn batch(
    generation: u64,
    reset: Option<Vec<LightmapTarget>>,
    set: Vec<LightmapTarget>,
    ready: Vec<PreparedLightmapBlock>,
) -> LightmapDrainBatch {
    LightmapDrainBatch {
        generation,
        content_tag: TAG,
        target_reset: reset,
        target_set: set,
        ready,
        ..LightmapDrainBatch::default()
    }
}

/// The first batch after a hold: `ready`, every pair of it a waiter.
fn waiter_batch(generation: u64, ready: Vec<PreparedLightmapBlock>) -> LightmapDrainBatch {
    LightmapDrainBatch {
        waiters: ready.iter().map(|prepared| prepared.block).collect(),
        ..batch(generation, None, vec![], ready)
    }
}

/// Drain `resources`' held batches until the level holds no more, waiting
/// out each chain and growth job first. Returns each held drain's outcome
/// and whether its meter changed, the last one's included.
fn drain_out_resources_hold(
    ctx: &GpuCtx,
    queue: &crate::render::uploads::UploadQueue,
    resources: &mut LightmapResources,
    generation: u64,
) -> Vec<(LightmapDrainOutcome, bool)> {
    let mut outcomes = Vec::new();
    while resources
        .stream_state()
        .is_some_and(|stream| stream.model().level_held())
    {
        resources.settle_stream_plan();
        let held = batch(generation, None, vec![], vec![]);
        outcomes.push(
            resources
                .drain_streaming(&ctx.device, queue, held)
                .expect("a held drain succeeds"),
        );
    }
    outcomes
}

/// One streamed level on a real device: the state under test, and the
/// fixture its drain batches clone payloads from.
struct Stream {
    ctx: GpuCtx,
    queue: crate::render::uploads::UploadQueue,
    fixture: BlockFixture,
    state: LightmapStreamState,
    generation: u64,
}

impl Stream {
    fn new(test: &str, extents: &[(u32, u32)], layers: u32) -> Option<Self> {
        let fixture = fixture(extents);
        let layers = mask_holds_every_plane(&fixture, layers);
        Self::with_fixture(test, fixture, layers, u32::MAX)
    }

    /// Each pool's first generation sized apart, within `max_layers` array
    /// layers.
    fn sized(
        test: &str,
        extents: &[(u32, u32)],
        layers: PerPool<u32>,
        max_layers: u32,
    ) -> Option<Self> {
        Self::with_fixture(test, fixture(extents), layers, max_layers)
    }

    fn with_fixture(
        test: &str,
        fixture: BlockFixture,
        layers: PerPool<u32>,
        max_layers: u32,
    ) -> Option<Self> {
        let ctx = bc_gpu_or_skip(test)?;
        let mut state = LightmapStreamState::new(
            &ctx.device,
            &ctx.queue,
            &plan(&ctx, &fixture, layers, max_layers),
            0,
        );
        // These proofs execute a chain in the drain that plans it; the
        // worker's own proofs (`worker_plan`) switch it back on. They place
        // whole batches: the frame budget's proofs set their own limits.
        state.model.plan_in_drain();
        state.model.lift_drain_budget();
        let queue = crate::render::uploads::UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        Some(Self {
            ctx,
            queue,
            fixture,
            state,
            generation: 1,
        })
    }

    fn prepared(&self, block: u32) -> PreparedLightmapBlock {
        PreparedLightmapBlock {
            generation: self.generation,
            content_tag: TAG,
            block,
            payload: self.fixture.payloads[block as usize].clone(),
        }
    }

    /// The first drain of the generation: a target reset.
    fn reset(
        &self,
        targets: Vec<LightmapTarget>,
        ready: Vec<PreparedLightmapBlock>,
    ) -> LightmapDrainBatch {
        LightmapDrainBatch {
            generation: self.generation,
            content_tag: TAG,
            target_reset: Some(targets),
            ready,
            ..LightmapDrainBatch::default()
        }
    }

    fn delta(
        &self,
        set: Vec<LightmapTarget>,
        remove: Vec<u32>,
        ready: Vec<PreparedLightmapBlock>,
    ) -> LightmapDrainBatch {
        LightmapDrainBatch {
            generation: self.generation,
            content_tag: TAG,
            target_set: set,
            target_remove: remove,
            ready,
            ..LightmapDrainBatch::default()
        }
    }

    fn try_drain(
        &mut self,
        batch: LightmapDrainBatch,
    ) -> Result<LightmapDrainOutcome, LightmapResidencyDrainError> {
        self.state
            .drain(&self.ctx.device, &self.queue, batch)
            .map(|(outcome, _)| outcome)
    }

    fn drain(&mut self, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        self.try_drain(batch).expect("drain must succeed")
    }

    /// Drain held batches until the level holds no more, waiting out each
    /// chain and each upload-thread growth job first (a handshake, never a
    /// clock). Returns each held drain's outcome, the last one's included.
    fn drain_out_hold(&mut self) -> Vec<LightmapDrainOutcome> {
        let mut outcomes = Vec::new();
        while self.state.model().level_held() {
            self.state.settle_plan();
            if self.state.waits_on_failed_job() {
                self.end_frame();
            }
            let batch = self.delta(Vec::new(), Vec::new(), Vec::new());
            outcomes.push(self.drain(batch));
        }
        outcomes
    }

    /// A frame's end, and all its GPU work done: what was dropped before it
    /// leaves the ledger.
    fn end_frame(&self) {
        self.queue.flush_skipped_frame();
        self.queue.complete_frame();
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll stream test device");
    }

    /// The first batch after a hold: the pairs it handed back ride again,
    /// uncharged.
    fn waiters(&self, blocks: &[u32]) -> LightmapDrainBatch {
        LightmapDrainBatch {
            generation: self.generation,
            content_tag: TAG,
            ready: blocks.iter().map(|&block| self.prepared(block)).collect(),
            waiters: blocks.to_vec(),
            ..LightmapDrainBatch::default()
        }
    }

    fn table(&self) -> Vec<u8> {
        read_buffer(&self.ctx, self.state.table())
    }

    /// The GPU table equals the model's, every resident block samples its
    /// own texels (edges and interior) through the WGSL helpers, and every
    /// other block reads as a miss. Polls the device.
    fn assert_samples_own_texels(&self) {
        assert_samples_own_texels(&self.ctx, &self.state, &self.fixture);
    }
}

/// A block's mask channels as its stored planes leave them: an absent plane's
/// two channels read zero.
fn stored_mask(mask: [f32; 4], planes: Option<PlanePresence>) -> [f32; 4] {
    let planes = planes.expect("fixtures keep id 42");
    std::array::from_fn(|channel| match planes[channel / 2] {
        true => mask[channel],
        false => 0.0,
    })
}

/// The block table as the model held it after some drain, which the GPU's
/// equals once that drain's batch has landed.
struct TableView {
    bytes: Vec<u8>,
    resident: Vec<bool>,
}

impl TableView {
    fn of(state: &LightmapStreamState) -> Self {
        let model = state.model();
        let resident = (0..model.block_count())
            .map(|block| matches!(model.table_entry(block), BlockTableEntry::Resident { .. }))
            .collect();
        Self {
            bytes: model.table_bytes(),
            resident,
        }
    }
}

/// The table the GPU holds now, and the one each batch out leaves behind it,
/// oldest first: the check of every landing of a stream with batches out. A
/// shrink's swap brings its own table in, and nothing is out behind it.
struct PlannedViews {
    landed: TableView,
    out: VecDeque<TableView>,
}

impl PlannedViews {
    /// For a stream with no batch out.
    fn new(stream: &Stream) -> Self {
        assert!(!stream.state.stream_out());
        Self {
            landed: TableView::of(&stream.state),
            out: VecDeque::new(),
        }
    }

    /// One drain of `batch`. Then the GPU table is the one the last landed
    /// batch planned, and every block resident in it samples its own texels.
    fn drain(&mut self, stream: &mut Stream, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        let landed = stream.state.landed_batches();
        let before = stream.state.counters();
        let outcome = stream.drain(batch);
        let after = stream.state.counters();
        if after.submissions > before.submissions {
            for _ in 0..batches_asked(&stream.state) {
                self.out.push_back(TableView::of(&stream.state));
            }
        }
        for _ in landed..stream.state.landed_batches() {
            self.landed = self.out.pop_front().expect("only a batch out lands");
        }
        if after.shrinks != before.shrinks {
            assert!(self.out.is_empty(), "a held level asks for nothing more");
            self.landed = TableView::of(&stream.state);
        }
        assert_samples_view(&stream.ctx, &stream.state, &stream.fixture, &self.landed);
        outcome
    }
}

/// The batches the last drain had built: its plan's, and one a pool for a
/// slice of its size change.
fn batches_asked(state: &LightmapStreamState) -> usize {
    let plan = state.model().plan();
    let pools = || PoolKind::ALL.iter().map(|&kind| &plan.pools[kind]);
    let records = pools().any(|pool| !pool.copies.is_empty())
        || !plan.uploads.is_empty()
        || !plan.table_writes.is_empty()
        || !plan.clears.is_empty();
    let slices = pools()
        .map(|pool| {
            let shrink = pool.shrink_slice.as_ref();
            usize::from(pool.growth_slice.is_some())
                + usize::from(shrink.is_some_and(|slice| !slice.entries.is_empty()))
        })
        .sum::<usize>();
    usize::from(records) + slices
}

fn assert_samples_own_texels(ctx: &GpuCtx, state: &LightmapStreamState, fixture: &BlockFixture) {
    assert_samples_view(ctx, state, fixture, &TableView::of(state));
}

/// The GPU table is `view`, and each block it holds resident samples its own
/// texels through it.
fn assert_samples_view(
    ctx: &GpuCtx,
    state: &LightmapStreamState,
    fixture: &BlockFixture,
    view: &TableView,
) {
    let table = read_buffer(ctx, state.table());
    assert_eq!(
        table, view.bytes,
        "the GPU block table equals the landed model's"
    );
    let bound = BoundLightmap {
        irradiance: state.irradiance().clone(),
        direction: state.direction().clone(),
        shadowmask: state.shadowmask().expect("fixtures keep id 42").clone(),
        table,
        mask_present: true,
    };
    let mut probes = Vec::new();
    let mut expected = Vec::new();
    for (block, record) in fixture.index.records.iter().enumerate() {
        let (width, height) = (u32::from(record.width), u32::from(record.height));
        match view.resident[block] {
            true => {
                let coords = |size: u32| [0, 1, size / 2, size - 2, size - 1];
                for x in coords(width) {
                    for y in coords(height) {
                        let uv = [
                            (x as f32 + 0.5) / width as f32,
                            (y as f32 + 0.5) / height as f32,
                        ];
                        probes.push(resident_probe(uv, block as u32));
                        expected.push(Some((block, x, y)));
                    }
                }
            }
            false => {
                probes.push(resident_probe([0.5, 0.5], block as u32));
                expected.push(None);
            }
        }
    }
    let results = run_probes(ctx, &bound, &probes);
    for (result, expected) in results.iter().zip(&expected) {
        match *expected {
            Some((block, x, y)) => {
                let what = format!("block {block} local ({x}, {y})");
                let (irradiance, direction, mask) = expected_texel(block, x, y);
                let mask = stored_mask(mask, state.model().planes(block as u32));
                assert!(!result.missing, "{what}: resident");
                assert_near(&result.irradiance[..3], &irradiance, 1.0e-3, &what);
                assert_near(&result.direction[..2], &direction, 1.0e-5, &what);
                assert_near(&result.mask, &mask, 1.0e-5, &what);
            }
            None => {
                assert!(result.missing, "a non-resident block reads as a miss");
                assert_eq!(result.irradiance[..3], [0.0; 3]);
            }
        }
    }
}

/// Blocks 0 and 1 stacked on the one layer, band block 3 below them. Block
/// 0 leaves and block 2 (1280 tall) fits no shelf even with 3 evicted, while
/// 1, 2 and 3 fit the one-layer pool together: a repack.
const FRAGMENTED: [(u32, u32); 4] = [(WIDE, 768), (WIDE, 512), (WIDE, 1280), (128, 128)];

fn fragmented_single_layer(stream: &mut Stream) {
    let ready = vec![stream.prepared(0), stream.prepared(1), stream.prepared(3)];
    let outcome = stream.drain(stream.reset(vec![mandatory(0), mandatory(1), band(3, 3)], ready));
    assert_eq!(outcome.installed, vec![0, 1, 3]);
    assert_eq!(stream.state.model().pool(PoolKind::Lightmap).layers(), 1);
    stream.assert_samples_own_texels();
}
