//! GPU proofs of session clears against today's clear, kept here as the
//! reference: a level's first generation arrives in the state that clear
//! leaves, byte for byte, and asks for none; a replacement clear lands over
//! drains, each frame's probes sampling the old session whole or the invalid
//! word, and leaves the same bytes once its last batch lands.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Session clear)

use super::depth_tile_texel_tests::{TILED, texels, tiles};
use super::mover_channel_tests::streamed_channel;
use super::shared_storage_tests::{gpu_compose_words, read_words};
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::mover_channel::NO_BASE;
use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits};
use crate::render::uploads::SliceBound;
use crate::render::uploads::stream_landing::LandingPolicy;
use crate::render::uploads::work_counters::{self, StreamWork};
use postretro_level_loader::ShDrainOutcome;

/// A streamed level with id-59 tiles, id 41 and a pooled id-57 direct cell
/// whose row cell 0's chunks carry, as a streamed install builds it.
fn fixture(device: &GpuDevice, raw: &wgpu::Queue) -> UploadOrderSh {
    let (section, rows) = streamed_channel();
    let mut f = UploadOrderSh::with_map_tiles_and_channel(
        device,
        raw,
        128,
        SyntheticMap::new([8, 4, 4], [1, 1, 1]).without_animated_direct(),
        Some(&tiles()),
        Some(&section),
    );
    f.payload_fill = PayloadFill {
        atlas: 0x3400,
        sparse_tile: 0x3000,
    };
    f.mover_rows = rows;
    f
}

/// Today's session clear, before the clean first generation: every sparse
/// row pair, the whole compose mirror, every dense index's moment texel, and
/// every pooled cell's base word, written at once.
fn todays_clear(f: &mut UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) {
    let references = f.sh.depth_tiles.references();
    let grid = f.state.grid_dimensions();
    let zeros = vec![0u32; f.state.sampled_words.len()];
    let updates: Vec<(u32, u16, u16)> =
        (0..zeros.len() as u32).map(|dense| (dense, 0, 0)).collect();
    let gpu = f.state.gpu.as_mut().unwrap();
    gpu.clear_all_indirect_sparse_rows(queue);
    gpu.clear_all_direct_sparse_rows(queue).unwrap();
    gpu.upload_compose_words(queue, &zeros);
    let mut uploads = gpu.begin_uploads(
        0,
        SliceBound {
            bytes: 64 << 20,
            copies: 1 << 20,
        },
    );
    gpu.upload_moments(&mut uploads, &zeros, &updates, grid, references)
        .unwrap();
    f.state.submit_test_uploads(device, queue, uploads);
    let tables = f.sh.mover_channel.table_buffers();
    for (table, first, cells) in f.sh.mover_channel.clear_pools() {
        let none = NO_BASE.to_le_bytes().repeat(cells as usize);
        queue.direct_write_buffer(&tables[table], first, &none);
    }
    queue.complete_frame();
}

/// What a clear writes, read back: compose words, every moment texel (its
/// sampled word in B/A), each sparse family's row pairs, and both id-57 tables.
#[derive(Debug, PartialEq, Eq)]
struct Cleared {
    compose: Vec<u32>,
    texels: Vec<[u16; 4]>,
    row_pairs: Vec<(u32, Vec<u32>)>,
    mover_tables: Vec<Vec<u32>>,
}

