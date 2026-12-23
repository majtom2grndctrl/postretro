//! GPU proofs that a batch's one pack of changed words and moment texels
//! leaves the compose word buffer and the moment texture exactly
//! as the per-cluster path leaves them, read back from real drains.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use crate::render::GpuDevice;

use super::depth_tile_texel_tests::{texels, tiles};
use super::limit_tests::replace_shape;
use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};

/// Bricks 0–7 are clusters 0–7, one brick each. Cluster 1 also names brick 0
/// and cluster 5 brick 4, sharing those nodes, words and rows.
fn shared_map() -> SyntheticMap {
    SyntheticMap::new([16, 8, 4], [1, 1, 1])
        .direct_base_only()
        .with_halo_brick(1, 0)
        .with_halo_brick(5, 4)
}

/// What the GPU holds: compose words, sampled words (the texels' B/A), moment
/// texels.
type Landed = (Vec<u32>, Vec<u32>, Vec<[u16; 4]>);

fn landed(f: &UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) -> Landed {
    let landed = (
        gpu_compose_words(f, device, queue),
        gpu_sampled_words(f, device, queue),
        texels(f, device, queue),
    );
    assert_eq!(landed.0, f.state.compose_words, "compose buffer = mirror");
    assert_eq!(landed.1, f.state.sampled_words, "sampled texels = mirror");
    landed
}

/// The same drains on two fixtures: `batch` packs each batch once, and
/// `reference` keeps the per-cluster path.
struct Pair {
    batch: UploadOrderSh,
    reference: UploadOrderSh,
}

impl Pair {
    fn new(device: &GpuDevice, raw: &wgpu::Queue, map: impl Fn() -> SyntheticMap) -> Self {
        let mut reference =
            UploadOrderSh::with_map_and_tiles(device, raw, 128, map(), Some(&tiles()));
        reference.state.word_changes.probe.per_cluster_reference = true;
        Self {
            batch: UploadOrderSh::with_map_and_tiles(device, raw, 128, map(), Some(&tiles())),
            reference,
        }
    }

    /// Run `step` on both; returns each one's staged bytes and copy commands.
    fn both(
        &mut self,
        step: impl Fn(&mut UploadOrderSh) -> postretro_level_loader::ShDrainOutcome,
    ) -> [(u64, u64); 2] {
        let mut staged = [(0, 0); 2];
        let mut outcomes = Vec::new();
        for (index, f) in [&mut self.batch, &mut self.reference]
            .into_iter()
            .enumerate()
        {
            let before = f.state.meter.counters();
            outcomes.push(step(f));
            let after = f.state.meter.counters();
            staged[index] = (
                after.staged_bytes - before.staged_bytes,
                after.copy_commands - before.copy_commands,
            );
        }
        let ids = |outcome: &postretro_level_loader::ShDrainOutcome| {
            (outcome.placed.clone(), outcome.evicted.clone())
        };
        assert_eq!(
            ids(&outcomes[0]),
            ids(&outcomes[1]),
            "both drains do the same work"
        );
        staged
    }

    fn compose(&mut self, device: &GpuDevice, queue: &UploadQueue) {
        self.batch.compose(device, queue);
        self.reference.compose(device, queue);
    }

    /// Both fixtures' GPU contents, byte for byte.
    fn assert_same_landed(&self, device: &GpuDevice, queue: &UploadQueue, case: &str) -> Landed {
        let batch = landed(&self.batch, device, queue);
        let reference = landed(&self.reference, device, queue);
        assert!(
            batch == reference,
            "{case}: the batch path lands other bytes"
        );
        batch
    }
}

fn batch(evict: &[u32], mandatory: &[u32], victims: &[u32]) -> ShDrainBatch {
    ShDrainBatch {
        target_remove: evict.to_vec(),
        evictions: evict.to_vec(),
        mandatory: mandatory.to_vec(),
        victims: victims.to_vec(),
        ..ShDrainBatch::default()
    }
}

// AC 2 (P2): a word promoted and invalidated in one drain, a shared word whose
// last reference left, and a shared word with a live reference.
#[test]
fn staged_once_lands_what_the_per_cluster_path_lands() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH staged-once contents") else {
        return;
    };
    let mut pair = Pair::new(&device, &raw, shared_map);
    let queue = UploadQueue::new(&device, raw, true);
    let all: Vec<u32> = (0..8).collect();
    pair.both(|f| f.drain_many(&device, &queue, &all).unwrap());
    pair.compose(&device, &queue);
    // Clusters 2 and 3 are promoted and invalidated in this drain; the rest
    // are promoted.
    let staged = pair.both(|f| {
        f.drain_batch(&device, &queue, batch(&[2, 3], &[], &[]), &[])
            .unwrap()
    });
    assert!(staged[0].0 <= staged[1].0, "{staged:?}");
    let landed = pair.assert_same_landed(&device, &queue, "promoted and invalidated");
    let map = shared_map();
    let cluster_words = |cluster| map.cluster_probes(cluster);
    for dense in cluster_words(2).into_iter().chain(cluster_words(3)) {
        assert_eq!((landed.0[dense as usize], landed.1[dense as usize]), (0, 0));
    }
    assert!(pair.batch.state.sampleable.contains(&4));

    // Cluster 5 leaves; cluster 4 still holds brick 4, the words they share.
    let shared: Vec<u32> = cluster_words(4);
    let staged = pair.both(|f| {
        f.drain_batch(&device, &queue, batch(&[5], &[], &[]), &[])
            .unwrap()
    });
    assert!(staged[0].0 <= staged[1].0, "{staged:?}");
    let landed = pair.assert_same_landed(&device, &queue, "shared word, live reference");
    assert!(shared.iter().all(|&dense| landed.1[dense as usize] != 0));

    // Clusters 0 and 1 leave together: brick 0's words lose their last
    // reference with cluster 1, after cluster 0 released nothing of them.
    let shared: Vec<u32> = cluster_words(0);
    let staged = pair.both(|f| {
        f.drain_batch(&device, &queue, batch(&[0, 1], &[], &[]), &[])
            .unwrap()
    });
    assert!(staged[0].0 <= staged[1].0, "{staged:?}");
    let landed = pair.assert_same_landed(&device, &queue, "shared word, last reference");
    assert!(shared.iter().all(|&dense| landed.0[dense as usize] == 0));
    eprintln!(
        "[ShStagedOnce] promoted-and-invalidated and shared words landed as per cluster; ran on GPU"
    );
}

