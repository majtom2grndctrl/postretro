//! Eviction per run against the per-word reference on GPU pools: the same
//! requests, row-pair clears and released mover cells included, and the
//! same frame-thread state, over departures and victim rounds sharing
//! nodes, words and rows, with depth-tile references on a fifth of the
//! probes. The CPU cohort sizes are `eviction_tests.rs`.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use postretro_level_format::probe_depth_tiles::{PROBE_DEPTH_TILE_TEXELS, ProbeDepthTilesSection};

use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::eviction_tests::EvictionSnapshot;
use crate::render::sh_streaming::requests::WordRequest;

/// Bricks 0–7 are clusters 0–7, one brick each, every sparse family baked.
/// Clusters 1 and 5 also name bricks 0 and 4; cluster 2 gives a probe of
/// its own to cluster 3.
fn shared_map() -> SyntheticMap {
    let map = SyntheticMap::new([16, 8, 4], [1, 1, 1])
        .with_halo_brick(1, 0)
        .with_halo_brick(5, 4);
    let moved = *map.cluster_probes(2).last().unwrap();
    map.with_moved_probes([moved], 3)
}

fn every_fifth_tiled(probes: u32) -> ProbeDepthTilesSection {
    let probe_indices: Vec<u32> = (0..probes).step_by(5).collect();
    ProbeDepthTilesSection {
        texels: vec![[0x3800, 0x3400]; probe_indices.len() * PROBE_DEPTH_TILE_TEXELS],
        probe_indices,
    }
}

fn departures(f: &mut UploadOrderSh, clusters: &[u32]) -> WordRequest {
    let mut request = WordRequest::default();
    for cluster in clusters {
        f.state.targets.remove(cluster);
    }
    let mut outcome = postretro_level_loader::ShDrainOutcome::default();
    f.state
        .promote_and_evict(
            &mut request,
            f.sh.depth_tiles.references(),
            clusters.to_vec(),
            &mut outcome,
        )
        .unwrap();
    assert_eq!(outcome.evicted, clusters);
    f.state
        .flush_mover_releases(&mut request, &mut f.sh.mover_channel)
        .unwrap();
    request
}

fn victims(f: &mut UploadOrderSh, clusters: &[u32]) -> WordRequest {
    let mut request = WordRequest::default();
    for &cluster in clusters {
        f.state.targets.remove(&cluster);
        f.state
            .evict(&mut request, f.sh.depth_tiles.references(), cluster)
            .unwrap();
    }
    f.state
        .stage_word_changes(&mut request, f.sh.depth_tiles.references())
        .unwrap();
    f.state
        .flush_mover_releases(&mut request, &mut f.sh.mover_channel)
        .unwrap();
    request
}

fn send(f: &mut UploadOrderSh, device: &GpuDevice, queue: &UploadQueue, request: WordRequest) {
    f.state
        .send_words(
            device,
            queue,
            &f.sh.mover_channel,
            f.sh.depth_tiles.references(),
            request,
        )
        .unwrap();
}

// Per run asks the GPU for exactly what per word asks for, row clears
// included, and leaves the same mirrors, references, pools and rows.
#[test]
fn eviction_per_run_requests_what_the_per_word_reference_requests() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH eviction per run") else {
        return;
    };
    let tiles = every_fifth_tiled(16 * 8 * 4);
    let mut fixtures = [false, true].map(|per_word| {
        let mut f =
            UploadOrderSh::with_map_and_tiles(&device, &raw, 128, shared_map(), Some(&tiles));
        f.state.eviction_scratch.per_word_reference = per_word;
        f
    });
    let queue = UploadQueue::new(&device, raw, true);
    let all: Vec<u32> = (0..8).collect();
    for f in &mut fixtures {
        f.drain_many(&device, &queue, &all).unwrap();
        f.compose(&device, &queue);
        f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
            .unwrap();
        assert_eq!(f.state.sampleable.len(), 8);
    }
    let steps: [(&[u32], bool); 3] = [(&[0, 2], false), (&[1, 4, 6], true), (&[3, 5, 7], false)];
    for (clusters, victim_round) in steps {
        let requests = fixtures.each_mut().map(|f| {
            if victim_round {
                victims(f, clusters)
            } else {
                departures(f, clusters)
            }
        });
        assert_eq!(requests[0], requests[1], "{clusters:?}: the same request");
        assert!(
            !requests[0].row_clears.is_empty(),
            "{clusters:?} clears rows"
        );
        let [runs, words] = &fixtures;
        assert_eq!(
            EvictionSnapshot::of(&runs.state),
            EvictionSnapshot::of(&words.state),
            "{clusters:?}: the same state"
        );
        for (f, request) in fixtures.iter_mut().zip(requests) {
            send(f, &device, &queue, request);
        }
    }
    assert!(fixtures[0].state.storage_refs.is_empty());
}
