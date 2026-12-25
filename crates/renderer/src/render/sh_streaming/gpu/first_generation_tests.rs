//! GPU proofs of growth undone: a session over pools put back to their first
//! generation places and grows as one over the level's own load would.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool), §7.8

use super::limit_tests::replace_pools;
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words, read_words};
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};

const CLUSTERS: u32 = 5;

/// One-brick clusters with a sparse row each, over pools with room for two:
/// two dense layers, and two rows of the indirect family.
fn two_cluster_pools(device: &GpuDevice, raw: &wgpu::Queue) -> UploadOrderSh {
    let map = SyntheticMap::new([4 * CLUSTERS, 4, 4], [1, 1, 1]).direct_base_only();
    let mut f = UploadOrderSh::with_map(device, raw, 128, map);
    let stride = delta_probe_f16_stride(4) as u32;
    let shape = AtlasShape {
        tiles_per_row: 8,
        tiles_per_layer: 64,
        layers: 2,
        slots: 128,
    };
    let sparse = BTreeMap::from([(27, (3, 2 + 2 * stride))]);
    replace_pools(&mut f, device, raw, &device.limits(), shape, &sparse);
    f
}

/// A new session that must hold `clusters`, from its reset until they are
/// placed. `settle` names those that may turn sampleable before a compose.
fn preload(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    clusters: &[u32],
    settle: &[u32],
) {
    let generation = f.state.generation + 1;
    let mut batch = ShDrainBatch {
        generation,
        content_tag: f.state.content_tag,
        target_reset: Some(vec![(1u64 << CLUSTERS) - 1]),
        mandatory: clusters.to_vec(),
        settle: settle.to_vec(),
        ready: clusters
            .iter()
            .map(|&cluster| {
                let mut ready = f.prepared(cluster);
                ready.generation = generation;
                ready
            })
            .collect(),
        bounds: postretro_level_loader::DrainBounds::Lifted,
        ..ShDrainBatch::default()
    };
    // A clear of what the pools held may take the first drain.
    for _ in 0..8 {
        let outcome = f
            .state
            .drain(device, queue, &mut f.sh, &f.weights, batch)
            .expect("the session's drain succeeds");
        assert!(outcome.refused.is_empty() && outcome.deferred.is_empty());
        if outcome.waiting.is_empty() {
            break;
        }
        batch = ShDrainBatch {
            generation,
            content_tag: f.state.content_tag,
            mandatory: clusters.to_vec(),
            settle: settle.to_vec(),
            ready: outcome.waiting,
            bounds: postretro_level_loader::DrainBounds::Lifted,
            ..ShDrainBatch::default()
        };
    }
    let installed: Vec<u32> = f.state.installed.keys().copied().collect();
    assert_eq!(installed, clusters, "the whole set placed");
}

/// [`preload`], then a compose and the drain that promotes what it covered.
fn session(f: &mut UploadOrderSh, device: &GpuDevice, queue: &UploadQueue, clusters: &[u32]) {
    preload(f, device, queue, clusters, &[]);
    f.compose(device, queue);
    f.drain_batch(device, queue, ShDrainBatch::default(), &[])
        .expect("the promotions' drain succeeds");
}

fn restore(f: &mut UploadOrderSh, device: &GpuDevice) {
    f.state
        .restore_first_generation(device, &f.sh, &f.weights)
        .expect("the pools go back");
}

/// Everything that says where a session's payloads sit, as the GPU holds it.
#[derive(Debug, PartialEq)]
struct Placed {
    shape: AtlasShape,
    sparse: SparseCapacities,
    compose: Vec<u32>,
    sampled: Vec<u32>,
    row_pairs: Vec<u32>,
}

fn placed(f: &UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) -> Placed {
    let pools = f.state.gpu.as_ref().unwrap();
    let rows = pools.row_pair_target(27, 0).expect("the indirect family");
    Placed {
        shape: pools.shape,
        sparse: pools.sparse_capacities_held(),
        compose: gpu_compose_words(f, device, queue),
        sampled: gpu_sampled_words(f, device, queue),
        row_pairs: read_words(device, queue, rows, (rows.size() / 4) as usize),
    }
}

#[test]
fn a_session_after_a_restore_places_what_it_would_over_the_levels_load() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH first generation restored") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    // One set the first generation holds, one that outgrows it again.
    for (later, grows) in [([3, 4].as_slice(), false), ([1, 3, 4].as_slice(), true)] {
        let mut used = two_cluster_pools(&device, &raw);
        let load = placed(&used, &device, &queue);
        session(&mut used, &device, &queue, &[0, 1, 2, 3, 4]);
        let grown = placed(&used, &device, &queue);
        assert!(
            grown.shape != load.shape && grown.sparse != load.sparse,
            "the earlier session grew both: {:?} {:?}",
            grown.shape,
            grown.sparse
        );

        let growths = used.growth_events();
        restore(&mut used, &device);
        let pools = used.state.gpu.as_ref().unwrap();
        assert_eq!(pools.shape, load.shape);
        assert_eq!(pools.sparse_capacities_held(), load.sparse);
        assert_eq!(pools.retiring_capacity_bytes(), 0);
        assert_eq!(used.growth_events(), growths, "a restore is no growth");

        let mut fresh = two_cluster_pools(&device, &raw);
        session(&mut used, &device, &queue, later);
        session(&mut fresh, &device, &queue, later);
        let after = placed(&used, &device, &queue);
        assert_eq!(after.shape != load.shape, grows, "{:?}", after.shape);
        assert_eq!(after, placed(&fresh, &device, &queue), "clusters {later:?}");
    }
}

// Settled clusters owe their first compose to the frame that draws them. A
// restore before that frame leaves the next session nothing to pay.
#[test]
fn a_restore_before_the_first_compose_leaves_the_next_session_nothing_owed() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH restore with rows owed") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let all = [0, 1, 2, 3, 4];
    let mut used = two_cluster_pools(&device, &raw);
    preload(&mut used, &device, &queue, &all, &all);
    let batch = ShDrainBatch {
        settle: all.to_vec(),
        ..ShDrainBatch::default()
    };
    used.drain_batch(&device, &queue, batch, &[])
        .expect("the settled promotions' drain succeeds");
    assert!(!used.state.owed_rows().is_empty(), "control: rows are owed");

    restore(&mut used, &device);
    let mut fresh = two_cluster_pools(&device, &raw);
    for f in [&mut used, &mut fresh] {
        preload(f, &device, &queue, &[3, 4], &[]);
    }
    assert!(used.state.owed_rows().is_empty());
    for f in [&mut used, &mut fresh] {
        f.compose(&device, &queue);
        f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
            .expect("the promotions' drain succeeds");
    }
    assert_eq!(
        placed(&used, &device, &queue),
        placed(&fresh, &device, &queue)
    );
}

// Without growth, the clear a new session opens with is the whole of it.
#[test]
fn pools_that_never_grew_are_left_standing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH restore without growth") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = two_cluster_pools(&device, &raw);
    session(&mut f, &device, &queue, &[0, 1]);
    let before = placed(&f, &device, &queue);
    restore(&mut f, &device);
    assert_eq!(placed(&f, &device, &queue), before);
    assert_eq!(f.state.installed.len(), 2, "its session stands");
}
