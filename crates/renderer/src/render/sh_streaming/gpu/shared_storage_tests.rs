//! GPU proofs that shared SH storage survives the real queue order. CPU
//! mirrors cannot show this: only the buffers reveal a zero that landed after
//! the install it was meant to precede.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use crate::render::GpuDevice;
use std::collections::BTreeSet;

use super::*;
use postretro_render_cpu::sh_depth_tiles::ProbeDepthTileReferences;

use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};

pub(super) fn read_words(
    device: &GpuDevice,
    queue: &UploadQueue,
    source: &wgpu::Buffer,
    count: usize,
) -> Vec<u32> {
    let size = (count * 4) as u64;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("SH shared-storage proof readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &buffer, 0, size);
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    receive.recv().unwrap().unwrap();
    let words = buffer
        .slice(..)
        .get_mapped_range()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| u32::from_le_bytes(word))
        .collect();
    buffer.unmap();
    words
}

pub(super) fn gpu_compose_words(
    f: &UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
) -> Vec<u32> {
    let pools = f.state.gpu.as_ref().unwrap();
    read_words(
        device,
        queue,
        &pools.compose_indirection,
        f.state.compose_words.len(),
    )
}

/// Every probe's word as the sampler reads it: its moment texel's B/A.
pub(super) fn gpu_sampled_words(
    f: &UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
) -> Vec<u32> {
    super::depth_tile_texel_tests::texels(f, device, queue)
        .into_iter()
        .map(|texel| u32::from(texel[2]) | u32::from(texel[3]) << 16)
        .collect()
}

/// Brick 0 is shared: cluster 0 names it alone, cluster 1 names it and brick 1.
fn shared_brick_map() -> SyntheticMap {
    SyntheticMap::new([8, 4, 4], [1, 1, 1])
        .direct_base_only()
        .with_halo_brick(1, 0)
}

#[test]
fn eviction_zeros_reach_the_queue_before_the_same_drains_install() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shared word queue order") else {
        return;
    };
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, shared_brick_map());
    let queue = UploadQueue::new(&device, raw, true);
    f.state.targets = BTreeSet::from([0]);
    f.drain(&device, &queue, 0);
    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.sampleable.contains(&0));
    let shared = f.map.cluster_probes(0);
    assert!(
        shared
            .iter()
            .all(|&dense| f.state.sampled_words[dense as usize] != 0)
    );

    // Cluster 0 frees the shared brick's words and cluster 1 rewrites those
    // same indices in one drain. Reversed, the zero would win on the GPU.
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                target_add: vec![1],
                target_remove: vec![0],
                evictions: vec![0],
                mandatory: vec![1],
                ..Default::default()
            },
            &[1],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    assert_eq!(outcome.placed, [1]);

    let words = gpu_compose_words(&f, &device, &queue);
    assert_eq!(words, f.state.compose_words);
    for &dense in &shared {
        assert_ne!(words[dense as usize], 0, "probe {dense} kept a stale zero");
    }
    // The sampler sees a miss until the new writer's compose lands, not a
    // word for slots compose has not filled.
    let sampled = gpu_sampled_words(&f, &device, &queue);
    assert_eq!(sampled, f.state.sampled_words);
    assert!(shared.iter().all(|&dense| sampled[dense as usize] == 0));

    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.sampleable.contains(&1));
    let sampled = gpu_sampled_words(&f, &device, &queue);
    assert_eq!(sampled, f.state.sampled_words);
    assert!(shared.iter().all(|&dense| sampled[dense as usize] != 0));
    eprintln!("[ShRefProof] shared word survived evict-then-install on the real queue; ran on GPU");
}