/// A row of one-brick clusters over a pool of `layers` bricks.
fn full_pool(f: &mut UploadOrderSh, device: &GpuDevice, raw: &wgpu::Queue, layers: u32) {
    replace_shape(
        f,
        device,
        raw,
        &device.limits(),
        AtlasShape {
            tiles_per_row: 8,
            tiles_per_layer: 64,
            layers,
            slots: 64 * layers,
        },
    );
}

// AC 2 (P2, P43) through real victim rounds: two departures, then two
// mandatory installs that each walk a victim between them.
#[test]
fn departures_and_victim_rounds_land_what_the_per_cluster_path_lands() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH staged-once victims") else {
        return;
    };
    // No sparse entries: dense room is the only question, as in the
    // capacity-admission proofs.
    let rows: Vec<u32> = (0..8).collect();
    let map = || {
        SyntheticMap::new([32, 4, 4], [1, 1, 1])
            .direct_base_only()
            .with_empty_rows(27, &rows)
    };
    let mut pair = Pair::new(&device, &raw, map);
    full_pool(&mut pair.batch, &device, &raw, 4);
    full_pool(&mut pair.reference, &device, &raw, 4);
    let queue = UploadQueue::new(&device, raw, true);
    pair.both(|f| {
        let outcome = f
            .drain_batch(&device, &queue, ShDrainBatch::default(), &[0, 1, 2, 3])
            .unwrap();
        assert_eq!(outcome.placed, [0, 1, 2, 3], "{outcome:?}");
        outcome
    });
    pair.compose(&device, &queue);
    pair.both(|f| {
        f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
            .unwrap()
    });
    let staged = pair.both(|f| {
        let outcome = f
            .drain_batch(
                &device,
                &queue,
                batch(&[0, 2], &[4, 5, 6, 7], &[1, 3]),
                &[4, 5, 6, 7],
            )
            .unwrap();
        assert_eq!(outcome.evicted, [0, 2, 1, 3]);
        assert_eq!(outcome.placed, [4, 5, 6, 7]);
        assert_eq!(f.growth_events(), 0);
        outcome
    });
    assert!(staged[0].0 <= staged[1].0, "{staged:?}");
    pair.assert_same_landed(&device, &queue, "departures and victims");
    pair.compose(&device, &queue);
    pair.both(|f| {
        f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
            .unwrap()
    });
    pair.assert_same_landed(&device, &queue, "after the installs promote");
    eprintln!("[ShStagedOnce] departures and victim rounds landed as per cluster; ran on GPU");
}

// AC 3 (P3): a promotion drain over several clusters lands the same and
// stages no more; one cluster promoted alone stages exactly as per cluster;
// one cluster evicted alone lands the same and stages no more.
#[test]
fn drains_without_a_cohort_stage_no_more_than_per_cluster() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH staged-once guard") else {
        return;
    };
    let mut pair = Pair::new(&device, &raw, shared_map);
    let queue = UploadQueue::new(&device, raw, true);

    pair.both(|f| f.drain_many(&device, &queue, &[6]).unwrap());
    pair.compose(&device, &queue);
    let staged = pair.both(|f| f.drain_many(&device, &queue, &[]).unwrap());
    assert_eq!(staged[0], staged[1], "one cluster promoted alone");
    assert!(staged[0].0 > 0);
    pair.assert_same_landed(&device, &queue, "one cluster promoted");

    pair.both(|f| {
        f.drain_many(&device, &queue, &[0, 1, 2, 3, 4, 5, 7])
            .unwrap()
    });
    pair.compose(&device, &queue);
    let staged = pair.both(|f| f.drain_many(&device, &queue, &[]).unwrap());
    assert!(staged[0].0 <= staged[1].0, "a promotion drain: {staged:?}");
    pair.assert_same_landed(&device, &queue, "a promotion drain");
    eprintln!(
        "[ShStagedOnce] promotion drain staged {:?} against per cluster {:?}",
        staged[0], staged[1]
    );

    let staged = pair.both(|f| {
        f.drain_batch(&device, &queue, batch(&[6], &[], &[]), &[])
            .unwrap()
    });
    assert!(
        staged[0].0 <= staged[1].0,
        "one cluster evicted: {staged:?}"
    );
    pair.assert_same_landed(&device, &queue, "one cluster evicted");
    eprintln!("[ShStagedOnce] drains without a cohort staged no more than per cluster; ran on GPU");
}