fn read_cleared(f: &UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) -> Cleared {
    let gpu = f.state.gpu.as_ref().unwrap();
    let row_pairs = [27, DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
        .into_iter()
        .filter_map(|section| {
            let buffer = gpu.row_pair_target(section, 0).ok()?;
            Some((
                section,
                read_words(device, queue, buffer, (buffer.size() / 4) as usize),
            ))
        })
        .collect();
    let mover_tables =
        f.sh.mover_channel
            .table_buffers()
            .iter()
            .map(|table| read_words(device, queue, table, (table.size() / 4) as usize))
            .collect();
    Cleared {
        compose: gpu_compose_words(f, device, queue),
        texels: texels(f, device, queue),
        row_pairs,
        mover_tables,
    }
}

fn reset_batch(f: &UploadOrderSh, ready: &[u32], lifted: bool) -> ShDrainBatch {
    let generation = f.state.generation + 1;
    ShDrainBatch {
        generation,
        content_tag: f.state.content_tag,
        target_reset: Some(vec![0b11]),
        ready: ready
            .iter()
            .map(|&id| {
                let mut prepared = f.prepared(id);
                prepared.generation = generation;
                prepared
            })
            .collect(),
        bounds: if lifted {
            postretro_level_loader::DrainBounds::Lifted
        } else {
            postretro_level_loader::DrainBounds::Play
        },
        ..ShDrainBatch::default()
    }
}

fn drain(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    batch: ShDrainBatch,
) -> ShDrainOutcome {
    f.state
        .drain(device, queue, &mut f.sh, &f.weights, batch)
        .expect("SH drain")
}

/// The old session: both clusters installed, composed and sampleable, cell
/// 0's payload resident.
fn live_session(f: &mut UploadOrderSh, device: &GpuDevice, queue: &UploadQueue) {
    for cluster in [0, 1] {
        f.drain(device, queue, cluster);
    }
    f.compose_frame(device, queue, false);
    f.drain_many(device, queue, &[]).unwrap();
    assert!(f.sh.mover_channel.pool_bytes().1 > 0, "cell 0 resident");
}

fn texel_word(texel: [u16; 4]) -> u32 {
    u32::from(texel[2]) | (u32::from(texel[3]) << 16)
}

/// AC 38 (P53, P19): a level's first generation arrives clean. Before any
/// install its pool holds, byte for byte, what today's clear leaves over a
/// fresh pool: zero words and row pairs, every texel zero moments under the
/// invalid word with a tiled probe's G reference, and every pooled cell not
/// resident. Its controller's first hand-off asks for no clear: the drain
/// sends nothing, stages nothing on the frame thread, and leaves those
/// bytes as they were.
#[test]
fn a_first_generation_arrives_clean_and_equals_todays_clear_byte_for_byte() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH first generation clean") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut reference = fixture(&device, &raw);
    todays_clear(&mut reference, &device, &queue);
    let expected = read_cleared(&reference, &device, &queue);
    assert_ne!(
        expected.texels[TILED as usize][1], 0,
        "the tiled probe's cleared texel carries its reference"
    );

    let mut f = fixture(&device, &raw);
    assert!(f.state.pool_clean());
    assert_eq!(read_cleared(&f, &device, &queue), expected, "at load");

    let _ = work_counters::take();
    let batch = reset_batch(&f, &[], false);
    let outcome = drain(&mut f, &device, &queue, batch);
    assert_eq!(work_counters::take(), StreamWork::default());
    assert!(!outcome.clearing && f.state.open_clear().is_none());
    assert_eq!(f.state.stream_out(), 0, "the first hand-off sends nothing");
    assert_eq!(f.state.sh_staging_created(), 0, "nor stages anything");
    assert_eq!(
        read_cleared(&f, &device, &queue),
        expected,
        "after its first hand-off"
    );
    eprintln!("[ShClearProof] a first generation arrives as today's clear leaves it; GPU");
}

