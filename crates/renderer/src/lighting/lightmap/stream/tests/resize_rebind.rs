// GPU proofs that a shrink changes what a draw reads all at once: the pool's textures, the block table and both bind groups, seen through the groups the forward passes set.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use std::collections::BTreeSet;

use postretro_render_cpu::lightmap_pool::PoolResize;

use super::super::LightmapPoolResize;
use super::growth_spread::flush_upload_thread;
use super::resize_fixtures::*;
use super::*;
use crate::render::UploadThread;
use crate::render::gpu_test_harness::live_label_bytes;
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::UploadQueue;
use crate::render::uploads::stream_landing::LandingPolicy;

/// A scattered level behind its bind groups, as a level set holds it.
pub(super) struct Bound {
    pub(super) ctx: GpuCtx,
    pub(super) queue: UploadQueue,
    pub(super) fixture: BlockFixture,
    pub(super) resources: LightmapResources,
    pub(super) residents: BTreeSet<u32>,
    uploads: UploadThread,
    stream_thread: StreamThread,
}

impl Bound {
    pub(super) fn new(test: &str) -> Option<Self> {
        let ctx = bc_gpu_or_skip(test)?;
        let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        let fixture = fixture(&SCATTERED);
        let mut resources = sized_resources(&ctx, &fixture, WIDE_OPEN, 0);
        let uploads = UploadThread::spawn(ctx.device.clone(), ctx.queue.clone()).unwrap();
        resources.attach_stream_uploads(uploads.submitter().unwrap());
        let stream_thread = StreamThread::spawn(ctx.device.clone()).unwrap();
        resources.attach_stream(&stream_thread, &Default::default());
        let state = resources.stream_state_mut().unwrap();
        state.model.plan_off_thread();
        state.model.set_repack_copies_per_drain(4);
        let mut bound = Self {
            residents: BTreeSet::new(),
            ctx,
            queue,
            fixture,
            resources,
            uploads,
            stream_thread,
        };
        for batch in scatter(&bound.fixture, &[]) {
            bound.drain(batch).expect("scattering drains");
        }
        // Each copy lands the drain after the one that asked for it.
        bound
            .resources
            .set_stream_landing_policy(LandingPolicy::FixedCount(1));
        Some(bound)
    }

    pub(super) fn drain(
        &mut self,
        batch: LightmapDrainBatch,
    ) -> Result<(), LightmapResidencyDrainError> {
        let device = &self.ctx.device;
        let (outcome, _) = self.resources.drain_streaming(device, &self.queue, batch)?;
        follow(&mut self.residents, &outcome);
        Ok(())
    }

    pub(super) fn state(&mut self) -> &mut LightmapStreamState {
        self.resources.stream_state_mut().expect("streamed")
    }

    pub(super) fn shrink(&mut self, kind: PoolKind) {
        let bound = LightmapPoolResize::Shrink(TIGHT[kind]);
        let layers = PoolResize::Shrink(TIGHT[kind]);
        assert!(self.state().ask_layers(kind, bound, layers));
    }

    /// The threads a renderer gives the pools before each drain.
    pub(super) fn attach(&mut self) {
        let uploads = self.uploads.submitter().unwrap();
        self.resources.attach_stream_uploads(uploads);
        self.resources
            .attach_stream(&self.stream_thread, &Default::default());
    }

    /// What the pools and the table hold on the ledger, once whatever was
    /// handed to either thread to drop has dropped.
    pub(super) fn held_once_idle(&self) -> u64 {
        self.stream_thread.wait_idle();
        flush_upload_thread(&self.uploads);
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll stream test device");
        live_label_bytes(&self.ctx.device, None, &POOL_LABELS)
    }

    /// Drain up to, and not into, the drain that lands the swap, drawing after
    /// each.
    fn drain_to_the_swaps_landing(&mut self, kind: PoolKind) {
        for drains in 0.. {
            assert!(drains < 64, "the swap is asked for");
            self.resources.settle_stream_plan();
            self.drain(batch(1, None, vec![], vec![])).unwrap();
            self.assert_draws_residents();
            let plan = self.state().model().plan();
            let slice = plan.pools[kind].shrink_slice.as_ref();
            if slice.is_some_and(|slice| slice.swap) {
                break;
            }
        }
        assert_eq!(self.state().counters().shrinks[kind], 0);
    }

    pub(super) fn groups(&self) -> [wgpu::BindGroup; 2] {
        let resources = &self.resources;
        [
            resources.bind_group.clone(),
            resources.block_table_bind_group.clone(),
        ]
    }

