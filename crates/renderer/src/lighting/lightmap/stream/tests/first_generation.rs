// GPU proofs of the streamed pools put back as their level install built them.
// A session after the restore places what it would over a fresh install.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.8

use super::*;
use crate::render::uploads::UploadQueue;
use crate::render::uploads::stream_landing::LandingPolicy;

/// None shares a shelf with another. The first two outgrow one layer of
/// either pool, blocks 2 and 3 fit it, and blocks 1, 2 and 3 outgrow it again.
const EXTENTS: [(u32, u32); 4] = [(WIDE, 1100), (WIDE, 1200), (WIDE, 900), (WIDE, 1000)];
const EARLIER: [u32; 2] = [0, 1];

struct Level {
    ctx: GpuCtx,
    queue: UploadQueue,
    fixture: BlockFixture,
}

impl Level {
    fn new(test: &str) -> Option<Self> {
        let ctx = bc_gpu_or_skip(test)?;
        let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        Some(Self {
            ctx,
            queue,
            fixture: fixture(&EXTENTS).with_planes(&[[true, false]; 4]),
        })
    }

    /// The pools as the level's install builds them, one layer each.
    fn installed(&self) -> LightmapResources {
        sized_resources(&self.ctx, &self.fixture, PerPool::both(1), 0)
    }

    /// Whether the pools had to be built over.
    fn restore(&self, resources: &mut LightmapResources) -> bool {
        let restored = resources.restore_first_generation(&self.ctx.device, &self.queue);
        // As `level_resources` sets an install's up.
        let stream = resources.stream_state_mut().expect("a streamed level");
        stream.model.plan_in_drain();
        stream.model.lift_drain_budget();
        restored
    }

    /// A new session's preload: every pair in one batch, then whatever growth
    /// it asks for, then the pairs that waited on that.
    fn preload(&self, resources: &mut LightmapResources, generation: u64, blocks: &[u32]) {
        let ready = |blocks: &[u32]| -> Vec<PreparedLightmapBlock> {
            blocks
                .iter()
                .map(|&block| prepared(&self.fixture, generation, block))
                .collect()
        };
        let targets = blocks.iter().copied().map(mandatory).collect();
        let (first, _) = resources
            .drain_streaming(
                &self.ctx.device,
                &self.queue,
                batch(generation, Some(targets), vec![], ready(blocks)),
            )
            .expect("the session's first drain succeeds");
        if first.held {
            drain_out_resources_hold(&self.ctx, &self.queue, resources, generation);
            let waiters: Vec<u32> = first.deferred.iter().map(|pair| pair.block).collect();
            resources
                .drain_streaming(
                    &self.ctx.device,
                    &self.queue,
                    waiter_batch(generation, ready(&waiters)),
                )
                .expect("the waiters' drain succeeds");
        }
        let model = resources.stream_state().expect("a streamed level").model();
        let mut resident = model.resident_blocks().to_vec();
        resident.sort_unstable();
        assert_eq!(resident, blocks, "the whole set installed");
    }

    /// Everything that says where a block's texels sit.
    fn placed(&self, resources: &LightmapResources) -> (PerPool<u32>, Vec<u8>) {
        let state = resources.stream_state().expect("a streamed level");
        let table = read_buffer(&self.ctx, state.table());
        assert_eq!(
            table,
            state.model().table_bytes(),
            "the GPU holds the model's"
        );
        assert_samples_own_texels(&self.ctx, state, &self.fixture);
        (state.counters().pool_layers, table)
    }
}

#[test]
fn a_session_after_a_restore_places_what_it_would_over_a_fresh_install() {
    let Some(level) =
        Level::new("a_session_after_a_restore_places_what_it_would_over_a_fresh_install")
    else {
        return;
    };
    // One set inside the first generation, one that outgrows it again.
    for (later, grows) in [([2, 3].as_slice(), false), ([1, 2, 3].as_slice(), true)] {
        let mut used = level.installed();
        let installed_rows = used.residency.clone();
        let one_layer = level.placed(&used).0;
        level.preload(&mut used, 5, &EARLIER);
        let grown = level.placed(&used).0;
        assert!(
            grown.lightmap > one_layer.lightmap && grown.mask > one_layer.mask,
            "the earlier session grew both pools: {grown:?}"
        );

        assert!(level.restore(&mut used));
        assert_eq!(used.retiring_bytes(), 0);
        assert_eq!(used.residency, installed_rows, "the meter follows");

        let mut fresh = level.installed();
        assert_eq!(level.placed(&used), level.placed(&fresh));
        level.preload(&mut used, 6, later);
        level.preload(&mut fresh, 6, later);
        let placed = level.placed(&used);
        assert_eq!(placed.0 != one_layer, grows, "{:?}", placed.0);
        assert_eq!(placed, level.placed(&fresh), "blocks {later:?}");
    }
}

// Capture asks for synchronous landing once a level, not once a session.
#[test]
fn restored_pools_land_as_the_ones_they_replace_did() {
    let Some(level) = Level::new("restored_pools_land_as_the_ones_they_replace_did") else {
        return;
    };
    let mut resources = level.installed();
    level.preload(&mut resources, 5, &[2, 3]);
    // Not what a fresh state is built with here.
    assert_ne!(LandingPolicy::BUILD_DEFAULT, LandingPolicy::Bounded);
    let stream = resources.stream_state_mut().expect("a streamed level");
    stream.set_landing_policy(LandingPolicy::Bounded);
    assert!(level.restore(&mut resources));
    let stream = resources.stream_state().expect("a streamed level");
    assert_eq!(stream.landing_policy(), LandingPolicy::Bounded);
}

// The run's first view finds the pools as the load left them, and pays nothing.
#[test]
fn pools_no_session_has_used_are_left_standing() {
    let Some(level) = Level::new("pools_no_session_has_used_are_left_standing") else {
        return;
    };
    let mut resources = level.installed();
    let texture = |resources: &LightmapResources| -> wgpu::Texture {
        let state = resources.stream_state().expect("a streamed level");
        (**state.irradiance()).clone()
    };
    let before = texture(&resources);
    assert!(!level.restore(&mut resources));
    assert_eq!(texture(&resources), before);
}

// A drain still out on the old pools when they leave: its generation, and any
// before, is refused by the pools that replace them.
#[test]
fn restored_pools_refuse_the_sessions_before_them() {
    let Some(level) = Level::new("restored_pools_refuse_the_sessions_before_them") else {
        return;
    };
    let mut resources = level.installed();
    level.preload(&mut resources, 5, &[2, 3]);
    assert!(level.restore(&mut resources));
    let late = batch(5, Some(vec![mandatory(2)]), vec![], vec![]);
    assert!(matches!(
        resources.drain_streaming(&level.ctx.device, &level.queue, late),
        Err(LightmapResidencyDrainError::StaleGeneration { .. })
    ));
}