/// AC 39 (P16) and AC 40 (P57, P63), the GPU half: a replacement clear over
/// a live pool lands under the drain's limits over several drains, its
/// fresh CPU mirrors built on the stream thread meanwhile. Before
/// each drain lands, every probe's texel holds the word the old session
/// left or the invalid word, and no install places; the drain that lands the
/// clear's last batch places the waiting cluster, and until that install
/// lands the pool holds what today's clear leaves over the same session,
/// byte for byte (a released cell's payload words stay, unnamed by any base).
#[test]
fn a_replacement_clear_lands_in_slices_and_leaves_todays_clear() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH replacement clear") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut reference = fixture(&device, &raw);
    live_session(&mut reference, &device, &queue);
    todays_clear(&mut reference, &device, &queue);
    let expected = read_cleared(&reference, &device, &queue);

    let mut f = fixture(&device, &raw);
    live_session(&mut f, &device, &queue);
    let old: Vec<u32> = texels(&f, &device, &queue)
        .into_iter()
        .map(texel_word)
        .collect();
    assert!(old.iter().any(|&word| word != 0), "the old session samples");

    f.state.set_landing_policy(LandingPolicy::FixedCount(1));
    f.state.set_clear_record(16);
    f.state.limits = DrainLimits {
        ceilings: DrainCeilings {
            clear_words: 16,
            clear_rows: 16,
            ..DrainCeilings::UNLIMITED
        },
        time: None,
        clock: Default::default(),
    };
    let mut batch = reset_batch(&f, &[0], false);
    let mut clearing_drains = 0;
    let placed = loop {
        let outcome = drain(&mut f, &device, &queue, batch);
        if !outcome.placed.is_empty() {
            break outcome;
        }
        clearing_drains += 1;
        assert!(clearing_drains < 256, "the clear never ended");
        assert!(outcome.clearing);
        assert_eq!(outcome.waiting.len(), 1, "the ready cluster waits");
        assert!(
            f.state.last_drain_work.clear_words <= 16 && f.state.last_drain_work.clear_rows <= 16
        );
        for (probe, texel) in texels(&f, &device, &queue).into_iter().enumerate() {
            let word = texel_word(texel);
            assert!(
                word == old[probe] || word == 0,
                "probe {probe} samples {word:#x}: neither the old word nor invalid"
            );
        }
        batch = ShDrainBatch {
            generation: f.state.generation,
            content_tag: f.state.content_tag,
            ready: outcome.waiting,
            ..ShDrainBatch::default()
        };
    };
    assert!(clearing_drains > 2, "the clear spans drains");
    let built_on = f.state.fresh_built_on().expect("fresh mirrors swapped in");
    assert_ne!(
        built_on,
        std::thread::current().id(),
        "the fresh session mirrors were built off the frame thread"
    );
    assert_eq!(placed.placed, [0]);
    assert!(!placed.clearing);
    assert_eq!(f.state.stream_out(), 1, "only the install is out");
    assert_eq!(
        read_cleared(&f, &device, &queue),
        expected,
        "the landed clear leaves what today's does"
    );
    eprintln!(
        "[ShClearProof] a replacement clear landed over {clearing_drains} drains, old or invalid each frame; GPU"
    );
}

/// AC 38 (P53) on capture's path: a renderer built for a capture installs
/// a streamed level whose SH pool is created clean, and capture's
/// synchronous first drain asks for no clear: every cluster places in it.
#[test]
fn a_capture_renderers_first_drain_asks_no_clear() {
    use postretro_render_data::material::TextureMaterial;
    let Some(mut renderer) = crate::render::gpu_test_harness::offscreen_renderer_or_skip(
        "a_capture_renderers_first_drain_asks_no_clear",
        16,
        16,
    ) else {
        return;
    };
    let (_temp, path) = super::load_fixture::write_nine_cluster_prl();
    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let manifest = world
        .sh_stream_manifest()
        .expect("the fixture streams")
        .clone();
    let root = tempfile::tempdir().unwrap();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    renderer.install_textures(
        &world.texture_names,
        &world.texture_cache_keys,
        root.path(),
        &materials,
    );
    renderer.normalize_world_uvs(&mut world);
    let payloads = world.take_gpu_lighting_payloads();
    renderer
        .install_level_geometry(
            &crate::render::level_world_to_geometry(&world, &materials),
            payloads,
        )
        .expect("streamed install");
    let state = |renderer: &crate::render::Renderer| {
        let state = renderer.level().sh_streaming.as_ref().expect("streamed SH");
        (state.pool_clean(), state.open_clear())
    };
    assert_eq!(state(&renderer), (true, None), "created clean at load");

    let set = renderer.active_level_set().unwrap();
    renderer
        .set_capture_sh_landing(set, crate::render::ShLanding::Whole)
        .unwrap();
    let count = manifest.cluster_count();
    let outcome = renderer
        .drain_sh_residency(
            set,
            ShDrainBatch {
                generation: 1,
                content_tag: manifest.content_tag(),
                target_reset: Some(vec![(1u64 << count) - 1]),
                // Every cluster is in view, so each may grow the pool.
                mandatory: (0..count).collect(),
                ready: (0..count)
                    .map(|cluster_id| {
                        let chunk = manifest.read_and_decode_cluster(cluster_id).unwrap();
                        postretro_level_loader::PreparedShCluster {
                            verdict: renderer.check_sh_chunk(set, &chunk),
                            generation: 1,
                            content_tag: manifest.content_tag(),
                            chunk,
                        }
                    })
                    .collect(),
                ..ShDrainBatch::default()
            },
        )
        .expect("capture's first drain");
    assert!(!outcome.clearing, "no clear");
    assert_eq!(outcome.placed.len(), count as usize, "every cluster places");
    assert!(outcome.waiting.is_empty() && outcome.deferred.is_empty());
    assert_eq!(state(&renderer).1, None);
}
