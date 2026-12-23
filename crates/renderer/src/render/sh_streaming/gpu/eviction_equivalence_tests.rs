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

/// Every buffer and texel an eviction writes, as the GPU holds them: compose
/// words, sampled words (the texels' B/A), moment texels, and each sparse
/// family's row pairs.
fn eviction_targets(f: &UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) -> Vec<Vec<u32>> {
    use super::depth_tile_texel_tests::texels;
    use super::shared_storage_tests::{gpu_compose_words, gpu_sampled_words, read_words};
    let pools = f.state.gpu.as_ref().unwrap();
    let mut landed = vec![
        gpu_compose_words(f, device, queue),
        gpu_sampled_words(f, device, queue),
        texels(f, device, queue)
            .into_iter()
            .flat_map(|[a, b, c, d]| {
                [
                    u32::from(a) | u32::from(b) << 16,
                    u32::from(c) | u32::from(d) << 16,
                ]
            })
            .collect(),
    ];
    assert_eq!(landed[0], f.state.compose_words, "compose buffer = mirror");
    assert_eq!(landed[1], f.state.sampled_words, "sampled texels = mirror");
    for section in [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION] {
        if let Ok(buffer) = pools.row_pair_target(section, 0) {
            landed.push(read_words(
                device,
                queue,
                buffer,
                (buffer.size() / 4) as usize,
            ));
        }
    }
    landed
}

/// The span fill lands what a zero copy per span lands, byte for byte, over
/// departures and victim rounds sharing nodes, words and rows, with a growth
/// between two eviction batches: the batch after it fills the buffers that
/// replaced the ones before it. A growth lands every request out before it
/// swaps (`grow_to_mandatory_demand`), so no batch is out across a swap, and
/// each fill binds the targets its request named when sent.
#[test]
fn span_fill_zeroing_lands_what_zero_copies_land_across_a_growth() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH eviction span fill") else {
        return;
    };
    let tiles = every_fifth_tiled(16 * 8 * 4);
    let mut fixtures = [false, true].map(|copies| {
        let mut f =
            UploadOrderSh::with_map_and_tiles(&device, &raw, 16, shared_map(), Some(&tiles));
        if copies {
            f.state.gpu.as_mut().unwrap().zero_with_copies();
        }
        f
    });
    let queue = UploadQueue::new(&device, raw, true);
    let install = |f: &mut UploadOrderSh, clusters: &[u32]| {
        // A family still retiring a generation defers whatever needs it to grow
        // again, and only a controller offers a deferred cluster twice.
        super::limit_tests::finish_retirement(f, &device);
        f.drain_many(&device, &queue, clusters).unwrap();
        for _ in 0..4 {
            if clusters
                .iter()
                .all(|cluster| f.state.sampleable.contains(cluster))
            {
                break;
            }
            f.compose_frame(&device, &queue, false);
            f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
                .unwrap();
        }
    };
    // Each step's request, and whether the fill fixture zeroes it by fill.
    let step = |f: &mut UploadOrderSh, clusters: &[u32], victim_round: bool| {
        let request = if victim_round {
            victims(f, clusters)
        } else {
            departures(f, clusters)
        };
        let pools = f.state.gpu.as_ref().unwrap();
        let targets = pools.stream_targets(&f.sh.mover_channel, f.state.grid_dimensions);
        let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
        super::stream_job::write_word_request(
            &mut uploads,
            &request,
            &targets,
            crate::render::uploads::SliceBound {
                bytes: 4 << 20,
                copies: 2048,
            },
        )
        .unwrap();
        let fills = uploads.fill_count();
        send(f, &device, &queue, request);
        fills
    };
    let mut before_growth = Vec::new();
    for (index, f) in fixtures.iter_mut().enumerate() {
        install(f, &[0, 1, 2, 3]);
        assert!(step(f, &[0, 2], false) > 0 || index == 1);
        let pools = f.state.gpu.as_ref().unwrap();
        before_growth.push((
            pools.growth.events,
            pools.row_pair_target(27, 0).unwrap().clone(),
        ));
        // Clusters 4–7 need room the 16-slot dense pool lacks: it grows.
        install(f, &[4, 5, 6, 7]);
        let pools = f.state.gpu.as_ref().unwrap();
        assert!(pools.growth.events > before_growth[index].0, "a growth ran");
        assert_eq!(f.state.sampleable.len(), 6);
        for (clusters, victim_round) in [(&[1u32, 4, 6][..], true), (&[3, 5, 7][..], false)] {
            let fills = step(f, clusters, victim_round);
            assert!(index == 1 || fills > 0, "{clusters:?} zeroes by fill");
            assert!(index == 0 || fills == 0, "{clusters:?} zeroes by copies");
        }
    }
    let [filled, copied] = &fixtures;
    let landed = [filled, copied].map(|f| eviction_targets(f, &device, &queue));
    assert!(
        landed[0] == landed[1],
        "fill and copies land the same bytes"
    );
    let now: &wgpu::Buffer = filled
        .state
        .gpu
        .as_ref()
        .unwrap()
        .row_pair_target(27, 0)
        .unwrap();
    let before: &wgpu::Buffer = &before_growth[0].1;
    assert!(now != before, "the growth replaced the row-pair buffer");
    eprintln!(
        "[ShStreamProof] span fill = zero copies over departures, victims and a growth \
         that replaced the row pairs; GPU"
    );
}