    /// A draw through the groups as they stand: each resident block reads its
    /// own texels, corners and middle, and every other reads as missing.
    pub(super) fn assert_draws_residents(&self) {
        let mut probes = Vec::new();
        let mut expected = Vec::new();
        for (block, &(width, height)) in SCATTERED.iter().enumerate() {
            let resident = self.residents.contains(&(block as u32));
            for (x, y) in [(0, 0), (width / 2, height / 2), (width - 1, height - 1)] {
                let uv = [
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ];
                probes.push(resident_probe(uv, block as u32));
                expected.push((block, x, y, resident));
            }
        }
        let results = draw_probes(&self.ctx, &self.resources, &probes);
        for (result, &(block, x, y, resident)) in results.iter().zip(&expected) {
            let what = format!("block {block} local ({x}, {y})");
            assert_eq!(result.missing, !resident, "{what}");
            if !resident {
                assert_eq!(result.irradiance[..3], [0.0; 3], "{what}");
                continue;
            }
            let (irradiance, direction, mask) = expected_texel(block, x, y);
            assert_near(&result.irradiance[..3], &irradiance, 1.0e-3, &what);
            assert_near(&result.direction[..2], &direction, 1.0e-5, &what);
            assert_near(&result.mask, &mask, 1.0e-5, &what);
        }
    }
}

// Draws before the shrink, after every drain of it and after its swap read the
// same texels, though every large block moved. The swap lands in a drain that
// is then refused: that drain binds nothing, and the old groups still agree
// with each other. The next good drain binds the new table with the new
// textures, and so does the streaming declining before one came.
#[test]
fn a_draw_never_pairs_a_block_table_with_the_other_generations_textures() {
    let test = "a_draw_never_pairs_a_block_table_with_the_other_generations_textures";
    for (kind, declines) in [
        (PoolKind::Lightmap, false),
        (PoolKind::Mask, false),
        (PoolKind::Lightmap, true),
    ] {
        let Some(mut level) = Bound::new(test) else {
            return;
        };
        level.assert_draws_residents();
        let table = level.state().model().table_bytes();
        let groups = level.groups();
        level.shrink(kind);
        level.drain_to_the_swaps_landing(kind);
        assert_eq!(level.groups(), groups);

        level.state().fail_next_execute = true;
        assert!(level.drain(batch(1, None, vec![], vec![])).is_err());
        assert_eq!(level.state().counters().shrinks[kind], 1, "it landed");
        assert_ne!(level.state().model().table_bytes(), table, "blocks moved");
        assert_eq!(level.groups(), groups, "a refused drain binds nothing");
        level.assert_draws_residents();

        if declines {
            level.resources.drop_stream_batches(&level.ctx.device);
        } else {
            level.drain(batch(1, None, vec![], vec![])).unwrap();
        }
        let bound = level.groups();
        assert!(bound[0] != groups[0] && bound[1] != groups[1]);
        level.assert_draws_residents();

        // Work encoded over the old groups before the swap still reads them
        // whole, their generation long since let go of.
        if !declines {
            while level.state().model().retiring(kind) {
                let device = &level.ctx.device;
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                level.drain(batch(1, None, vec![], vec![])).unwrap();
            }
            flush_upload_thread(&level.uploads);
            let [textures, table] = groups;
            level.resources.bind_group = textures;
            level.resources.block_table_bind_group = table;
            level.assert_draws_residents();
        }
    }
}

// The level's streaming declines, or the level goes, with the smaller
// generation created and copies into it both landed and out. Everything the
// shrink made leaves. A declined level keeps its live pool, table and bind
// groups, draws as before, and is asked for no other resize.
#[test]
fn a_level_that_stops_mid_shrink_leaves_neither_the_next_generation_nor_its_table() {
    let test = "a_level_that_stops_mid_shrink_leaves_neither_the_next_generation_nor_its_table";
    for unloads in [false, true] {
        let Some(mut level) = Bound::new(test) else {
            return;
        };
        let held = |level: &GpuCtx| live_label_bytes(&level.device, None, &POOL_LABELS);
        let live = held(&level.ctx);
        let groups = level.groups();
        level.shrink(PoolKind::Lightmap);
        while level.state().counters().shrink_copy_commands.lightmap == 0 {
            level.resources.settle_stream_plan();
            level.drain(batch(1, None, vec![], vec![])).unwrap();
        }
        assert!(level.state().stream_out(), "a slice is out");
        assert!(held(&level.ctx) > live);

        let settle = |ctx: &GpuCtx, uploads: &UploadThread, stream_thread: &StreamThread| {
            stream_thread.wait_idle();
            flush_upload_thread(uploads);
            ctx.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll stream test device");
        };
        if unloads {
            let Bound {
                ctx,
                resources,
                uploads,
                stream_thread,
                ..
            } = level;
            drop((resources, groups));
            settle(&ctx, &uploads, &stream_thread);
            assert_eq!(held(&ctx), 0);
            continue;
        }
        level.resources.drop_stream_batches(&level.ctx.device);
        settle(&level.ctx, &level.uploads, &level.stream_thread);
        assert_eq!(held(&level.ctx), live);
        assert_eq!(level.groups(), groups);
        level.assert_draws_residents();
        assert!(level.resources.resizable_stream().is_none());
        assert!(level.resources.resizable_stream_mut().is_none());
    }
}