#[test]
fn eviction_with_a_live_reference_stages_nothing_and_the_last_reference_clears() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH live reference eviction") else {
        return;
    };
    // Cluster 1 names everything cluster 0 does, so cluster 0 frees nothing.
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, shared_brick_map());
    let queue = UploadQueue::new(&device, raw, true);
    f.drain(&device, &queue, 1);
    f.drain(&device, &queue, 0);
    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert_eq!(f.state.sampleable, BTreeSet::from([0, 1]));
    let before = gpu_compose_words(&f, &device, &queue);

    let mut request = crate::render::sh_streaming::requests::WordRequest::default();
    f.state
        .evict(&mut request, &ProbeDepthTileReferences::default(), 0)
        .unwrap();
    f.state
        .stage_word_changes(&mut request, &ProbeDepthTileReferences::default())
        .unwrap();
    assert!(request.is_empty(), "a live reference clears nothing");
    f.state
        .send_words(
            &device,
            &queue,
            &f.sh.mover_channel,
            &ProbeDepthTileReferences::default(),
            request,
        )
        .unwrap();
    assert_eq!(gpu_compose_words(&f, &device, &queue), before);

    let mut request = crate::render::sh_streaming::requests::WordRequest::default();
    f.state
        .evict(&mut request, &ProbeDepthTileReferences::default(), 1)
        .unwrap();
    f.state
        .stage_word_changes(&mut request, &ProbeDepthTileReferences::default())
        .unwrap();
    assert!(!request.is_empty(), "the last reference clears");
    f.state
        .send_words(
            &device,
            &queue,
            &f.sh.mover_channel,
            &ProbeDepthTileReferences::default(),
            request,
        )
        .unwrap();
    let words = gpu_compose_words(&f, &device, &queue);
    assert!(words.iter().all(|&word| word == 0));
    assert!(
        gpu_sampled_words(&f, &device, &queue)
            .iter()
            .all(|&word| word == 0)
    );
    assert!(f.state.node_slots.is_empty());
    eprintln!("[ShRefProof] live reference staged no clears, last reference zeroed; ran on GPU");
}

/// Each row pair of `section_id`'s CSR on the GPU, flattened.
fn gpu_row_pairs(
    f: &UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    section_id: u32,
) -> Vec<u32> {
    let pools = f.state.gpu.as_ref().unwrap();
    let rows = f.state.sparse_pools[&section_id].row_pairs.len();
    read_words(
        device,
        queue,
        pools.row_pair_target(section_id, 0).unwrap(),
        rows * 2,
    )
}

fn mirror_row_pairs(f: &UploadOrderSh, section_id: u32) -> Vec<u32> {
    f.state.sparse_pools[&section_id]
        .row_pairs
        .iter()
        .flatten()
        .copied()
        .collect()
}

// A placement open across drains takes references on a resident's brick:
// its node, its probe words and its sparse rows. The resident departs, and
// frees none of them. The placement is then abandoned in the same drain the
// resident is placed again into that same row and range: the undo frees
// what the departure skipped, and its zeros and row clears land before the
// new install's writes, so the GPU ends holding the new install's words and
// row pairs, as the mirrors do, and nothing it samples is stale.
#[test]
fn an_abandoned_placement_frees_shared_storage_before_the_same_drains_install() {
    use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits};
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH abandoned shared placement")
    else {
        return;
    };
    // Cluster 1 names brick 0, cluster 0's only brick, beside its own, in
    // every sparse family.
    let map = SyntheticMap::new([8, 4, 4], [1, 1, 1]).with_halo_brick(1, 0);
    let mut f = UploadOrderSh::with_map(&device, &raw, 128, map);
    let queue = UploadQueue::new(&device, raw, true);
    f.state.targets = BTreeSet::from([0]);
    f.drain(&device, &queue, 0);
    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.sampleable.contains(&0));
    let shared = f.map.cluster_probes(0);
    let shared_row = (27, 0);

    // One sparse row a drain: open past the shared id-27 row, with the
    // later families' rows still to take.
    let one_row = DrainLimits {
        ceilings: DrainCeilings {
            place_rows: 1,
            ..DrainCeilings::UNLIMITED
        },
        time: None,
        clock: Default::default(),
    };
    f.state.limits = one_row.clone();
    f.state.targets.insert(1);
    for _ in 0..64 {
        if f.state.storage_refs.sparse_row_refs(&shared_row) == 2 {
            break;
        }
        let outcome = f.drain_many(&device, &queue, &[1]).unwrap();
        assert!(outcome.placed.is_empty());
    }
    assert_eq!(f.state.open_placement_cluster(), Some(1));
    assert_eq!(f.state.storage_refs.sparse_row_refs(&shared_row), 2);

    // Cluster 0 departs while the placement is open: it frees nothing the
    // placement references.
    f.state.targets.remove(&0);
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                evictions: vec![0],
                mandatory: vec![1],
                ..Default::default()
            },
            &[1],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    assert_eq!(f.state.open_placement_cluster(), Some(1));
    assert_eq!(f.state.storage_refs.sparse_row_refs(&shared_row), 1);

    // Cluster 1 leaves the targets and cluster 0 returns, in one drain.
    f.state.limits = DrainLimits {
        ceilings: DrainCeilings::UNLIMITED,
        time: None,
        clock: Default::default(),
    };
    f.state.targets = BTreeSet::from([0]);
    let outcome = f.drain_many(&device, &queue, &[0]).unwrap();
    assert_eq!(outcome.placed, [0], "the freed row places again");
    assert_eq!(f.state.open_placement_cluster(), None);
    assert_eq!(f.state.storage_refs.sparse_row_refs(&shared_row), 1);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.installed[&0].landed);

    let words = gpu_compose_words(&f, &device, &queue);
    assert_eq!(words, f.state.compose_words);
    for &dense in &shared {
        assert_ne!(words[dense as usize], 0, "probe {dense} kept a stale zero");
    }
    for section_id in [27, 41, 45] {
        let pairs = gpu_row_pairs(&f, &device, &queue, section_id);
        assert_eq!(
            pairs,
            mirror_row_pairs(&f, section_id),
            "id-{section_id} pairs"
        );
        assert_ne!(
            pairs[..2],
            [0, 0],
            "id-{section_id} row 0 kept a stale clear"
        );
    }
    assert_eq!(
        gpu_sampled_words(&f, &device, &queue),
        f.state.sampled_words
    );

    f.compose(&device, &queue);
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.sampleable.contains(&0));
    let sampled = gpu_sampled_words(&f, &device, &queue);
    assert_eq!(sampled, f.state.sampled_words);
    assert!(shared.iter().all(|&dense| sampled[dense as usize] != 0));

    // Again, abandoned with nothing placed after it: the undo's request
    // alone zeroes the words and clears the rows on the GPU.
    f.state.limits = one_row;
    f.state.targets.insert(1);
    while f.state.storage_refs.sparse_row_refs(&shared_row) < 2 {
        let outcome = f.drain_many(&device, &queue, &[1]).unwrap();
        assert!(outcome.placed.is_empty());
    }
    f.state.targets.remove(&0);
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                evictions: vec![0],
                mandatory: vec![1],
                ..Default::default()
            },
            &[1],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0]);
    f.state.targets.clear();
    f.drain_many(&device, &queue, &[]).unwrap();
    f.drain_many(&device, &queue, &[]).unwrap();
    assert_eq!(f.state.open_placement_cluster(), None);
    // The undo runs under the row limit, a row a drain.
    for _ in 0..1_000 {
        if f.state.open_undos.is_empty() {
            break;
        }
        f.drain_many(&device, &queue, &[]).unwrap();
    }
    assert!(f.state.open_undos.is_empty(), "the undo finishes");
    f.drain_many(&device, &queue, &[]).unwrap();
    assert!(f.state.storage_refs.is_empty());
    assert!(f.state.node_slots.is_empty());
    let words = gpu_compose_words(&f, &device, &queue);
    assert!(words.iter().all(|&word| word == 0));
    assert_eq!(words, f.state.compose_words);
    let sampled = gpu_sampled_words(&f, &device, &queue);
    assert!(sampled.iter().all(|&word| word == 0));
    assert_eq!(sampled, f.state.sampled_words);
    for section_id in [27, 41, 45] {
        let pairs = gpu_row_pairs(&f, &device, &queue, section_id);
        assert!(
            pairs.iter().all(|&offset| offset == 0),
            "id-{section_id} pairs"
        );
        assert_eq!(pairs, mirror_row_pairs(&f, section_id));
    }
    eprintln!(
        "[ShRefProof] an abandoned placement freed a departed resident's shared storage ahead of \
         the same drain's install; ran on GPU"
    );
}
